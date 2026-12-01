//! Word policy for the native GGUF lane.

use std::{
    collections::HashSet,
    env, io,
    path::{Path, PathBuf},
    sync::{Arc, LazyLock, atomic::AtomicBool},
    time::{Duration, Instant},
};

use crate::{
    inference::words::{POOL, Words, WordsLane},
    registry,
};
use axum::{
    Json,
    extract::State,
    response::{IntoResponse, Response},
};
use regex::Regex;
use serde::{Deserialize, Serialize};
use tokio::sync::{OwnedRwLockReadGuard, Semaphore};

const HEAD_EN: &str = include_str!("words/en.txt");
const HEAD_DE: &str = include_str!("words/de.txt");
const DE_HINT: &str = "der die das und ist nicht ich ein eine sie es mit auf für von zu dem den des auch wie aber noch nach wenn dass habe hat war bin sind wir uns";
const STOP: &str = "a an the of to in on at by for from with about around into onto over under and or but nor so yet as than that this these those it its he she they we you i me him her them us my his their our your is was were be been are am do did does has had have not no der die das den dem des ein eine einen einem einer und oder aber im in an auf aus bei mit nach von vor zu zum zur für über unter um ist war sind hat habe ich du er sie es wir ihr nicht auch so als wie";
const WINDOW: usize = 6000;
const STARTUP: Duration = Duration::from_secs(30);
const INFERENCE: Duration = Duration::from_secs(12);
static WORD: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"[\p{L}\p{N}&&[^\p{Nd}]](?:[\p{L}\p{N}_'’-]*[\p{L}\p{N}_])?").unwrap()
});
static TERM: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\p{L}\p{N}_]+").unwrap());

pub struct WordsConfig {
    model: String,
}

impl WordsConfig {
    pub(crate) fn from_env() -> Option<Self> {
        let model = env::var("TOT_WORDS_MODEL").unwrap_or_else(|_| registry::WORDS.into());
        (!model.is_empty()).then_some(Self { model })
    }
}

pub(crate) struct WordsWorker {
    config: WordsConfig,
    native: WordsLane,
    admission: Arc<Semaphore>,
}

impl WordsWorker {
    pub(crate) fn new(config: WordsConfig) -> Self {
        Self {
            config,
            native: WordsLane::default(),
            admission: Arc::new(Semaphore::new(1)),
        }
    }

    pub(crate) async fn unload(&self, checkpoint: &Path) -> io::Result<()> {
        self.native.unload(Some(checkpoint)).await
    }

    async fn run<T: Send + 'static>(
        &self,
        path: PathBuf,
        models: OwnedRwLockReadGuard<()>,
        native: impl FnOnce(&mut Words, &AtomicBool) -> Result<T, String> + Send + 'static,
    ) -> Option<T> {
        let admission = self.admission.clone().try_acquire_owned().ok()?;
        let deadline = if self.native.ready() {
            INFERENCE
        } else {
            STARTUP + INFERENCE
        };
        self.native
            .run(path, admission, models, deadline, native)
            .await
    }

    pub(crate) async fn shutdown(&self) {
        let _ = self.native.unload(None).await;
    }
}

#[derive(Deserialize)]
pub(crate) struct Selection {
    #[serde(default)]
    pub(crate) before: String,
    pub(crate) word: String,
    #[serde(default)]
    pub(crate) model: Option<String>,
    // `after` is intentionally ignored: this is a word thesaurus, not a rewrite.
}

#[derive(Deserialize)]
struct Candidates {
    candidates: Vec<(String, f64)>,
}

#[derive(Serialize)]
struct Alternative {
    word: String,
    p: f64,
}

#[derive(Serialize)]
pub(crate) struct Alternatives {
    alternatives: Vec<Alternative>,
    p_original: i32,
    model: String,
    ms: u128,
}

pub(crate) async fn alternatives(
    State(state): State<crate::State>,
    Json(selection): Json<Selection>,
) -> Response {
    let registry = state.0.models.registry();
    let workers = registry.workers.clone().read_owned().await;
    let start = Instant::now();
    let reply = if let Some(worker) = &state.0.words
        && selection.word.chars().count() <= 128
        && is_word(&selection.word)
    {
        let model = selection.model.as_deref().unwrap_or(&worker.config.model);
        let prefix = language_head(&selection.before, &selection.word);
        let suffix = format!("{}:", selection.word);
        let rows = async {
            #[cfg(feature = "proof-fixtures")]
            if let Some(reply) = fixture(
                "alternatives",
                serde_json::json!({"prefix":prefix,"suffix":suffix,"pool":POOL}),
            )
            .await
            {
                return Ok(Some(reply));
            }
            let path = registry.words(model).ok_or_else(|| {
                registry::missing_model(registry, model, axum::http::StatusCode::CONFLICT)
                    .into_response()
            })?;
            Ok(worker
                .run(path, workers, move |words, cancel| {
                    words
                        .candidates(prefix, &suffix, prefix == HEAD_DE, cancel)
                        .map(|candidates| Candidates { candidates })
                })
                .await)
        }
        .await;
        let rows = match rows {
            Ok(rows) => rows,
            Err(response) => return response,
        };
        rows.map(|rows| {
            (
                rank(&selection.word, rows.candidates),
                model,
                start.elapsed().as_millis(),
            )
        })
    } else {
        None
    };
    let (alternatives, model, ms) = reply.unwrap_or_default();
    Json(Alternatives {
        alternatives,
        p_original: -1,
        model: model.into(),
        ms,
    })
    .into_response()
}

#[cfg(feature = "proof-fixtures")]
async fn fixture<T: serde::de::DeserializeOwned>(
    route: &str,
    input: serde_json::Value,
) -> Option<T> {
    let endpoint = std::env::var("TOT_WORDS_FIXTURE").ok()?;
    let url = crate::config::loopback_url(&format!("{endpoint}/v1/completions")).ok()?;
    let url = url.join(&format!("/{route}")).ok()?;
    reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(1))
        .build()
        .ok()?
        .post(url)
        .json(&input)
        .send()
        .await
        .ok()?
        .error_for_status()
        .ok()?
        .json()
        .await
        .ok()
}

fn tail_offset(text: &str, max_chars: usize) -> usize {
    text.char_indices()
        .rev()
        .nth(max_chars - 1)
        .map_or(0, |(i, _)| i)
}

fn language_head(before: &str, word: &str) -> &'static str {
    if word.contains(['ä', 'ö', 'ü', 'ß', 'Ä', 'Ö', 'Ü', 'ẞ']) {
        return HEAD_DE;
    }
    let before = before[tail_offset(before, 400)..].to_lowercase();
    let (mut de, mut en) = (0, 0);
    for term in TERM.find_iter(&before).map(|m| m.as_str()) {
        if DE_HINT.split_whitespace().any(|hint| hint == term) {
            de += 1;
        } else if STOP.split_whitespace().any(|hint| hint == term) {
            en += 1;
        }
    }
    if de > en { HEAD_DE } else { HEAD_EN }
}

fn is_word(text: &str) -> bool {
    WORD.find(text).is_some_and(|m| m.len() == text.len())
}

fn rank(original: &str, candidates: Vec<(String, f64)>) -> Vec<Alternative> {
    let lower = original.to_lowercase();
    let stem: String = lower
        .chars()
        .take(original.chars().count().saturating_sub(3).max(4))
        .collect();
    let uppercase = original.starts_with(char::is_uppercase);
    let mut seen = HashSet::from([lower]);
    // Preserve the model pool's first spelling for duplicate forms, as in Python.
    let mut rows: Vec<_> = candidates
        .iter()
        .take(POOL)
        .filter_map(|(word, lp)| {
            let word = word.trim();
            let key = word.to_lowercase();
            (lp.is_finite() && is_word(word) && !key.starts_with(&stem) && seen.insert(key))
                .then_some((word, lp))
        })
        .collect();
    rows.sort_by(|(_, a), (_, b)| b.total_cmp(a));
    rows.truncate(8);
    let Some((_, max)) = rows.first().copied() else {
        return Vec::new();
    };
    let z: f64 = rows.iter().map(|(_, lp)| (*lp - max).exp()).sum();
    rows.into_iter()
        .map(|(word, lp)| {
            let word = if uppercase && !word.starts_with(char::is_uppercase) {
                let head = word.chars().next().unwrap();
                head.to_uppercase()
                    .chain(word[head.len_utf8()..].chars())
                    .collect()
            } else {
                word.to_owned()
            };
            Alternative {
                word,
                p: rounded((*lp - max).exp() / z, 10_000.),
            }
        })
        .collect()
}

fn rounded(p: f64, scale: f64) -> f64 {
    (p * scale).round_ties_even() / scale
}

#[derive(Deserialize)]
struct Tokens {
    tokens: Vec<(usize, usize, f64)>,
}

#[derive(Serialize)]
struct ScoredWord {
    start: usize,
    end: usize,
    p: f64,
}

#[derive(Serialize)]
pub(crate) struct Surprise {
    words: Vec<ScoredWord>,
    model: String,
    ms: u128,
}

pub(crate) async fn surprise(
    State(state): State<crate::State>,
    Json(doc): Json<Document>,
) -> Response {
    let registry = state.0.models.registry();
    let workers = registry.workers.clone().read_owned().await;
    let start = Instant::now();
    let text = &doc.text;
    let offset = tail_offset(text, WINDOW);
    let reply = if let Some(worker) = &state.0.words
        && !text.trim().is_empty()
    {
        let model = doc.model.as_deref().unwrap_or(&worker.config.model);
        let part = text[offset..].to_owned();
        let tokens = async {
            #[cfg(feature = "proof-fixtures")]
            if let Some(reply) = fixture("surprise", serde_json::json!({"text":part})).await {
                return Ok(Some(reply));
            }
            let path = registry.words(model).ok_or_else(|| {
                registry::missing_model(registry, model, axum::http::StatusCode::CONFLICT)
                    .into_response()
            })?;
            Ok(worker
                .run(path, workers, move |words, cancel| {
                    words.score(&part, cancel).map(|tokens| Tokens { tokens })
                })
                .await)
        }
        .await;
        let tokens = match tokens {
            Ok(tokens) => tokens,
            Err(response) => return response,
        };
        tokens.map(|tokens| {
            (
                group(text, offset, tokens.tokens),
                model,
                start.elapsed().as_millis(),
            )
        })
    } else {
        None
    };
    let (words, model, ms) = reply.unwrap_or_default();
    Json(Surprise {
        words,
        model: model.into(),
        ms,
    })
    .into_response()
}

#[derive(Deserialize)]
pub(crate) struct Document {
    pub(crate) text: String,
    #[serde(default)]
    pub(crate) model: Option<String>,
}

fn group(text: &str, offset: usize, mut tokens: Vec<(usize, usize, f64)>) -> Vec<ScoredWord> {
    let part = &text[offset..];
    tokens.retain(|&(s, e, lp)| {
        s < e && part.is_char_boundary(s) && part.is_char_boundary(e) && lp.is_finite() && lp <= 0.
    });
    tokens.sort_by_key(|&(s, _, _)| s);
    let first = WORD.find(text).map(|m| m.start());
    // Start scanning at the preceding separator so a clipped word is never
    // mistaken for a new word, including a window cut on an apostrophe/hyphen.
    let from = text[..offset]
        .rfind(|c: char| {
            !TERM.is_match(c.encode_utf8(&mut [0; 4])) && !matches!(c, '\'' | '’' | '-')
        })
        .map_or(0, |i| i + text[i..].chars().next().unwrap().len_utf8());
    let mut out = Vec::new();
    let mut ti = 0;
    for word in WORD.find_iter(&text[from..]) {
        let start = from + word.start();
        let end = from + word.end();
        if start < offset || Some(start) == first {
            continue;
        }
        let (s, e) = (start - offset, end - offset);
        while ti < tokens.len() && tokens[ti].1 <= s {
            ti += 1;
        }
        let mut total = None;
        for &(_, te, lp) in tokens[ti..].iter().take_while(|&&(ts, _, _)| ts < e) {
            if te > s {
                total = Some(total.unwrap_or(0.) + lp);
            }
        }
        if let Some(lp) = total {
            out.push(ScoredWord {
                start,
                end,
                p: rounded(lp.exp(), 100_000.),
            });
        }
    }
    out
}

#[cfg(test)]
mod tests;
