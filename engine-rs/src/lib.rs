mod config;
pub mod fast;
pub mod prompt;
mod suggest;

use axum::{
    Json, Router,
    extract::DefaultBodyLimit,
    http::StatusCode,
    routing::{get, post},
};
use serde::Serialize;
use std::sync::Arc;

pub use config::Config;

/// Shared router state. Clone cheaply; don't hold state locks across inference.
#[derive(Clone)]
pub struct State(Arc<Engine>);

struct Engine {
    config: Config,
    fast: fast::FastWorker,
}

impl State {
    pub fn new(config: Config) -> Result<Self, Box<dyn std::error::Error>> {
        let fast = fast::FastWorker::new(&config.fast_url)?;
        Ok(Self(Arc::new(Engine { config, fast })))
    }
}

pub fn router(state: State) -> Router {
    Router::new()
        .route("/suggest", post(suggest::suggest))
        .route("/health", get(health))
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
