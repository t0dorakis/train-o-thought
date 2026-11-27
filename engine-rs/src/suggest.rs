use crate::{
    State,
    events::{Confidence, Event},
    fast::GenerationRequest,
    inkling,
    prompt::{base_prompt, is_space, shape},
};
use axum::{Json, extract::State as ExtractState};
use serde::{Deserialize, Serialize};
use std::time::Instant;
use uuid::Uuid;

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
    // Missing and unknown tiers are fast, matching the Python engine.
    let slow = body.tier == "slow";
    let (max_tokens, sentences, stop) = if slow { (48, 2, "\n\n") } else { (12, 1, "\n") };
    let tier = if slow { "slow" } else { "fast" };
    let selection = state.0.models.snapshot(slow);
    let samples = state.0.models.load_samples(&selection.voice).await;
    if selection.model == inkling::MODEL_ID {
        let Some(worker) = &state.0.inkling else {
            return Json(offer);
        };
        if let Some(suggestion) = worker.suggest(&samples, &body.text, slow).await {
            offer.suggestion = suggestion;
            offer.model = selection.model;
            offer.ms = (start.elapsed().as_secs_f64() * 1000.0).round() as u64;
            state
                .0
                .events
                .append(Event::generated(
                    &offer,
                    tier,
                    &selection.voice,
                    &body.text,
                    None,
                ))
                .await;
        } else {
            state
                .0
                .events
                .append(Event::Error {
                    tier,
                    error: "Inkling generation failed",
                })
                .await;
        }
        return Json(offer);
    }
    let prompt = base_prompt(&samples, &body.text);
    let mut confidence = None;
    if !prompt.trim_matches(is_space).is_empty() {
        let Ok(generated) = state
            .0
            .fast
            .generate(GenerationRequest {
                prompt: &prompt,
                model: selection.path.as_deref(),
                max_tokens,
                stop: &[stop],
            })
            .await
        else {
            state
                .0
                .events
                .append(Event::Error {
                    tier,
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
            sentences,
            generated.completion_tokens >= max_tokens,
        );
    }
    offer.model = selection.model;
    offer.ms = (start.elapsed().as_secs_f64() * 1000.0).round() as u64;
    state
        .0
        .events
        .append(Event::generated(
            &offer,
            tier,
            &selection.voice,
            &body.text,
            confidence,
        ))
        .await;
    Json(offer)
}
