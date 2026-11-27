//! Append one compatible JSONL row for each stage; the editor owns visibility and outcomes.

use crate::{State, fast::TokenLogprob, suggest::SuggestResponse};
use axum::{Json, extract::State as ExtractState, http::StatusCode};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    os::unix::fs::OpenOptionsExt,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Clone)]
pub(crate) struct EventLog(Arc<Mutex<PathBuf>>);

impl EventLog {
    pub(crate) fn new(path: PathBuf) -> Self {
        Self(Arc::new(Mutex::new(path)))
    }

    pub(crate) async fn append(&self, event: Event<'_>) {
        let line = serde_json::to_vec(&Row {
            ts: unix_now(),
            event,
        });
        let log = self.clone();
        let result = tokio::task::spawn_blocking(move || {
            let mut line = line?;
            line.push(b'\n');
            let path = log
                .0
                .lock()
                .map_err(|_| io::Error::other("event log lock poisoned"))?;
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            OpenOptions::new()
                .create(true)
                .append(true)
                .mode(0o600)
                .open(&*path)?
                .write_all(&line)
        })
        .await;
        // Do not change suggestion responses or leak the row to stderr if local logging fails.
        match result {
            Ok(Ok(())) => {}
            Ok(Err(err)) => eprintln!("event log append failed: {err}"),
            Err(err) => eprintln!("event log task failed: {err}"),
        }
    }
}

pub(crate) fn unix_now() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64()
}

#[derive(Serialize)]
struct Row<'a> {
    ts: f64,
    #[serde(flatten)]
    event: Event<'a>,
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum Event<'a> {
    Generated {
        #[serde(flatten)]
        offer: &'a SuggestResponse,
        tier: &'a str,
        voice: &'a str,
        doc_chars: usize,
        after_space: bool,
        after_newline: bool,
        after_punct: bool,
        #[serde(flatten)]
        confidence: Option<Confidence>,
    },
    Displayed {
        id: Option<String>,
    },
    Feedback(Feedback),
    Error {
        tier: &'a str,
        error: &'a str,
    },
}

impl<'a> Event<'a> {
    pub(crate) fn generated(
        offer: &'a SuggestResponse,
        tier: &'a str,
        voice: &'a str,
        text: &str,
        confidence: Option<Confidence>,
    ) -> Self {
        let tail = text.chars().next_back();
        Self::Generated {
            offer,
            tier,
            voice,
            doc_chars: text.chars().count(),
            after_space: matches!(tail, Some(' ' | '\t')),
            after_newline: tail == Some('\n'),
            // Python's empty slice also tests true for membership in the punctuation string.
            after_punct: matches!(tail, None | Some('.' | ',' | ';' | ':' | '!' | '?')),
            confidence,
        }
    }
}

#[derive(Deserialize)]
pub(crate) struct Display {
    id: Option<String>,
}

#[derive(Deserialize, Serialize)]
pub(crate) struct Feedback {
    id: Option<String>,
    outcome: Option<String>,
    accepted: Option<bool>,
    visible_ms: Option<u64>,
    suggestion: Option<String>,
    tier: Option<String>,
    model: Option<String>,
}

pub(crate) async fn displayed(
    ExtractState(state): ExtractState<State>,
    Json(body): Json<Display>,
) -> StatusCode {
    state
        .0
        .events
        .append(Event::Displayed { id: body.id })
        .await;
    StatusCode::NO_CONTENT
}

pub(crate) async fn feedback(
    ExtractState(state): ExtractState<State>,
    Json(body): Json<Feedback>,
) -> StatusCode {
    state.0.events.append(Event::Feedback(body)).await;
    StatusCode::NO_CONTENT
}

#[derive(Serialize)]
pub(crate) struct Confidence {
    lp_first: f64,
    lp_min: f64,
    lp_mean: f64,
    margin_first: Option<f64>,
    tokens: usize,
}

impl Confidence {
    pub(crate) fn from_logprobs(content: &[TokenLogprob]) -> Option<Self> {
        let mut lps = content.iter().filter_map(|token| token.logprob);
        let first = lps.next()?;
        let (min, sum, tokens) = lps.fold((first, first, 1), |(min, sum, n), lp| {
            (min.min(lp), sum + lp, n + 1)
        });
        let margin = match content.first()?.top_logprobs.as_slice() {
            [best, second, ..] => Some(rounded(best.logprob - second.logprob)),
            _ => None,
        };
        Some(Self {
            lp_first: rounded(first),
            lp_min: rounded(min),
            lp_mean: rounded(sum / tokens as f64),
            margin_first: margin,
            tokens,
        })
    }
}

fn rounded(value: f64) -> f64 {
    format!("{value:.3}").parse().unwrap_or(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn confidence_uses_available_scores_and_first_position_margin() {
        let content = serde_json::from_value::<Vec<TokenLogprob>>(json!([
            {"logprob": null},
            {"logprob": -0.1056, "top_logprobs": [{"logprob": -0.1056}, {"logprob": -1.25}]},
            {"logprob": -0.6006},
        ]))
        .unwrap();
        assert!(Confidence::from_logprobs(&[]).is_none());
        assert!(Confidence::from_logprobs(&content[..1]).is_none());
        let row = serde_json::to_value(Confidence::from_logprobs(&content).unwrap()).unwrap();
        assert_eq!(
            row,
            json!({"lp_first": -0.106, "lp_min": -0.601, "lp_mean": -0.353,
            "margin_first": null, "tokens": 2})
        );
    }
}
