use crate::{
    State,
    events::{Confidence, Event},
    fast::GenerationRequest,
    prompt::{base_prompt, is_space, shape},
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
pub(crate) const STOP: &[&str] = &["\n"];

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
    let selection = state.0.models.snapshot();
    let samples = state.0.models.load_samples(&selection.voice).await;
    let prompt = base_prompt(&samples, &body.text);
    let mut confidence = None;
    if !prompt.trim_matches(is_space).is_empty() {
        let Ok(generated) = state
            .0
            .fast
            .generate(GenerationRequest {
                prompt: &prompt,
                model: selection.path.as_deref(),
                max_tokens: MAX_TOKENS,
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
            &body.text,
            MAX_SENTENCES,
            generated.completion_tokens >= MAX_TOKENS,
        );
    }
    offer.model = selection.model;
    offer.ms = (start.elapsed().as_secs_f64() * 1000.0).round() as u64;
    state
        .0
        .events
        .append(Event::generated(
            &offer,
            "fast",
            &selection.voice,
            &body.text,
            confidence,
        ))
        .await;
    Json(offer)
}
