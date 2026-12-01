use crate::{
    State,
    events::{Confidence, Event},
    fast::{FastWorker, GenerationError, GenerationRequest, TokenLogprob},
    models::Selection,
    prompt::{is_space, shape},
};
use axum::{
    Json,
    extract::State as ExtractState,
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize};
use std::time::Instant;
use uuid::Uuid;

#[derive(Deserialize)]
pub(crate) struct SuggestRequest {
    #[serde(default)]
    pub(crate) text: String,
}

pub(crate) const MAX_TOKENS: u32 = 12;
// A worker newline stop can swallow the first token of a useful completion.
// Generate within the token budget, then find the first nonempty line locally.
pub(crate) const STOP: &[&str] = &[];

#[derive(Serialize)]
pub(crate) struct SuggestResponse {
    suggestion: String,
    model: String,
    ms: u64,
    id: String,
}

// Render on the blocking preparation task, then use the same generation and
// shaping for the app and agent. Callers own timing, logging and blank policy.
pub(crate) struct Prepared {
    pub(crate) selection: Selection,
    pub(crate) draft: String,
    prompt: String,
}

impl Prepared {
    pub(crate) fn new(selection: Selection, draft: String) -> Self {
        let prompt = selection.render(&draft).prompt;
        Self {
            selection,
            draft,
            prompt,
        }
    }

    fn is_blank(&self) -> bool {
        self.prompt.trim_matches(is_space).is_empty()
    }

    pub(crate) async fn generate(&self, worker: &FastWorker) -> Result<Completed, GenerationError> {
        generate(worker, &self.selection, &self.prompt, &self.draft).await
    }
}

pub(crate) struct Completed {
    pub(crate) suggestion: String,
    logprobs: Option<Vec<TokenLogprob>>,
}

pub(crate) async fn generate(
    worker: &FastWorker,
    selection: &Selection,
    prompt: &str,
    draft: &str,
) -> Result<Completed, GenerationError> {
    let choices = &selection.choices;
    let generated = worker
        .generate_for_selection(
            GenerationRequest {
                prompt,
                model: selection.path.as_deref(),
                max_tokens: choices.tokens,
                temperature: choices.temperature,
                stop: STOP,
            },
            selection.revision,
        )
        .await?;
    let suggestion = shape(
        &generated.text,
        draft,
        generated.finish_reason == "length" && generated.completion_tokens >= choices.tokens,
    );
    Ok(Completed {
        suggestion,
        logprobs: generated.logprobs,
    })
}

pub(crate) async fn suggest(
    ExtractState(state): ExtractState<State>,
    Json(body): Json<SuggestRequest>,
) -> Response {
    let _workers = state.0.models.registry().workers.read().await;
    let start = Instant::now();
    let mut offer = SuggestResponse {
        suggestion: String::new(),
        model: String::new(),
        ms: 0,
        id: Uuid::new_v4().simple().to_string(),
    };
    let snapshot = state.clone();
    let Ok(input) =
        tokio::task::spawn_blocking(move || Prepared::new(snapshot.0.models.snapshot(), body.text))
            .await
    else {
        return Json(offer).into_response();
    };
    if !input.selection.installed {
        return crate::registry::not_installed(&input.selection.choices.model).into_response();
    }
    let mut confidence = None;
    if !input.is_blank() {
        let result = input.generate(&state.0.fast).await;
        let Ok(completed) = result else {
            if let Err(GenerationError::Native(error)) = result {
                eprintln!("native completion failed: {error}");
            }
            state
                .0
                .events
                .append(Event::Error {
                    tier: "fast",
                    error: "base generation failed",
                })
                .await;
            return Json(offer).into_response();
        };
        confidence = completed
            .logprobs
            .as_deref()
            .and_then(Confidence::from_logprobs);
        offer.suggestion = completed.suggestion;
    }
    offer.model = input.selection.choices.model;
    offer.ms = (start.elapsed().as_secs_f64() * 1000.0).round() as u64;
    state
        .0
        .events
        .append(Event::generated(&offer, "fast", &input.draft, confidence))
        .await;
    Json(offer).into_response()
}
