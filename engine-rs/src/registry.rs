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

pub(crate) const WORDS: &str = "words-gemma-4-E2B-4bit";
pub(crate) const DREAM: &str = "dream-v0-base-7b-4bit";
const RETIRED: &str = "inkling-2-mini-4bit";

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
    prepare: Option<String>,
    sources: Vec<Source>,
}

#[derive(Deserialize)]
struct Source {
    repo: String,
    revision: String,
    files: Vec<File>,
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
struct Entry {
    id: String,
    kind: Kind,
    trial: bool,
    size: Option<u64>,
    license: Option<&'static str>,
    license_url: Option<&'static str>,
    redistributable: Option<bool>,
    installed: bool,
    removable: bool,
    downloading: Option<u64>,
}

impl Registry {
    pub(crate) fn new(config: &Config) -> io::Result<Self> {
        if config.fast_model == RETIRED
            || Self::model(&config.fast_model).is_some_and(|model| model.kind != Kind::Completion)
            || config
                .fast_model_dir
                .as_deref()
                .is_some_and(|path| !base(Path::new(path)))
        {
            return Err(io::Error::other(
                "the explicit completion model must be a local base model",
            ));
        }
        Ok(Self {
            root: std::path::absolute(&config.models_dir)?,
            default: config.fast_model.clone(),
            explicit: config.fast_model_dir.clone(),
            borrowed: config.managed_fast.is_none(),
            workers: Arc::default(),
            transfers: transfer::Transfers::new()?,
            stopping: tokio::sync::watch::channel(false).0,
        })
    }

    fn model(id: &str) -> Option<&'static Model> {
        CATALOG.iter().find(|m| m.id == id)
    }

    fn directory(&self, id: &str) -> Option<PathBuf> {
        if id.starts_with('.') || id.contains(['/', '\\']) || id == RETIRED || id.is_empty() {
            return None;
        }
        Some(self.root.join(id))
    }

    fn local(&self, id: &str) -> Option<PathBuf> {
        let direct = self.directory(id)?;
        let path = if usable(&direct) {
            direct
        } else if id == DREAM && usable(&self.root.join(".diffusion").join(id)) {
            self.root.join(".diffusion").join(id)
        } else {
            return None;
        };
        let root = self.root.canonicalize().ok()?;
        let resolved = path.canonicalize().ok()?;
        (resolved == root.join(path.strip_prefix(&self.root).ok()?) && base(&resolved))
            .then_some(resolved)
    }

    pub(crate) fn completion(&self, id: &str) -> Option<Completion> {
        if id == self.default && (self.borrowed || self.explicit.is_some()) {
            return Some(Completion {
                path: self.explicit.clone(),
            });
        }
        if Self::model(id).is_some_and(|m| m.kind != Kind::Completion) {
            return None;
        }
        Some(Completion {
            path: Some(self.local(id)?.into_os_string().into_string().ok()?),
        })
    }

    pub(crate) fn known_completion(&self, id: &str) -> bool {
        id == self.default
            || Self::model(id).is_some_and(|m| m.kind == Kind::Completion)
            || self.completion(id).is_some()
    }

    pub(crate) fn explicit_checkpoint(&self, id: &str) -> Option<String> {
        self.local(id)?.into_os_string().into_string().ok()
    }

    pub(crate) fn words(&self, id: &str) -> Option<PathBuf> {
        if Self::model(id).is_some_and(|m| m.kind == Kind::Diffusion) {
            return None;
        }
        self.local(id)
    }

    pub(crate) fn dream(&self) -> Option<PathBuf> {
        self.local(DREAM)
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

    fn entries(&self) -> Vec<Entry> {
        let mut entries: BTreeMap<_, _> =
            CATALOG.iter().map(|m| (m.id.as_str(), Some(m))).collect();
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
                } else {
                    self.local(id).is_some()
                };
                Entry {
                    id: id.into(),
                    kind,
                    installed,
                    removable: installed && self.removable(id) && self.local(id).is_some(),
                    trial: m.is_some_and(|m| m.trial),
                    size: m.map(|m| m.size),
                    license: m.map(|m| m.license.as_str()),
                    license_url: m.map(|m| m.license_url.as_str()),
                    redistributable: m.map(|m| m.redistributable),
                    downloading: self.transfers.progress(id),
                }
            })
            .collect();
        entries.sort_by_key(|entry| entry.kind);
        entries
    }

    fn removable(&self, id: &str) -> bool {
        !(id == self.default && (self.borrowed || self.explicit.is_some()))
    }
}

fn usable(path: &Path) -> bool {
    path.join("config.json").is_file()
        && fs::read_dir(path)
            .into_iter()
            .flatten()
            .flatten()
            .any(|entry| {
                entry.path().extension().is_some_and(|e| e == "safetensors")
                    && entry.metadata().is_ok_and(|m| m.is_file() && m.len() > 0)
            })
}

fn base(path: &Path) -> bool {
    fs::read(path.join("config.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        .is_some_and(|config| {
            !config["model_type"]
                .as_str()
                .is_some_and(|kind| kind.starts_with("inkling"))
        })
}

pub(crate) use transfer::{delete, download, list, not_installed};
