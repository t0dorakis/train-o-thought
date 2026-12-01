use crate::{State, prompt::is_space, suggest::MAX_TOKENS, voice};
use axum::{
    Json,
    extract::{State as ExtractState, rejection::JsonRejection},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Deserializer, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::Arc,
};

pub(crate) const DEFAULT_PROMPT: &str = "{{voice}}\n\n* * *\n\n{{draft}}";

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Choices {
    pub(crate) model: String,
    pub(crate) temperature: f64,
    pub(crate) tokens: u32,
    texts: BTreeMap<String, TextChoice>,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
struct TextChoice {
    on: bool,
    share: f64,
}

impl Choices {
    pub(crate) fn defaults(model: String) -> Self {
        Self {
            model,
            temperature: 0.,
            tokens: MAX_TOKENS,
            texts: BTreeMap::new(),
        }
    }

    pub(crate) fn load(path: &Path, defaults: Self) -> io::Result<Self> {
        match fs::read(path) {
            Ok(bytes) => {
                let loaded: Self = serde_json::from_slice(&bytes)?;
                loaded.validate().map_err(io::Error::other)?;
                Ok(loaded)
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(defaults),
            Err(e) => Err(e),
        }
    }

    pub(crate) fn save(&self, path: &Path) -> io::Result<()> {
        let parent = path.parent().unwrap();
        fs::create_dir_all(parent)?;
        let mut temp = tempfile::NamedTempFile::new_in(parent)?;
        serde_json::to_writer_pretty(&mut temp, self)?;
        writeln!(temp)?;
        temp.as_file().sync_all()?;
        temp.persist(path)?;
        Ok(())
    }

    fn validate(&self) -> Result<(), &'static str> {
        validate_temperature(self.temperature)?;
        if !matches!(self.tokens, 4 | 8 | 12 | 24) {
            return Err("tokens must be 4, 8, 12, or 24");
        }
        for text in self.texts.values() {
            validate_share(text.share)?;
        }
        Ok(())
    }

    pub(crate) fn apply(&mut self, update: Update, files: &Files) -> Result<(), &'static str> {
        if let Some(model) = update.model {
            self.model = model;
        }
        if let Some(temperature) = update.temperature {
            self.temperature = temperature;
        }
        if let Some(tokens) = update.tokens {
            self.tokens = tokens;
        }
        if let Some(texts) = update.texts.filter(|texts| !texts.is_empty()) {
            let mut seen = BTreeSet::new();
            for patch in &texts {
                if !files.texts.contains_key(&patch.path) {
                    return Err("unknown text path");
                }
                if !seen.insert(&patch.path) {
                    return Err("duplicate text path");
                }
            }
            for patch in texts {
                let mut text = self.text(&patch.path);
                if let Some(on) = patch.on {
                    text.on = on;
                }
                if let Some(share) = patch.share {
                    text.share = share;
                }
                self.texts.insert(patch.path, text);
            }
        }
        self.validate()
    }

    pub(crate) fn forget(&mut self, path: &str) -> bool {
        self.texts.remove(path).is_some()
    }

    pub(crate) fn save_text_edit(&mut self, edit: TextEdit<'_>, settings: &Path) -> io::Result<()> {
        let changed = match edit {
            TextEdit::Forget(path) => self.forget(path),
            TextEdit::Disable(path) => self.disable(path),
        };
        if changed {
            self.save(settings)?;
        }
        Ok(())
    }

    fn disable(&mut self, path: &str) -> bool {
        if let Some(choice) = self.texts.get_mut(path) {
            std::mem::replace(&mut choice.on, false)
        } else {
            false
        }
    }

    fn text(&self, path: &str) -> TextChoice {
        let saved = self.texts.get(path);
        let share = saved.map_or(1., |c| c.share);
        let on = saved.is_some_and(|c| c.on);
        TextChoice { on, share }
    }

    pub(crate) fn active<'a>(
        &'a self,
        files: &'a Files,
    ) -> impl Iterator<Item = (&'a str, &'a str)> {
        files.texts.iter().filter_map(|(path, body)| {
            let text = self.text(path);
            let cut = share_cut(body, text.share);
            (text.on && !cut.is_empty()).then_some((path.as_str(), cut))
        })
    }
}

#[derive(Clone, Copy)]
pub(crate) enum TextEdit<'a> {
    Disable(&'a str),
    Forget(&'a str),
}

pub(crate) fn choices_path(home: &Path) -> PathBuf {
    home.join(".train-o-thought/settings.json")
}

pub(crate) fn prompt_path(home: &Path) -> PathBuf {
    home.join("prompt.md")
}

pub(crate) fn parse_temperature(value: &str) -> Result<f64, &'static str> {
    let value = value.parse().map_err(|_| "invalid --temperature")?;
    validate_temperature(value)?;
    Ok(value)
}

pub(crate) fn parse_share(value: &str) -> Result<f64, &'static str> {
    let value = value
        .parse()
        .map_err(|_| "share must be between 0.05 and 1")?;
    validate_share(value)?;
    Ok(value)
}

fn validate_temperature(value: f64) -> Result<(), &'static str> {
    (0. ..=1.2)
        .contains(&value)
        .then_some(())
        .ok_or("temperature must be between 0 and 1.2")
}

fn validate_share(value: f64) -> Result<(), &'static str> {
    (0.05..=1.)
        .contains(&value)
        .then_some(())
        .ok_or("share must be between 0.05 and 1")
}

pub(crate) struct Files {
    pub(crate) template: String,
    pub(crate) texts: BTreeMap<String, String>,
}

impl Files {
    pub(crate) fn read(
        prompt_path: &Path,
        samples_dir: &Path,
        draft: Option<&Path>,
    ) -> io::Result<Arc<Self>> {
        let template = if draft.is_some_and(|draft| voice::same_file(draft, prompt_path)) {
            DEFAULT_PROMPT.to_owned()
        } else {
            fs::read_to_string(prompt_path)?
        };
        Ok(Arc::new(Self {
            template,
            texts: Self::samples(samples_dir, draft),
        }))
    }

    pub(crate) fn samples(samples_dir: &Path, draft: Option<&Path>) -> BTreeMap<String, String> {
        voice::files(samples_dir)
            .into_iter()
            .filter(|path| !draft.is_some_and(|draft| voice::same_file(draft, path)))
            .filter_map(|path| {
                let relative = path.strip_prefix(samples_dir).ok()?.to_str()?.to_owned();
                Some((relative, voice::body(&path).ok()?))
            })
            .collect()
    }

    pub(crate) fn contains(&self, path: &str) -> bool {
        self.texts.contains_key(path)
    }

    pub(crate) fn init(
        prompt_path: &Path,
        samples_dir: &Path,
        draft: Option<&Path>,
    ) -> io::Result<Arc<Self>> {
        let parent = prompt_path.parent().unwrap();
        fs::create_dir_all(parent)?;
        if !prompt_path.try_exists()? {
            let mut temp = tempfile::NamedTempFile::new_in(parent)?;
            temp.write_all(DEFAULT_PROMPT.as_bytes())?;
            match temp.persist_noclobber(prompt_path) {
                Ok(_) => {}
                Err(e) if e.error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e.into()),
            }
        }
        Self::read(prompt_path, samples_dir, draft)
    }

    pub(crate) fn view(
        &self,
        choices: &Choices,
        tokenizer: Option<&crate::model_tokenizer::Tokenizer>,
    ) -> Vec<Text> {
        Self::view_samples(&self.texts, choices, tokenizer)
    }

    pub(crate) fn view_samples(
        texts: &BTreeMap<String, String>,
        choices: &Choices,
        tokenizer: Option<&crate::model_tokenizer::Tokenizer>,
    ) -> Vec<Text> {
        texts
            .iter()
            .map(|(path, body)| {
                let choice = choices.text(path);
                let cut = share_cut(body, choice.share);
                Text {
                    path: path.clone(),
                    name: Path::new(path)
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or(path)
                        .to_owned(),
                    choice,
                    chars: cut.chars().count(),
                    tokens: tokenizer.and_then(|t| t.count(cut)),
                }
            })
            .collect()
    }
}

fn share_cut(text: &str, share: f64) -> &str {
    if share == 1. {
        return text;
    }
    let limit = (text.chars().count() as f64 * share) as usize;
    let Some((end, next)) = text.char_indices().nth(limit) else {
        return text;
    };
    let prefix = &text[..end];
    if is_space(next) || prefix.ends_with(is_space) {
        prefix.trim_end_matches(is_space)
    } else {
        prefix
            .rsplit_once(is_space)
            .map_or("", |(words, _)| words.trim_end_matches(is_space))
    }
}

#[derive(Serialize)]
pub(crate) struct Text {
    path: String,
    name: String,
    #[serde(flatten)]
    choice: TextChoice,
    chars: usize,
    tokens: Option<usize>,
}

#[derive(Serialize)]
pub(crate) struct Model {
    pub(crate) id: String,
    pub(crate) trial: bool,
}

#[derive(Serialize)]
pub(crate) struct View {
    pub(crate) model: String,
    pub(crate) models: Vec<Model>,
    pub(crate) temperature: f64,
    pub(crate) tokens: u32,
    pub(crate) texts: Vec<Text>,
    pub(crate) prompt_path: PathBuf,
}

// A missing patch field is fine; an explicit null is not a value of that field's type.
fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(de: D) -> Result<Option<T>, D::Error> {
    T::deserialize(de).map(Some)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Update {
    #[serde(default, deserialize_with = "present")]
    pub(crate) model: Option<String>,
    #[serde(default, deserialize_with = "present")]
    pub(crate) temperature: Option<f64>,
    #[serde(default, deserialize_with = "present")]
    pub(crate) tokens: Option<u32>,
    #[serde(default, deserialize_with = "present")]
    pub(crate) texts: Option<Vec<TextUpdate>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TextUpdate {
    pub(crate) path: String,
    #[serde(default, deserialize_with = "present")]
    pub(crate) on: Option<bool>,
    #[serde(default, deserialize_with = "present")]
    pub(crate) share: Option<f64>,
}

pub(crate) async fn get(
    ExtractState(state): ExtractState<State>,
) -> Result<Json<View>, StatusCode> {
    task(state, |models| Ok(models.settings())).await
}

pub(crate) enum Failure {
    Status(StatusCode),
    NotInstalled((StatusCode, Json<serde_json::Value>)),
}

impl From<StatusCode> for Failure {
    fn from(status: StatusCode) -> Self {
        Self::Status(status)
    }
}

impl IntoResponse for Failure {
    fn into_response(self) -> Response {
        match self {
            Self::Status(status) => status.into_response(),
            Self::NotInstalled(error) => error.into_response(),
        }
    }
}

pub(crate) async fn post(
    ExtractState(state): ExtractState<State>,
    body: Result<Json<Update>, JsonRejection>,
) -> Result<Json<View>, Failure> {
    let Json(update) = body.map_err(|_| StatusCode::BAD_REQUEST)?;
    tokio::task::spawn_blocking(move || state.0.models.update_settings(update).map(Json))
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Delete {
    path: String,
}

pub(crate) async fn delete(
    ExtractState(state): ExtractState<State>,
    body: Result<Json<Delete>, JsonRejection>,
) -> Result<Json<View>, StatusCode> {
    let Json(Delete { path }) = body.map_err(|_| StatusCode::BAD_REQUEST)?;
    task(state, move |models| models.delete_text(&path)).await
}

pub(crate) async fn rescan(
    ExtractState(state): ExtractState<State>,
) -> Result<Json<View>, StatusCode> {
    task(state, |models| models.rescan()).await
}

async fn task(
    state: State,
    f: impl FnOnce(&crate::models::Models) -> Result<View, StatusCode> + Send + 'static,
) -> Result<Json<View>, StatusCode> {
    tokio::task::spawn_blocking(move || f(&state.0.models).map(Json))
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
}
