mod config;
mod events;
pub mod fast;
pub mod prompt;
pub mod stats;
mod suggest;
mod words;

use axum::{
    Json, Router,
    extract::DefaultBodyLimit,
    http::StatusCode,
    routing::{get, post},
};
use serde::Serialize;
use std::sync::Arc;

pub use config::Config;
pub use words::WordsConfig;

/// Shared router state. Clone cheaply; don't hold state locks across inference.
#[derive(Clone)]
pub struct State(Arc<Engine>);

struct Engine {
    config: Config,
    fast: fast::FastWorker,
    words: Option<words::WordsWorker>,
    events: events::EventLog,
}

impl State {
    pub fn new(mut config: Config) -> Result<Self, Box<dyn std::error::Error>> {
        let fast = fast::FastWorker::new(&config.fast_url)?;
        let words = config.words.take().map(words::WordsWorker::new);
        let events = events::EventLog::new(config.event_log.clone());
        Ok(Self(Arc::new(Engine {
            config,
            fast,
            words,
            events,
        })))
    }

    pub async fn shutdown_words(&self) {
        if let Some(words) = &self.0.words {
            words.shutdown().await;
        }
    }
}

pub fn router(state: State) -> Router {
    Router::new()
        .route("/suggest", post(suggest::suggest))
        .route("/displayed", post(events::displayed))
        .route("/feedback", post(events::feedback))
        .route("/health", get(health))
        .route("/alternatives", post(words::alternatives))
        .route("/surprise", post(words::surprise))
        .layer(DefaultBodyLimit::max(8 * 1024 * 1024))
        .with_state(state)
}

#[derive(Serialize)]
struct Health {
    ok: bool,
}

async fn health(
    axum::extract::State(state): axum::extract::State<State>,
) -> (StatusCode, Json<Health>) {
    let ok = state.0.fast.healthy().await;
    let status = if ok {
        StatusCode::OK
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    };
    (status, Json(Health { ok }))
}
