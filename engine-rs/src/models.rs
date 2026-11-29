use crate::{
    Config,
    settings::{self, Choices, Files},
};
use axum::http::StatusCode;
use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use tokenizers::Tokenizer;

pub(crate) struct Models {
    default_checkpoint: Option<String>,
    // Only startup-vetted local paths can go on the worker wire.
    base: BTreeMap<String, Option<String>>,
    current: Mutex<Current>,
    tokenizer: Mutex<Option<CachedTokenizer>>,
    samples_dir: PathBuf,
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

pub(crate) struct Selection {
    pub(crate) choices: Choices,
    pub(crate) path: Option<String>,
    files: Arc<Files>,
}

impl Selection {
    pub(crate) fn render(&self, text: &str) -> crate::prompt::Rendered {
        crate::prompt::render(&self.files.template, text, self.choices.active(&self.files))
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
        // A borrowed worker's implicit default has no wire selector. Retain its
        // local checkpoint for compare.md when the owner explicitly names it.
        let default_checkpoint = base.get(&config.fast_model).cloned().flatten();
        base.insert(config.fast_model.clone(), config.fast_model_dir.clone());
        let home = std::path::absolute(&config.home)?;
        let prompt_path = home.join("prompt.md");
        let settings_path = home.join(".train-o-thought/settings.json");
        let defaults = Choices::defaults(config.fast_model.clone());
        let mut choices = Choices::load(&settings_path, defaults)?;
        if !base.contains_key(&choices.model) {
            choices.model.clone_from(&config.fast_model);
        }
        let files = Files::init(&prompt_path, &config.samples_dir)?;
        Ok(Self {
            default_checkpoint,
            base,
            current: Mutex::new(Current { choices, files }),
            tokenizer: Mutex::new(None),
            samples_dir: config.samples_dir.clone(),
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
        }
    }

    /// Compare a patch against the same saved settings, without writing it back.
    pub(crate) fn variant(&self, update: settings::Update) -> Result<Selection, &'static str> {
        let mut current = self.current.lock().unwrap().clone();
        let explicit_model = update.model.is_some();
        current.choices.apply(update, &current.files)?;
        if !self.base.contains_key(&current.choices.model) {
            return Err("unknown model");
        }
        let mut selection = self.select(current);
        if explicit_model && selection.path.is_none() {
            selection.path = Some(
                self.default_checkpoint
                    .clone()
                    .ok_or("explicit model has no local checkpoint")?,
            );
        }
        Ok(selection)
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

    /// Delete one scanned text file and forget its switch and share.
    pub(crate) fn delete_text(&self, path: &str) -> Result<settings::View, StatusCode> {
        let mut current = self.current.lock().unwrap();
        // Only a key from the last scan names a file; never interpret request paths.
        if !current.files.contains(path) {
            return Err(StatusCode::NOT_FOUND);
        }
        let dir = self.samples_dir.canonicalize().map_err(io_status)?;
        let file = dir.join(path).canonicalize().map_err(io_status)?;
        if !file.starts_with(&dir) || !file.is_file() {
            return Err(StatusCode::NOT_FOUND);
        }
        fs::remove_file(&file).map_err(io_status)?;
        let mut choices = current.choices.clone();
        choices.forget(path);
        choices.save(&self.settings_path).map_err(io_status)?;
        current.choices = choices;
        current.files = Files::read(&self.prompt_path, &self.samples_dir).map_err(io_status)?;
        let selection = self.select(current.clone());
        drop(current);
        Ok(self.settings_view(selection))
    }

    pub(crate) fn rescan(&self) -> Result<settings::View, StatusCode> {
        let mut current = self.current.lock().unwrap();
        current.files = Files::read(&self.prompt_path, &self.samples_dir).map_err(io_status)?;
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
}

/// The selected model's own context length, from its config.json.
pub(crate) fn context_window(path: Option<&str>) -> Option<usize> {
    let bytes = fs::read(Path::new(path?).join("config.json")).ok()?;
    let config: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    [&config, &config["text_config"]]
        .into_iter()
        .find_map(|c| c["max_position_embeddings"].as_u64())
        .and_then(|n| usize::try_from(n).ok())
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
