pub mod bench;
mod child_io;
mod config;
mod events;
pub mod fast;
mod inkling;
mod models;
pub mod prompt;
pub mod stats;
mod suggest;
pub mod supervisor;
mod voice;
pub mod voice_build;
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
    models: models::Models,
    fast: fast::FastWorker,
    words: Option<words::WordsWorker>,
    events: events::EventLog,
    inkling: Option<inkling::Inkling>,
}

impl State {
    pub fn new(mut config: Config) -> Result<Self, Box<dyn std::error::Error>> {
        let fast = fast::FastWorker::with_management(&config.fast_url, config.managed_fast.take())?;
        let models = models::Models::new(&config)?;
        let words = config.words.take().map(words::WordsWorker::new);
        let events = events::EventLog::new(config.event_log.clone());
        let inkling = config
            .slow_model_dir
            .as_deref()
            .map(|dir| inkling::Inkling::new(&config.inkling_python, dir));
        Ok(Self(Arc::new(Engine {
            models,
            fast,
            words,
            events,
            inkling,
        })))
    }

    pub async fn start_fast(&self) {
        self.0.fast.start().await;
    }

    pub async fn shutdown_fast(&self) {
        self.0.fast.shutdown().await;
    }

    pub async fn shutdown_words(&self) {
        if let Some(words) = &self.0.words {
            words.shutdown().await;
        }
    }

    /// Reap Inkling after the HTTP server has stopped accepting requests.
    pub async fn shutdown_inkling(&self) {
        if let Some(worker) = &self.0.inkling {
            worker.shutdown().await;
        }
    }
}

pub fn router(state: State) -> Router {
    Router::new()
        .route("/suggest", post(suggest::suggest))
        .route("/displayed", post(events::displayed))
        .route("/feedback", post(events::feedback))
        .route("/metaphors", post(inkling::metaphors))
        .route("/health", get(health))
        .route("/models", get(models::get).post(models::post))
        .route("/alternatives", post(words::alternatives))
        .route("/surprise", post(words::surprise))
        .layer(DefaultBodyLimit::max(8 * 1024 * 1024))
        .with_state(state)
}

#[derive(Serialize)]
struct Health {
    ok: bool,
    #[serde(flatten)]
    models: models::ModelState,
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
    let models = state.0.models.status().await;
    (status, Json(Health { ok, models }))
}
