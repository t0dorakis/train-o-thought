//! The catalog and the only mapping from model ids to local checkpoints.
mod transfer;

use crate::Config;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
    sync::{Arc, LazyLock},
};
use tokio::sync::RwLock;

pub(crate) const WORDS: &str = "words-gemma-4-E2B-Q4_K_M";
pub(crate) const DREAM: &str = "dream-v0-base-7b-Q4_K_M";

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Kind {
    Completion,
    Words,
    Diffusion,
}

#[derive(Deserialize)]
struct Model {
    id: String,
    kind: Kind,
    size: u64,
    license: String,
    redistributable: bool,
    license_url: String,
    #[serde(default)]
    trial: bool,
    notice: String,
    sources: Vec<Source>,
}

impl Model {
    fn gguf_artifact(&self) -> Option<(Host, &str, &str, &str)> {
        let (source, file) = self.gguf_source()?;
        Some((source.host, &source.repo, &source.revision, &file.sha256))
    }

    fn gguf_source(&self) -> Option<(&Source, &File)> {
        self.sources.iter().find_map(|source| {
            let file = source.files.iter().find(|f| f.name.ends_with(".gguf"))?;
            Some((source, file))
        })
    }

    #[cfg(test)]
    fn gguf_file(&self) -> Option<&File> {
        self.gguf_source().map(|(_, file)| file)
    }

    fn gguf_checkpoint(&self, dir: &Path) -> Option<PathBuf> {
        let (_, file) = self.gguf_source()?;
        let path = dir.join(&file.name);
        let meta = fs::symlink_metadata(&path).ok()?;
        (meta.is_file() && meta.len() == file.size).then_some(path)
    }
}

#[derive(Deserialize)]
struct Source {
    repo: String,
    #[serde(default)]
    host: Host,
    revision: String,
    files: Vec<File>,
}

#[derive(Clone, Copy, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum Host {
    #[default]
    Huggingface,
    Github,
}

#[derive(Deserialize)]
struct File {
    name: String,
    size: u64,
    sha256: String,
}

static CATALOG: LazyLock<Vec<Model>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../engine/models.json")).expect("embedded model catalog")
});

pub(crate) struct Registry {
    catalog: &'static [Model],
    root: PathBuf,
    default: String,
    explicit: Option<String>,
    borrowed: bool,
    pub(crate) workers: Arc<RwLock<()>>,
    transfers: transfer::Transfers,
    pub(crate) stopping: tokio::sync::watch::Sender<bool>,
}

pub(crate) struct Completion {
    pub(crate) path: Option<String>,
}

#[derive(Serialize)]
pub(crate) struct Entry {
    id: String,
    kind: Kind,
    trial: bool,
    size: Option<u64>,
    license: Option<&'static str>,
    license_url: Option<&'static str>,
    redistributable: Option<bool>,
    pub(crate) installed: bool,
    removable: bool,
    downloading: Option<u64>,
    queued: bool,
    recommended: bool,
    download_id: String,
}

impl Registry {
    pub(crate) fn new(config: &Config) -> io::Result<Self> {
        if CATALOG
            .iter()
            .any(|m| m.id == config.fast_model && m.kind != Kind::Completion)
        {
            return Err(io::Error::other(
                "the configured completion model must be a base model",
            ));
        }
        Ok(Self {
            catalog: &CATALOG,
            root: std::path::absolute(&config.models_dir)?,
            default: config.fast_model.clone(),
            explicit: config.fast_model_dir.clone(),
            borrowed: config.fast_url.is_some() && config.managed_fast.is_none(),
            workers: Arc::default(),
            transfers: transfer::Transfers::new()?,
            stopping: tokio::sync::watch::channel(false).0,
        })
    }

    fn model(&self, id: &str) -> Option<&'static Model> {
        self.catalog.iter().find(|m| m.id == id)
    }

    fn directory(&self, id: &str) -> Option<PathBuf> {
        if id.starts_with('.') || id.contains(['/', '\\']) || id.is_empty() {
            return None;
        }
        Some(self.root.join(id))
    }

    fn canonical_local(&self, path: &Path) -> Option<PathBuf> {
        let root = self.root.canonicalize().ok()?;
        let resolved = path.canonicalize().ok()?;
        (resolved == root.join(path.strip_prefix(&self.root).ok()?)).then_some(resolved)
    }

    /// A words preset can share a completion artifact, not just a model name.
    fn download_model(&self, model: &'static Model) -> &'static Model {
        if model.kind == Kind::Words
            && let Some(artifact) = model.gguf_artifact()
        {
            return self
                .catalog
                .iter()
                .find(|m| m.kind == Kind::Completion && m.gguf_artifact() == Some(artifact))
                .unwrap_or(model);
        }
        model
    }

    /// The installed GGUF file, not its enclosing installation directory.
    pub(crate) fn gguf_path(&self, id: &str) -> Option<PathBuf> {
        let model = self.model(id)?;
        let dir = self.canonical_local(&self.directory(id)?)?;
        model.gguf_checkpoint(&dir)
    }

    pub(crate) fn completion(&self, id: &str) -> Option<Completion> {
        if id == self.default && (self.borrowed || self.explicit.is_some()) {
            return Some(Completion {
                path: self.explicit.clone(),
            });
        }
        if self.model(id).is_some_and(|m| m.kind != Kind::Completion) {
            return None;
        }
        let checkpoint = self.checkpoint(id)?;
        Some(Completion {
            path: Some(checkpoint.into_os_string().into_string().ok()?),
        })
    }

    pub(crate) fn known_completion(&self, id: &str) -> bool {
        id == self.default
            || self.model(id).is_some_and(|m| self.completion_visible(m))
            || self.completion(id).is_some()
    }

    // Custom models have a single model.gguf and optional tokenizer metadata.
    fn checkpoint(&self, id: &str) -> Option<PathBuf> {
        if self.model(id).is_some() {
            return self.gguf_path(id);
        }
        let path = self
            .canonical_local(&self.directory(id)?)?
            .join("model.gguf");
        fs::symlink_metadata(&path)
            .ok()
            .filter(|m| m.is_file() && m.len() > 0)?;
        Some(path)
    }

    pub(crate) fn explicit_checkpoint(&self, id: &str) -> Option<String> {
        self.checkpoint(id)?.into_os_string().into_string().ok()
    }

    pub(crate) fn diffusion(&self, id: &str) -> Option<PathBuf> {
        // RewriteModel currently supports the Dream architecture only. Do
        // not load arbitrary completion checkpoints into that backend.
        self.model(id)
            .filter(|model| model.kind == Kind::Diffusion)?;
        self.gguf_path(id)
    }

    pub(crate) fn words(&self, id: &str) -> Option<PathBuf> {
        if self.model(id).is_some_and(|m| m.kind == Kind::Diffusion) {
            return None;
        }
        let shared = self.model(id).map(|m| self.download_model(m));
        shared
            .and_then(|m| self.gguf_path(&m.id))
            .or_else(|| self.checkpoint(id))
    }

    pub(crate) fn completions(&self) -> Vec<crate::settings::Model> {
        self.entries()
            .into_iter()
            .filter(|e| e.installed && e.kind == Kind::Completion)
            .map(|e| crate::settings::Model {
                id: e.id,
                trial: e.trial,
            })
            .collect()
    }

    pub(crate) fn entries(&self) -> Vec<Entry> {
        let mut entries: BTreeMap<_, _> = self
            .catalog
            .iter()
            .map(|m| (m.id.as_str(), Some(m)))
            .collect();
        let ids: Vec<_> = fs::read_dir(&self.root)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| entry.file_name().into_string().ok())
            .collect();
        for id in ids.iter().chain([&self.default]) {
            if self.completion(id).is_some() {
                entries.entry(id).or_insert(None);
            }
        }
        let mut entries: Vec<_> = entries
            .into_iter()
            .map(|(id, m)| {
                let kind = m.map_or(Kind::Completion, |m| m.kind);
                let installed = if kind == Kind::Completion {
                    self.completion(id).is_some()
                } else if kind == Kind::Words {
                    self.words(id).is_some()
                } else {
                    self.gguf_path(id).is_some()
                };
                let transfer_id = m.map_or(id, |m| self.download_model(m).id.as_str());
                let (queued, downloading) = self.transfers.status(transfer_id);
                Entry {
                    id: id.into(),
                    kind,
                    installed,
                    removable: installed && self.removable(id) && self.checkpoint(id).is_some(),
                    trial: m.is_some_and(|m| m.trial),
                    size: m.map(|m| m.size),
                    license: m.map(|m| m.license.as_str()),
                    license_url: m.map(|m| m.license_url.as_str()),
                    redistributable: m.map(|m| m.redistributable),
                    downloading,
                    queued,
                    recommended: id == crate::config::DEFAULT_MODEL && m.is_some(),
                    download_id: transfer_id.into(),
                }
            })
            .collect();
        entries.sort_by_key(|entry| entry.kind);
        entries
    }

    fn completion_visible(&self, model: &Model) -> bool {
        model.kind == Kind::Completion
    }

    fn removable(&self, id: &str) -> bool {
        !(id == self.default && (self.borrowed || self.explicit.is_some()))
    }
}

pub(crate) use transfer::{cancel, delete, download, list, missing_model, not_installed};
