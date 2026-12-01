//! Command vocabulary shared by the Rust CLI and the authenticated app RPC.
mod client;
mod files;
mod server;

pub use client::cli;
pub(crate) use files::Files;
pub(crate) use server::rpc;

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Request {
    agent: String,
    command: Command,
}

fn agent_name(name: &str) -> Result<()> {
    if name.trim().is_empty() || name.len() > 128 || name.chars().any(char::is_control) {
        return Err("agent name must be 1–128 bytes without control characters".into());
    }
    Ok(())
}

pub(crate) type Result<T> = std::result::Result<T, Error>;

#[derive(Debug)]
pub(crate) struct Error(pub(crate) String);

impl From<std::io::Error> for Error {
    fn from(error: std::io::Error) -> Self {
        Self(error.to_string())
    }
}

impl From<&str> for Error {
    fn from(message: &str) -> Self {
        Self(message.into())
    }
}

#[derive(Serialize, Deserialize)]
#[serde(
    tag = "tool",
    content = "arguments",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub(crate) enum Command {
    Status,
    PromptRead,
    PromptReplace {
        source: Source,
        confirm: bool,
    },
    TextsList,
    TextsRead {
        path: String,
    },
    TextsAdd {
        path: String,
        source: Source,
    },
    TextsUpdate {
        path: String,
        source: Source,
        confirm: bool,
    },
    TextsSwitch {
        path: String,
        on: bool,
    },
    TextsShare {
        path: String,
        share: f64,
    },
    TextsDelete {
        path: String,
        confirm: bool,
    },
    SettingsGet,
    SettingsUpdate(Generation),
    Suggest(Completion),
    Context(Completion),
    WordsAlternatives {
        source: Source,
        word: String,
        model: Option<String>,
    },
    WordsSurprise {
        source: Source,
        model: Option<String>,
    },
    Diffuse(Diffusion),
    Evaluate(crate::evaluate::Input),
    Draft,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Source {
    Text(String),
    File(PathBuf),
}

#[derive(clap::Args, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Generation {
    /// Choose a model for this call.
    #[arg(long, value_name = "ID", allow_hyphen_values = true)]
    model: Option<String>,
    /// Sampling temperature (0–1.2).
    #[arg(long, allow_negative_numbers = true, value_parser = crate::settings::parse_temperature)]
    temperature: Option<f64>,
    /// Completion budget (4, 8, 12, or 24).
    #[arg(long)]
    tokens: Option<u32>,
}

impl From<Generation> for crate::settings::Update {
    fn from(value: Generation) -> Self {
        Self {
            model: value.model,
            temperature: value.temperature,
            tokens: value.tokens,
            texts: None,
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Completion {
    source: Source,
    generation: Generation,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Diffusion {
    source: Source,
    start: usize,
    end: usize,
    model: Option<String>,
    states: bool,
    apply: Option<usize>,
    confirm: bool,
}

fn confirmed(confirm: bool) -> Result<()> {
    if confirm {
        Ok(())
    } else {
        Err("confirmation required: use --yes".into())
    }
}

impl Command {
    fn text_edit(&self) -> Option<crate::settings::TextEdit<'_>> {
        use crate::settings::TextEdit;
        match self {
            Self::TextsAdd { path, .. } | Self::TextsUpdate { path, .. } => {
                Some(TextEdit::Disable(path))
            }
            Self::TextsDelete { path, .. } => Some(TextEdit::Forget(path)),
            _ => None,
        }
    }
}
