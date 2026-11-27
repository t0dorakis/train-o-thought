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

const FAST_TOKENS: u32 = 12;

#[derive(Deserialize)]
pub(crate) struct SuggestRequest {
    #[serde(default)]
    text: String,
    #[serde(default)]
    tier: String,
}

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
    // Python treats missing and unknown tiers as fast. Slow is recognized but not wired in A.
    if body.tier == "slow" {
        return Json(offer);
    }
    let cfg = &state.0.config;
    let prompt = base_prompt("", &body.text);
    let mut confidence = None;
    if !prompt.trim_matches(is_space).is_empty() {
        let Ok(generated) = state
            .0
            .fast
            .generate(GenerationRequest {
                prompt: &prompt,
                model: cfg.fast_model_dir.as_deref(),
                max_tokens: FAST_TOKENS,
                stop: &["\n"],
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
            1,
            generated.completion_tokens >= FAST_TOKENS,
        );
    }
    offer.model.clone_from(&cfg.fast_model);
    offer.ms = (start.elapsed().as_secs_f64() * 1000.0).round() as u64;
    state
        .0
        .events
        .append(Event::generated(
            &offer, "fast", "none", &body.text, confidence,
        ))
        .await;
    Json(offer)
}
