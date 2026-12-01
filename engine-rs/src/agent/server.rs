use super::{
    Command, Completion, Diffusion, Error, Request, Result, agent_name, confirmed, files::value,
};
use crate::{
    State, context, diffuse, evaluate, fast::GenerationRequest, prompt::shape, settings,
    suggest::STOP, words,
};
use axum::{
    Json,
    body::to_bytes,
    extract::State as ExtractState,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde_json::{Value, json};

pub(crate) async fn rpc(
    ExtractState(state): ExtractState<State>,
    command: std::result::Result<Json<Request>, axum::extract::rejection::JsonRejection>,
) -> Response {
    let result = match command {
        Ok(Json(Request { agent, command })) => match agent_name(&agent) {
            Ok(()) => execute(state, command, agent).await,
            Err(error) => Err(error),
        },
        Err(_) => Err("invalid agent request".into()),
    };
    match result {
        Ok(result) => Json(result).into_response(),
        Err(error) => (StatusCode::BAD_REQUEST, Json(json!({"error":error.0}))).into_response(),
    }
}

async fn execute(state: State, command: Command, agent: String) -> Result<Value> {
    match command {
        Command::Suggest(input) => complete(&state, input, false).await,
        Command::Context(input) => complete(&state, input, true).await,
        Command::Evaluate(input) => evaluate::run(&state, input).await,
        Command::Diffuse(input) => rewrite(state, input, agent).await,
        Command::WordsAlternatives {
            source,
            word,
            model,
        } => {
            let text = state.0.agent_files.source(&source)?;
            let (start, _) = text
                .match_indices(&word)
                .find(|&(i, word)| {
                    !word.is_empty()
                        && !text[..i].ends_with(char::is_alphanumeric)
                        && !text[i + word.len()..].starts_with(char::is_alphanumeric)
                })
                .ok_or("word not found in supplied text")?;
            let before = &text[..start];
            let result = decode(
                words::alternatives(
                    ExtractState(state),
                    Json(words::Selection {
                        before: before.into(),
                        word,
                        model,
                    }),
                )
                .await,
            )
            .await?;
            check_inference(
                result,
                "word alternatives failed; check the selected model and word",
            )
        }
        Command::WordsSurprise { source, model } => {
            let text = state.0.agent_files.source(&source)?;
            let result = decode(
                words::surprise(ExtractState(state), Json(words::Document { text, model })).await,
            )
            .await?;
            check_inference(
                result,
                "word scoring failed; check the selected model and text",
            )
        }
        command => {
            let ready = matches!(command, Command::Status) && state.0.fast.healthy().await;
            let writes = state.0.agent_writes.clone().lock_owned().await;
            tokio::task::spawn_blocking(move || {
                let _writes = writes;
                disk(&state, command, ready, &agent)
            })
            .await
            .map_err(|_| Error("local file operation failed".into()))?
        }
    }
}

fn disk(state: &State, command: Command, ready: bool, agent: &str) -> Result<Value> {
    let files = &state.0.agent_files;
    let models = &state.0.models;
    match command {
        Command::Draft => files.draft(),
        Command::Status | Command::SettingsGet => {
            let mut view = value(models.settings())?;
            view["switches"] = files.switches()?;
            if matches!(command, Command::Status) {
                let installed = models
                    .registry()
                    .entries()
                    .into_iter()
                    .filter(|entry| entry.installed)
                    .collect::<Vec<_>>();
                Ok(
                    json!({"app_running":true, "engine_ready":ready, "selected_model":view["model"], "installed_models":installed, "settings":view}),
                )
            } else {
                Ok(view)
            }
        }
        Command::SettingsUpdate(patch) => {
            let mut view = value(models.update_agent_settings(patch.into(), || {
                files.audit_setting(agent, "settings_update")
            })?)?;
            view["switches"] = files.switches()?;
            Ok(view)
        }
        Command::TextsSwitch { path, on } => {
            patch_text(state, path, Some(on), None, "texts_switch", agent)
        }
        Command::TextsShare { path, share } => {
            patch_text(state, path, None, Some(share), "texts_share", agent)
        }
        command @ (Command::PromptReplace { .. }
        | Command::TextsAdd { .. }
        | Command::TextsUpdate { .. }
        | Command::TextsDelete { .. }) => {
            let forget = match &command {
                Command::TextsDelete { path, .. } => Some(path.clone()),
                _ => None,
            };
            let disable = match &command {
                Command::TextsAdd { path, .. } | Command::TextsUpdate { path, .. } => {
                    Some(path.clone())
                }
                _ => None,
            };
            models.mutate_agent_files(forget.as_deref(), disable.as_deref(), || {
                files.command(command, agent)
            })
        }
        Command::TextsList => Ok(json!({"texts":models.settings().texts})),
        command => files.command(command, agent),
    }
}

fn patch_text(
    state: &State,
    path: String,
    on: Option<bool>,
    share: Option<f64>,
    tool: &str,
    agent: &str,
) -> Result<Value> {
    let patch = settings::Update {
        model: None,
        temperature: None,
        tokens: None,
        texts: Some(vec![settings::TextUpdate { path, on, share }]),
    };
    let view = state
        .0
        .models
        .update_agent_settings(patch, || state.0.agent_files.audit_setting(agent, tool))?;
    value(view)
}

async fn complete(state: &State, input: Completion, preview: bool) -> Result<Value> {
    let _lease = state.0.models.registry().workers.read().await;
    let snapshot = state.clone();
    let (text, selection) = tokio::task::spawn_blocking(move || {
        let text = snapshot.0.agent_files.source(&input.source)?;
        let models = &snapshot.0.models;
        let selection = if preview {
            models.preview(input.generation.into())?
        } else {
            models.variant(input.generation.into())?
        };
        Ok::<_, Error>((text, selection))
    })
    .await
    .map_err(|_| Error("could not prepare prompt".into()))??;
    if preview {
        let state = state.clone();
        return tokio::task::spawn_blocking(move || {
            let (context, prompt) = context::render(&state.0.models, selection, &text);
            let mut context = value(context)?;
            context["prompt"] = Value::String(prompt);
            Ok(context)
        })
        .await
        .map_err(|_| Error("could not render prompt".into()))?;
    }
    let prompt = selection.render(&text).prompt;
    let choices = &selection.choices;
    let start = std::time::Instant::now();
    let result = state
        .0
        .fast
        .generate_for_selection(
            GenerationRequest {
                prompt: &prompt,
                model: selection.path.as_deref(),
                max_tokens: choices.tokens,
                temperature: choices.temperature,
                stop: STOP,
            },
            selection.revision,
        )
        .await
        .map_err(|_| {
            Error(
                "completion failed; check model readiness, prompt length, or concurrent generation"
                    .into(),
            )
        })?;
    let suggestion = shape(
        &result.text,
        &text,
        result.finish_reason == "length" && result.completion_tokens >= choices.tokens,
    );
    Ok(json!({"suggestion":suggestion,"model":choices.model,"ms":start.elapsed().as_millis()}))
}

async fn decode(response: Response) -> Result<Value> {
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 8 * 1024 * 1024)
        .await
        .map_err(|_| Error("invalid or oversized engine response".into()))?;
    let value = serde_json::from_slice::<Value>(&bytes)
        .map_err(|_| Error(format!("engine request failed ({status})")))?;
    if status.is_success() {
        Ok(value)
    } else {
        Err(Error(
            value["error"]
                .as_str()
                .unwrap_or("engine request failed")
                .into(),
        ))
    }
}

fn check_inference(value: Value, failure: &str) -> Result<Value> {
    if value["model"].as_str().is_none_or(str::is_empty) {
        Err(failure.into())
    } else {
        Ok(value)
    }
}

async fn rewrite(state: State, input: Diffusion, agent: String) -> Result<Value> {
    if input.apply.is_some() {
        confirmed(input.confirm)?;
        if !matches!(input.source, super::Source::File(_)) {
            return Err("--apply requires --file".into());
        }
    }
    let text = state.0.agent_files.source(&input.source)?;
    let (start, end) = span(&text, input.start, input.end)?;
    let requested_model = input.model.clone();
    let response = diffuse::diffuse(
        ExtractState(state.clone()),
        Json(diffuse::Selection {
            before: text[..start].into(),
            span: text[start..end].into(),
            after: text[end..].into(),
            model: input.model,
        }),
    )
    .await;
    if !response.status().is_success() {
        return decode(response).await;
    }
    let bytes = to_bytes(response.into_body(), 16 * 1024 * 1024)
        .await
        .map_err(|_| Error("diffusion stream failed or exceeded its limit".into()))?;
    let mut alternatives = Vec::new();
    let mut states = Vec::new();
    let mut done = None;
    for line in bytes.split(|&b| b == b'\n').filter(|line| !line.is_empty()) {
        let frame: Value =
            serde_json::from_slice(line).map_err(|_| Error("invalid diffusion frame".into()))?;
        if frame["done"] == true {
            done = Some(frame);
            break;
        }
        if frame["text"].is_string() && frame["keep"] == true {
            alternatives.push(frame);
        } else if input.states && frame["state"].is_array() {
            states.push(frame);
        }
    }
    let done = done.ok_or("diffusion stream ended before completion")?;
    if done["error"].is_string() || done["cancelled"] == true {
        return Err("diffusion failed or was cancelled".into());
    }
    let mut output = json!({"model":requested_model.map(Value::String).unwrap_or_else(||done["model"].clone()),
        "ms":done["ms"], "span":[input.start,input.end], "alternatives":alternatives});
    if input.states {
        output["states"] = json!(states);
    }
    if let Some(index) = input.apply {
        let replacement = alternatives
            .iter()
            .find(|row| row["alt"].as_u64() == Some(index as u64))
            .and_then(|row| row["text"].as_str())
            .ok_or("no kept alternative with that index; file unchanged")?;
        let inserted_chars = replacement.chars().count();
        let patched = format!("{}{replacement}{}", &text[..start], &text[end..]);
        let writes = state.0.agent_writes.clone().lock_owned().await;
        tokio::task::spawn_blocking(move || {
            let _writes = writes;
            let disable = match &input.source {
                super::Source::File(path) => state.0.agent_files.relative_sample(path),
                _ => None,
            };
            state
                .0
                .models
                .mutate_agent_files(None, disable.as_deref(), || {
                    state.0.agent_files.apply_diffusion(
                        &input.source,
                        &text,
                        (&patched, &text[start..end], inserted_chars),
                        &agent,
                        [input.start, input.end],
                    )
                })
        })
        .await
        .map_err(|_| Error("apply failed".into()))??;
        output["applied"] = json!(index);
    }
    Ok(output)
}

fn span(text: &str, start: usize, end: usize) -> Result<(usize, usize)> {
    if start >= end || end - start > 300 {
        return Err("span must hold 1 to 300 characters".into());
    }
    let mut boundaries = text
        .char_indices()
        .map(|(i, _)| i)
        .chain(std::iter::once(text.len()));
    let start_byte = boundaries
        .nth(start)
        .ok_or("span starts past end of text")?;
    let end_byte = boundaries
        .nth(end - start - 1)
        .ok_or("span ends past end of text")?;
    Ok((start_byte, end_byte))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn span_uses_exclusive_character_offsets() {
        assert_eq!(span("Aé🌊!", 1, 3).unwrap(), (1, 7));
        assert_eq!(span("Aé🌊!", 2, 4).unwrap(), (3, 8));
        assert!(span("Aé🌊!", 2, 5).is_err());
        assert!(span("Aé🌊!", 2, 2).is_err());
    }
}
