pub mod agent;
pub mod bench;
mod child_io;
pub mod compare;
mod config;
mod context;
mod diffuse;
mod evaluate;
mod events;
pub mod fast;
mod inference;
mod model_tokenizer;
mod models;
mod prompt;
#[path = "../../shared/provenance.rs"]
mod provenance;
mod registry;
mod settings;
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
pub use diffuse::DiffuseConfig;
pub use words::WordsConfig;

/// Shared router state. Clone cheaply; don't hold state locks across inference.
#[derive(Clone)]
pub struct State(Arc<Engine>);

struct Engine {
    models: models::Models,
    fast: fast::FastWorker,
    words: Option<words::WordsWorker>,
    diffuse: Option<diffuse::DiffuseWorker>,
    events: events::EventLog,
    agent_files: agent::Files,
    agent_evaluation: tokio::sync::Mutex<()>,
    agent_writes: Arc<tokio::sync::Mutex<()>>,
}

impl State {
    pub fn new(config: Config) -> Result<Self, Box<dyn std::error::Error>> {
        Self::build(config, None)
    }

    pub fn for_app(
        config: Config,
        draft: std::path::PathBuf,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        Self::build(config, Some(draft))
    }

    fn build(
        mut config: Config,
        draft: Option<std::path::PathBuf>,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let agent_files = agent::Files::new(
            config.home.clone(),
            config.samples_dir.clone(),
            draft.clone(),
        );
        let models = models::Models::with_draft(&config, draft)?;
        let fast = fast::FastWorker::with_management(
            config.fast_url.as_ref(),
            config.managed_fast.take(),
        )?;
        let words = config.words.take().map(words::WordsWorker::new);
        let diffuse = config.diffuse.take().map(diffuse::DiffuseWorker::new);
        let events = events::EventLog::new(config.event_log.clone());
        Ok(Self(Arc::new(Engine {
            models,
            fast,
            words,
            diffuse,
            events,
            agent_files,
            agent_evaluation: Default::default(),
            agent_writes: Default::default(),
        })))
    }

    pub async fn start_fast(&self) {
        let _workers = self.0.models.registry().workers.read().await;
        let selection = self.0.models.snapshot();
        if selection.installed {
            self.0.fast.start(selection.path.as_deref()).await;
        }
    }

    pub async fn shutdown_fast(&self) {
        self.0.models.registry().stopping.send_replace(true);
        self.0.fast.shutdown().await;
    }

    pub async fn shutdown_words(&self) {
        if let Some(words) = &self.0.words {
            words.shutdown().await;
        }
        if let Some(diffuse) = &self.0.diffuse {
            diffuse.shutdown().await;
        }
    }
}

pub fn router(state: State) -> Router {
    routes().with_state(state)
}

pub fn app_router(state: State, token: &str) -> Router {
    use axum::{
        extract::Request,
        http::HeaderValue,
        middleware::{self, Next},
        response::IntoResponse,
    };
    let bearer = HeaderValue::from_str(&format!("Bearer {token}")).expect("generated token");
    routes()
        .route("/agent", post(agent::rpc))
        .route_layer(middleware::from_fn(move |request: Request, next: Next| {
            let authorized =
                request.headers().get(axum::http::header::AUTHORIZATION) == Some(&bearer);
            async move {
                if authorized {
                    next.run(request).await
                } else {
                    StatusCode::UNAUTHORIZED.into_response()
                }
            }
        }))
        .with_state(state)
}

fn routes() -> Router<State> {
    Router::new()
        .route("/suggest", post(suggest::suggest))
        .route("/context", post(context::context))
        .route("/displayed", post(events::displayed))
        .route("/feedback", post(events::feedback))
        .route("/health", get(health))
        .route("/settings", get(settings::get).post(settings::post))
        .route("/models", get(registry::list))
        .route("/models/download", post(registry::download))
        .route("/models/cancel", post(registry::cancel))
        .route("/models/delete", post(registry::delete))
        .route("/rescan", post(settings::rescan))
        .route("/texts/delete", post(settings::delete))
        .route("/alternatives", post(words::alternatives))
        .route("/surprise", post(words::surprise))
        .route("/diffuse", post(diffuse::diffuse))
        .layer(DefaultBodyLimit::max(8 * 1024 * 1024))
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
