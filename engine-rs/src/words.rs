//! Word policy shared by the native GGUF and legacy MLX lanes.

use std::{
    collections::HashSet,
    env, io,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{Arc, LazyLock, atomic::AtomicBool},
    time::{Duration, Instant},
};

use crate::{
    inference::words::{POOL, Words, WordsLane},
    registry::{self, Registry},
};
use axum::{
    Json,
    extract::State,
    response::{IntoResponse, Response},
};
use regex::Regex;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::{Child, ChildStdin, ChildStdout, Command},
    sync::{Mutex, OwnedRwLockReadGuard, Semaphore},
    time::timeout,
};

const HEAD_EN: &str = include_str!("words/en.txt");
const HEAD_DE: &str = include_str!("words/de.txt");
const DE_HINT: &str = "der die das und ist nicht ich ein eine sie es mit auf für von zu dem den des auch wie aber noch nach wenn dass habe hat war bin sind wir uns";
const STOP: &str = "a an the of to in on at by for from with about around into onto over under and or but nor so yet as than that this these those it its he she they we you i me him her them us my his their our your is was were be been are am do did does has had have not no der die das den dem des ein eine einen einem einer und oder aber im in an auf aus bei mit nach von vor zu zum zur für über unter um ist war sind hat habe ich du er sie es wir ihr nicht auch so als wie";
const WINDOW: usize = 6000;
const NATIVE: &str = "words-gemma-4-E2B-Q4_K_M";
const MAX_FRAME: usize = 512 * 1024;
const STARTUP: Duration = Duration::from_secs(30);
const INFERENCE: Duration = Duration::from_secs(12);
static WORD: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"[\p{L}\p{N}&&[^\p{Nd}]](?:[\p{L}\p{N}_'’-]*[\p{L}\p{N}_])?").unwrap()
});
static TERM: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\p{L}\p{N}_]+").unwrap());

pub struct WordsConfig {
    mlx: Option<(PathBuf, PathBuf)>,
    model: Option<String>,
}

impl WordsConfig {
    pub(crate) fn from_env() -> Result<Option<Self>, Box<dyn std::error::Error>> {
        let model = env::var("TOT_WORDS_MODEL").ok();
        let python = env::var_os("TOT_WORDS_PYTHON");
        // Preserve the existing explicit off switch, unless native is requested.
        if python.as_ref().is_some_and(|s| s.is_empty()) && model.as_deref() != Some(NATIVE) {
            return Ok(None);
        }
        let mlx = if model.as_deref() == Some(NATIVE) {
            None
        } else {
            python.map(|python| {
                let script = env::var_os("TOT_WORDS_SCRIPT")
                    .map(PathBuf::from)
                    .unwrap_or_else(|| crate::config::worker_script("words_worker.py"));
                (PathBuf::from(python), script)
            })
        };
        Ok(Some(Self { mlx, model }))
    }
}

pub(crate) struct WordsWorker {
    config: WordsConfig,
    child: Mutex<Option<Connection>>,
    native: WordsLane,
    admission: Arc<Semaphore>,
}

impl WordsWorker {
    pub(crate) fn new(config: WordsConfig) -> Self {
        Self {
            config,
            child: Mutex::new(None),
            native: WordsLane::default(),
            admission: Arc::new(Semaphore::new(1)),
        }
    }

    fn model(&self, registry: &Registry) -> Option<&str> {
        self.config.model.as_deref().or_else(|| {
            if registry.gguf_path(NATIVE).is_some() {
                Some(NATIVE)
            } else {
                self.config.mlx.as_ref().map(|_| registry::WORDS)
            }
        })
    }

    fn path(registry: &Registry, model: &str) -> Option<PathBuf> {
        if model == NATIVE {
            registry.gguf_path(model)
        } else {
            registry.words(model)
        }
    }

    pub(crate) async fn unload(&self, registry: &Registry, checkpoint: &Path) -> io::Result<()> {
        self.native.unload(Some(checkpoint)).await?;
        let mlx = self.config.model.as_deref().unwrap_or(registry::WORDS);
        if registry.words(mlx).as_deref() == Some(checkpoint) {
            self.stop_child().await;
        }
        Ok(())
    }

    async fn run<T: DeserializeOwned + Send + 'static>(
        &self,
        path: PathBuf,
        model: &str,
        request: Request<'_>,
        models: OwnedRwLockReadGuard<()>,
        native: impl FnOnce(&mut Words, &AtomicBool) -> Result<T, String> + Send + 'static,
    ) -> Option<T> {
        // One independent words lane, no unbounded queue and no Tab admission.
        let admission = self.admission.clone().try_acquire_owned().ok()?;
        if model != NATIVE {
            return self.request(&path, request).await;
        }
        self.stop_child().await;
        let ready = self.native.ready();
        let deadline = if ready {
            INFERENCE
        } else {
            STARTUP + INFERENCE
        };
        self.native
            .run(path, admission, models, deadline, native)
            .await
    }

    async fn request<T: DeserializeOwned>(&self, path: &Path, request: Request<'_>) -> Option<T> {
        // No unbounded queue. Take the child out while working: cancellation kills
        // it rather than leaving an unread reply for the next request.
        let (python, script) = self.config.mlx.as_ref()?;
        let mut slot = self.child.try_lock().ok()?;
        let mut conn = match slot.take() {
            Some(conn) => conn,
            None => match timeout(STARTUP, Connection::start(python, script, path)).await {
                Ok(Ok(conn)) => conn,
                Ok(Err(err)) => {
                    eprintln!("words worker startup failed: {err}");
                    return None;
                }
                Err(_) => {
                    eprintln!("words worker startup timed out");
                    return None;
                }
            },
        };
        let mut message = serde_json::to_vec(&request).ok()?;
        message.push(b'\n');
        let result = timeout(INFERENCE, async {
            conn.stdin.write_all(&message).await?;
            conn.read::<Reply<T>>().await
        })
        .await;
        match result {
            Ok(Ok(Reply::Value(value))) => {
                *slot = Some(conn);
                Some(value)
            }
            Ok(Ok(Reply::Error { error: _error })) => {
                *slot = Some(conn);
                None
            }
            failed => {
                // Do not log a malformed worker frame (it may include text).
                let reason = if failed.is_err() {
                    "timeout"
                } else {
                    "broken pipe or invalid frame"
                };
                eprintln!("words worker retired: {reason}");
                let _ = conn.child.kill().await;
                None
            }
        }
    }

    pub(crate) async fn shutdown(&self) {
        let _ = self.native.unload(None).await;
        self.stop_child().await;
    }

    async fn stop_child(&self) {
        if let Some(mut conn) = self.child.lock().await.take() {
            let _ = conn.child.kill().await;
        }
    }
}

struct Connection {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

impl Connection {
    async fn start(python: &Path, script: &Path, path: &Path) -> io::Result<Self> {
        let mut child = Command::new(python)
            .arg(script)
            .arg(path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .kill_on_drop(true)
            .spawn()?;
        let mut conn = Self {
            stdin: child.stdin.take().unwrap(),
            stdout: BufReader::new(child.stdout.take().unwrap()),
            child,
        };
        #[derive(Deserialize)]
        struct Ready {
            ready: bool,
        }
        if conn.read::<Ready>().await?.ready {
            Ok(conn)
        } else {
            Err(io::Error::other("words child did not become ready"))
        }
    }

    async fn read<T: DeserializeOwned>(&mut self) -> io::Result<T> {
        let mut frame = Vec::new();
        loop {
            let bytes = self.stdout.fill_buf().await?;
            let end = bytes.iter().position(|&b| b == b'\n');
            let n = end.map_or(bytes.len(), |i| i + 1);
            if n == 0 || frame.len() + n > MAX_FRAME {
                return Err(io::Error::other("missing or oversized words frame"));
            }
            frame.extend_from_slice(&bytes[..n]);
            self.stdout.consume(n);
            if end.is_some() {
                return serde_json::from_slice(&frame).map_err(io::Error::other);
            }
        }
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Reply<T> {
    Value(T),
    Error { error: String },
}

#[derive(Serialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum Request<'a> {
    Candidates {
        prefix: &'a str,
        suffix: &'a str,
        pool: usize,
    },
    Score {
        text: &'a str,
    },
}

#[derive(Deserialize)]
pub(crate) struct Selection {
    #[serde(default)]
    before: String,
    word: String,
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
        && let Some(model) = worker.model(registry)
        && selection.word.chars().count() <= 128
        && is_word(&selection.word)
    {
        let Some(path) = WordsWorker::path(registry, model) else {
            return registry::not_installed(model).into_response();
        };
        let prefix = language_head(&selection.before, &selection.word);
        let suffix = format!("{}:", selection.word);
        let native_suffix = suffix.clone();
        worker
            .run(
                path,
                model,
                Request::Candidates {
                    prefix,
                    suffix: &suffix,
                    pool: POOL,
                },
                workers,
                move |words, cancel| {
                    words
                        .candidates(prefix, &native_suffix, prefix == HEAD_DE, cancel)
                        .map(|candidates| Candidates { candidates })
                },
            )
            .await
            .map(|rows| {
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
        && let Some(model) = worker.model(registry)
        && !text.trim().is_empty()
    {
        let Some(path) = WordsWorker::path(registry, model) else {
            return registry::not_installed(model).into_response();
        };
        let part = &text[offset..];
        let native_text = part.to_owned();
        worker
            .run(
                path,
                model,
                Request::Score { text: part },
                workers,
                move |words, cancel| {
                    words
                        .score(&native_text, cancel)
                        .map(|tokens| Tokens { tokens })
                },
            )
            .await
            .map(|tokens| {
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
    text: String,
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
