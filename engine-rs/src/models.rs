use crate::{
    Config,
    registry::{self, Registry},
    settings::{self, Choices, Files},
};
use axum::http::StatusCode;
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use tokenizers::Tokenizer;

pub(crate) struct Models {
    registry: Registry,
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
    revision: u64,
    choices: Choices,
    files: Arc<Files>,
}

pub(crate) struct Selection {
    pub(crate) revision: u64,
    pub(crate) choices: Choices,
    pub(crate) path: Option<String>,
    pub(crate) installed: bool,
    files: Arc<Files>,
}

impl Selection {
    pub(crate) fn render(&self, text: &str) -> crate::prompt::Rendered {
        crate::prompt::render(&self.files.template, text, self.choices.active(&self.files))
    }
}

impl Models {
    pub(crate) fn new(config: &Config) -> io::Result<Self> {
        let registry = Registry::new(config)?;
        let home = std::path::absolute(&config.home)?;
        let prompt_path = home.join("prompt.md");
        let settings_path = home.join(".train-o-thought/settings.json");
        let defaults = Choices::defaults(config.fast_model.clone());
        let mut choices = Choices::load(&settings_path, defaults)?;
        if !registry.known_completion(&choices.model) {
            choices.model.clone_from(&config.fast_model);
        }
        let files = Files::init(&prompt_path, &config.samples_dir)?;
        Ok(Self {
            registry,
            current: Mutex::new(Current {
                revision: 0,
                choices,
                files,
            }),
            tokenizer: Mutex::new(None),
            samples_dir: config.samples_dir.clone(),
            prompt_path,
            settings_path,
        })
    }

    pub(crate) fn snapshot(&self) -> Selection {
        self.select(self.current.lock().unwrap().clone())
    }

    pub(crate) fn registry(&self) -> &Registry {
        &self.registry
    }

    #[cfg(test)]
    pub(crate) fn registry_mut(&mut self) -> &mut Registry {
        &mut self.registry
    }

    pub(crate) fn clear_tokenizer(&self) {
        *self.tokenizer.lock().unwrap() = None;
    }

    fn select(
        &self,
        Current {
            revision,
            choices,
            files,
        }: Current,
    ) -> Selection {
        let model = self.registry.completion(&choices.model);
        Selection {
            revision,
            installed: model.is_some(),
            path: model.and_then(|m| m.path),
            choices,
            files,
        }
    }

    /// Compare a patch against the same saved settings, without writing it back.
    pub(crate) fn variant(&self, update: settings::Update) -> Result<Selection, &'static str> {
        let mut current = self.current.lock().unwrap().clone();
        let explicit_model = update.model.is_some();
        current.choices.apply(update, &current.files)?;
        if !self.registry.known_completion(&current.choices.model) {
            return Err("unknown model");
        }
        let mut selection = self.select(current);
        if !selection.installed {
            return Err("model not installed");
        }
        if explicit_model && selection.path.is_none() {
            selection.path = Some(
                self.registry
                    .explicit_checkpoint(&selection.choices.model)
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
    ) -> Result<settings::View, settings::Failure> {
        if let Some(id) = &update.model {
            if !self.registry.known_completion(id) {
                return Err(StatusCode::BAD_REQUEST.into());
            }
            if self.registry.completion(id).is_none() {
                return Err(settings::Failure::NotInstalled(registry::not_installed(id)));
            }
        }
        let mut current = self.current.lock().unwrap();
        let mut choices = current.choices.clone();
        choices
            .apply(update, &current.files)
            .map_err(|_| StatusCode::BAD_REQUEST)?;
        choices.save(&self.settings_path).map_err(io_status)?;
        current.choices = choices;
        current.revision += 1;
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
        current.revision += 1;
        current.files = Files::read(&self.prompt_path, &self.samples_dir).map_err(io_status)?;
        let selection = self.select(current.clone());
        drop(current);
        Ok(self.settings_view(selection))
    }

    pub(crate) fn rescan(&self) -> Result<settings::View, StatusCode> {
        let mut current = self.current.lock().unwrap();
        current.files = Files::read(&self.prompt_path, &self.samples_dir).map_err(io_status)?;
        current.revision += 1;
        let selection = self.select(current.clone());
        drop(current);
        Ok(self.settings_view(selection))
    }

    fn settings_view(&self, selection: Selection) -> settings::View {
        let tokenizer = self.tokenizer(selection.path.as_deref());
        let choices = &selection.choices;
        settings::View {
            model: choices.model.clone(),
            models: self.registry.completions(),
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
