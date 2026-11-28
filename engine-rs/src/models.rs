use crate::{
    Config, State,
    settings::{self, Choices, Files},
    voice::{NONE, Samples},
};
use axum::{
    Json,
    extract::{State as ExtractState, rejection::JsonRejection},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use tokenizers::Tokenizer;

pub(crate) struct Models {
    // Only startup-vetted local paths can go on the worker wire.
    base: BTreeMap<String, Option<String>>,
    current: Mutex<Current>,
    tokenizer: Mutex<Option<CachedTokenizer>>,
    samples: Samples,
    prompt_path: PathBuf,
    settings_path: PathBuf,
}

struct CachedTokenizer {
    path: String,
    tokenizer: Option<Arc<Tokenizer>>,
}

#[derive(Clone)]
struct Current {
    choices: Choices,
    files: Arc<Files>,
}

#[derive(Serialize)]
pub(crate) struct ModelState {
    models: Vec<String>,
    voices: Vec<String>,
    fast: String,
    voice: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Update {
    fast: Option<String>,
    voice: Option<String>,
}

pub(crate) struct Selection {
    pub(crate) choices: Choices,
    pub(crate) path: Option<String>,
    files: Arc<Files>,
    samples: Samples,
}

impl Selection {
    pub(crate) fn render(&self, text: &str, preview: bool) -> crate::prompt::Rendered {
        if self.choices.legacy_voice {
            let texts = self.samples.read(&self.choices.voice);
            crate::prompt::render(
                &self.files.template,
                text,
                preview,
                texts
                    .iter()
                    .map(|(path, cut, full)| (path.as_str(), cut.as_str(), full.as_str())),
            )
        } else {
            crate::prompt::render(
                &self.files.template,
                text,
                preview,
                self.choices.active(&self.files),
            )
        }
    }
}

impl Models {
    pub(crate) fn new(config: &Config) -> io::Result<Self> {
        if config.fast_model == RETIRED_ID {
            return Err(io::Error::other("TOT_FAST_MODEL must select a base model"));
        }
        let mut base = BTreeMap::new();
        if let Ok(entries) = fs::read_dir(&config.models_dir) {
            for entry in entries.flatten() {
                let Ok(id) = entry.file_name().into_string() else {
                    continue;
                };
                if id == RETIRED_ID {
                    continue;
                }
                if let Ok(path) = entry.path().canonicalize()
                    && is_base_model(&path)
                    && let Ok(path) = path.into_os_string().into_string()
                {
                    base.insert(id, Some(path));
                }
            }
        }
        // Preserve a borrowed worker's default unless explicitly overridden.
        if config
            .fast_model_dir
            .as_deref()
            .is_some_and(|path| !is_base_model(Path::new(path)))
        {
            return Err(io::Error::other(
                "TOT_FAST_MODEL_DIR must select a base model",
            ));
        }
        base.insert(config.fast_model.clone(), config.fast_model_dir.clone());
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
        let home = std::path::absolute(&config.home)?;
        let prompt_path = home.join("prompt.md");
        let settings_path = home.join(".train-o-thought/settings.json");
        let defaults = Choices::defaults(config.fast_model.clone(), voice, config.voice.is_some());
        let mut choices = Choices::load(&settings_path, defaults)?;
        if !base.contains_key(&choices.model) {
            choices.model.clone_from(&config.fast_model);
        }
        let files = Files::init(&prompt_path, &samples.dir)?;
        Ok(Self {
            base,
            current: Mutex::new(Current { choices, files }),
            tokenizer: Mutex::new(None),
            samples,
            prompt_path,
            settings_path,
        })
    }

    pub(crate) fn snapshot(&self) -> Selection {
        self.select(self.current.lock().unwrap().clone())
    }

    fn select(&self, Current { choices, files }: Current) -> Selection {
        Selection {
            path: self.base.get(&choices.model).cloned().flatten(),
            choices,
            files,
            samples: self.samples.clone(),
        }
    }

    pub(crate) fn tokenizer(&self, path: Option<&str>) -> Option<Arc<Tokenizer>> {
        let path = path?;
        let mut cached = self.tokenizer.lock().unwrap();
        if let Some(entry) = &*cached
            && entry.path == path
        {
            return entry.tokenizer.clone();
        }
        let tokenizer = Tokenizer::from_file(Path::new(path).join("tokenizer.json"))
            .ok()
            .map(Arc::new);
        *cached = Some(CachedTokenizer {
            path: path.to_owned(),
            tokenizer: tokenizer.clone(),
        });
        tokenizer
    }

    pub(crate) fn settings(&self) -> settings::View {
        self.settings_view(self.snapshot())
    }

    pub(crate) fn update_settings(
        &self,
        update: settings::Update,
    ) -> Result<settings::View, StatusCode> {
        if update
            .model
            .as_ref()
            .is_some_and(|id| !self.base.contains_key(id))
        {
            return Err(StatusCode::BAD_REQUEST);
        }
        let mut current = self.current.lock().unwrap();
        let mut choices = current.choices.clone();
        choices
            .apply(update, &current.files)
            .map_err(|_| StatusCode::BAD_REQUEST)?;
        choices.save(&self.settings_path).map_err(io_status)?;
        current.choices = choices;
        let selection = self.select(current.clone());
        drop(current);
        Ok(self.settings_view(selection))
    }

    pub(crate) fn rescan(&self) -> Result<settings::View, StatusCode> {
        let mut current = self.current.lock().unwrap();
        current.files = Files::read(&self.prompt_path, &self.samples.dir).map_err(io_status)?;
        let selection = self.select(current.clone());
        drop(current);
        Ok(self.settings_view(selection))
    }

    fn settings_view(&self, selection: Selection) -> settings::View {
        let tokenizer = self.tokenizer(selection.path.as_deref());
        let choices = &selection.choices;
        settings::View {
            model: choices.model.clone(),
            models: self
                .base
                .keys()
                .map(|id| settings::Model {
                    id: id.clone(),
                    trial: TRIAL_MODELS.contains(&id.as_str()),
                })
                .collect(),
            temperature: choices.temperature,
            tokens: choices.tokens,
            texts: selection.files.view(choices, tokenizer.as_deref()),
            prompt_path: self.prompt_path.clone(),
        }
    }

    pub(crate) async fn status(&self) -> ModelState {
        let voices = self.voices().await;
        self.view(voices, &self.current.lock().unwrap().choices)
    }

    async fn voices(&self) -> Vec<String> {
        let samples = self.samples.clone();
        tokio::task::spawn_blocking(move || samples.voices())
            .await
            .unwrap_or_else(|_| vec![NONE.into()])
    }

    fn apply_legacy(
        &self,
        voices: Vec<String>,
        body: Result<Json<Update>, JsonRejection>,
    ) -> Response {
        let mut current = self.current.lock().unwrap();
        let result = (|| {
            let Json(update) = body.map_err(|rejection| {
                if rejection.status() == StatusCode::PAYLOAD_TOO_LARGE {
                    (StatusCode::PAYLOAD_TOO_LARGE, "invalid update")
                } else {
                    (StatusCode::BAD_REQUEST, "invalid update")
                }
            })?;
            let mut choices = current.choices.clone();
            if let Some(voice) = update.voice {
                if !voices.contains(&voice) {
                    return Err((StatusCode::BAD_REQUEST, "unknown voice"));
                }
                choices.voice = voice;
                choices.legacy_voice = true;
            }
            if let Some(fast) = update.fast {
                if !self.base.contains_key(&fast) {
                    return Err((StatusCode::BAD_REQUEST, "unknown model"));
                }
                choices.model = fast;
            }
            choices
                .save(&self.settings_path)
                .map_err(|error| (io_status(error), "could not save settings"))?;
            current.choices = choices;
            Ok(())
        })();
        let state = self.view(voices, &current.choices);
        match result {
            Ok(()) => Json(state).into_response(),
            Err((status, error)) => (status, Json(UpdateError { error, state })).into_response(),
        }
    }

    fn view(&self, voices: Vec<String>, choices: &Choices) -> ModelState {
        ModelState {
            models: self.base.keys().cloned().collect(),
            voices,
            fast: choices.model.clone(),
            voice: choices.voice.clone(),
        }
    }
}

fn io_status(error: io::Error) -> StatusCode {
    eprintln!("settings I/O failed: {error}");
    StatusCode::INTERNAL_SERVER_ERROR
}

const TRIAL_MODELS: [&str; 2] = ["lfm2.5-2.6b-base-4bit", "nano-imp-1b-4bit"];
// Exclude the retired chat snapshot even when it is stored under a local alias.
const RETIRED_ID: &str = "inkling-2-mini-4bit";

pub(crate) fn is_base_model(path: &Path) -> bool {
    fs::read(path.join("config.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        .is_some_and(|config| {
            !config["model_type"]
                .as_str()
                .is_some_and(|kind| kind.starts_with("inkling"))
        })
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
    let voices = state.0.models.voices().await;
    tokio::task::spawn_blocking(move || state.0.models.apply_legacy(voices, body))
        .await
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}
