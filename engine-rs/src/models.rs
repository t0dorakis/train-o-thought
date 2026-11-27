use crate::{
    Config, State,
    inkling::MODEL_ID as INKLING_ID,
    voice::{NONE, Samples},
};
use axum::{
    Json,
    extract::{State as ExtractState, rejection::JsonRejection},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs, io, sync::Mutex};

pub(crate) struct Models {
    // App-facing IDs map only to startup-vetted paths; None selects the worker default.
    base: BTreeMap<String, Option<String>>,
    inkling_enabled: bool,
    choices: Mutex<Choices>,
    samples: Samples,
}

#[derive(Clone, Serialize)]
struct Choices {
    fast: String,
    slow: String,
    voice: String,
}

#[derive(Serialize)]
pub(crate) struct ModelState {
    models: Vec<String>,
    voices: Vec<String>,
    #[serde(flatten)]
    choices: Choices,
}

#[derive(Deserialize)]
pub(crate) struct Update {
    fast: Option<String>,
    slow: Option<String>,
    voice: Option<String>,
}

pub(crate) struct Selection {
    pub(crate) model: String,
    pub(crate) path: Option<String>,
    pub(crate) voice: String,
}

impl Models {
    pub(crate) fn new(config: &Config) -> io::Result<Self> {
        let inkling_enabled = config.slow_model_dir.is_some();
        if config.fast_model == INKLING_ID && !inkling_enabled {
            return Err(io::Error::other(
                "TOT_FAST_MODEL selects Inkling but TOT_SLOW_MODEL is not configured",
            ));
        }
        let mut base = BTreeMap::new();
        if let Ok(entries) = fs::read_dir(&config.models_dir) {
            for entry in entries.flatten() {
                let Ok(id) = entry.file_name().into_string() else {
                    continue;
                };
                if id == INKLING_ID {
                    continue;
                }
                if let Ok(path) = entry.path().canonicalize()
                    && path.join("config.json").is_file()
                    && let Ok(path) = path.into_os_string().into_string()
                {
                    base.insert(id, Some(path));
                }
            }
        }
        // Preserve the borrowed worker's default unless explicitly overridden.
        if config.fast_model != INKLING_ID {
            base.insert(config.fast_model.clone(), config.fast_model_dir.clone());
        }
        let samples = Samples {
            dir: config.samples_dir.clone(),
            chars: config.sample_chars,
        };
        let voices = samples.voices();
        let voice = match &config.voice {
            Some(voice) if voices.contains(voice) => voice.clone(),
            Some(_) => NONE.into(),
            None => voices.get(1).cloned().unwrap_or_else(|| NONE.into()),
        };
        let choices = Choices {
            fast: config.fast_model.clone(),
            slow: if inkling_enabled {
                INKLING_ID.into()
            } else {
                config.fast_model.clone()
            },
            voice,
        };
        Ok(Self {
            base,
            inkling_enabled,
            choices: Mutex::new(choices),
            samples,
        })
    }

    pub(crate) fn snapshot(&self, slow: bool) -> Selection {
        let choices = self.choices.lock().unwrap();
        let model = if slow { &choices.slow } else { &choices.fast };
        Selection {
            model: model.clone(),
            path: self.base.get(model).cloned().flatten(),
            voice: choices.voice.clone(),
        }
    }

    pub(crate) async fn load_samples(&self, voice: &str) -> String {
        if voice == NONE {
            return String::new();
        }
        let samples = self.samples.clone();
        let voice = voice.to_owned();
        tokio::task::spawn_blocking(move || samples.load(&voice))
            .await
            .unwrap_or_default()
    }

    pub(crate) async fn status(&self) -> ModelState {
        let voices = self.voices().await;
        let choices = self.choices.lock().unwrap().clone();
        self.view(voices, choices)
    }

    async fn voices(&self) -> Vec<String> {
        let samples = self.samples.clone();
        tokio::task::spawn_blocking(move || samples.voices())
            .await
            .unwrap_or_else(|_| vec![NONE.into()])
    }

    fn apply(
        &self,
        choices: &mut Choices,
        voices: &[String],
        update: Update,
    ) -> Result<(), &'static str> {
        if update
            .voice
            .as_ref()
            .is_some_and(|voice| !voices.contains(voice))
        {
            return Err("unknown voice");
        }
        if [&update.fast, &update.slow]
            .into_iter()
            .flatten()
            .any(|id| !(self.base.contains_key(id) || self.inkling_enabled && id == INKLING_ID))
        {
            return Err("unknown model");
        }
        if let Some(fast) = update.fast {
            choices.fast = fast;
        }
        if let Some(slow) = update.slow {
            choices.slow = slow;
        }
        if let Some(voice) = update.voice {
            choices.voice = voice;
        }
        Ok(())
    }

    fn view(&self, voices: Vec<String>, choices: Choices) -> ModelState {
        ModelState {
            models: self
                .base
                .keys()
                .cloned()
                .chain(self.inkling_enabled.then(|| INKLING_ID.into()))
                .collect(),
            voices,
            choices,
        }
    }
}

pub(crate) async fn get(ExtractState(state): ExtractState<State>) -> Json<ModelState> {
    Json(state.0.models.status().await)
}

#[derive(Serialize)]
struct UpdateError {
    error: &'static str,
    #[serde(flatten)]
    state: ModelState,
}

pub(crate) async fn post(
    ExtractState(state): ExtractState<State>,
    body: Result<Json<Update>, JsonRejection>,
) -> Response {
    let models = &state.0.models;
    let voices = models.voices().await;
    let mut choices = models.choices.lock().unwrap();
    let (status, error) = match body {
        Ok(Json(update)) => match models.apply(&mut choices, &voices, update) {
            Ok(()) => return Json(models.view(voices, choices.clone())).into_response(),
            Err(error) => (StatusCode::BAD_REQUEST, error),
        },
        Err(rejection) if rejection.status() == StatusCode::PAYLOAD_TOO_LARGE => {
            (StatusCode::PAYLOAD_TOO_LARGE, "invalid update")
        }
        Err(_) => (StatusCode::BAD_REQUEST, "invalid update"),
    };
    (
        status,
        Json(UpdateError {
            error,
            state: models.view(voices, choices.clone()),
        }),
    )
        .into_response()
}
