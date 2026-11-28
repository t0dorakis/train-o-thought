use crate::{
    State,
    events::{Confidence, Event},
    fast::GenerationRequest,
    prompt::{is_space, shape},
};
use axum::{Json, extract::State as ExtractState};
use serde::{Deserialize, Serialize};
use std::time::Instant;
use uuid::Uuid;

#[derive(Deserialize)]
pub(crate) struct SuggestRequest {
    #[serde(default)]
    pub(crate) text: String,
}

pub(crate) const MAX_TOKENS: u32 = 12;
pub(crate) const MAX_SENTENCES: usize = 1;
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

pub(crate) async fn suggest(
    ExtractState(state): ExtractState<State>,
    Json(body): Json<SuggestRequest>,
) -> Json<SuggestResponse> {
    let start = Instant::now();
    let mut offer = SuggestResponse {
        suggestion: String::new(),
        model: String::new(),
        ms: 0,
        id: Uuid::new_v4().simple().to_string(),
    };
    let snapshot = state.clone();
    let Ok((selection, prompt, draft)) = tokio::task::spawn_blocking(move || {
        let selection = snapshot.0.models.snapshot();
        let prompt = selection.render(&body.text, false).prompt;
        (selection, prompt, body.text)
    })
    .await
    else {
        return Json(offer);
    };
    let choices = selection.choices;
    let mut confidence = None;
    if !prompt.trim_matches(is_space).is_empty() {
        let Ok(generated) = state
            .0
            .fast
            .generate(GenerationRequest {
                prompt: &prompt,
                model: selection.path.as_deref(),
                max_tokens: choices.tokens,
                temperature: choices.temperature,
                stop: STOP,
            })
            .await
        else {
            state
                .0
                .events
                .append(Event::Error {
                    tier: "fast",
                    error: "base generation failed",
                })
                .await;
            return Json(offer);
        };
        confidence = generated
            .logprobs
            .as_deref()
            .and_then(Confidence::from_logprobs);
        offer.suggestion = shape(
            &generated.text,
            &draft,
            MAX_SENTENCES,
            generated.finish_reason == "length" && generated.completion_tokens >= choices.tokens,
        );
    }
    offer.model = choices.model;
    offer.ms = (start.elapsed().as_secs_f64() * 1000.0).round() as u64;
    state
        .0
        .events
        .append(Event::generated(
            &offer,
            "fast",
            &choices.voice,
            &draft,
            confidence,
        ))
        .await;
    Json(offer)
}
