//! Text diffusion: the /diffuse route and its lazy inference backends.
//!
//! The worker holds Dream 7B (about 5 GB). It starts on the first request, never
//! at engine start, and is reaped after an idle period. One request uses it at a
//! time. A client that disconnects sends the worker a cancel line between steps,
//! so the next selection does not wait for a finished-but-unwanted run.

use std::{
    convert::Infallible,
    env, io,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use axum::{
    Json,
    body::Body,
    extract::State,
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::{Child, ChildStdin, ChildStdout, Command},
    sync::{Mutex, OwnedMutexGuard, mpsc},
    time::timeout,
};

use crate::{
    inference::rewrite::RewriteModel,
    registry::{DREAM, Registry},
};
const BEFORE_CHARS: usize = 3000;
const AFTER_CHARS: usize = 1500;
const MAX_SPAN_CHARS: usize = 300;
const MAX_FRAME: usize = 256 * 1024;
const STARTUP: Duration = Duration::from_secs(90);
const FRAME: Duration = Duration::from_secs(30);
const QUEUE: Duration = Duration::from_secs(5);

pub struct DiffuseConfig {
    backend: Backend,
    idle: Duration,
}

enum Backend {
    Mlx {
        python: PathBuf,
        script: PathBuf,
        model_dir: Option<PathBuf>,
    },
    Native,
}

impl DiffuseConfig {
    /// A worker launched as `python script model_dir`, reaped after `idle`.
    pub fn new(python: PathBuf, script: PathBuf, model_dir: PathBuf, idle: Duration) -> Self {
        Self {
            backend: Backend::Mlx {
                python,
                script,
                model_dir: Some(model_dir),
            },
            idle,
        }
    }

    /// Resolve the default checkpoint per request, so installation takes effect immediately.
    pub(crate) fn from_env() -> Option<Self> {
        let idle = env::var("TOT_DIFFUSE_IDLE_SECS")
            .ok()
            .and_then(|s| s.parse().ok())
            .map_or(Duration::from_secs(300), Duration::from_secs);
        let python = env::var_os("TOT_DIFFUSE_PYTHON");
        if python.as_ref().is_some_and(|p| p.is_empty()) {
            return None;
        }
        if python.is_none() {
            return Some(Self {
                backend: Backend::Native,
                idle,
            });
        }
        let python = python?;
        let script = env::var_os("TOT_DIFFUSE_SCRIPT").map_or_else(
            || crate::config::worker_script("diffuse_worker.py"),
            PathBuf::from,
        );
        let model_dir = env::var_os("TOT_DIFFUSE_MODEL_DIR")
            .map(PathBuf::from)
            .and_then(|p| p.canonicalize().ok());
        let Ok(script) = script.canonicalize() else {
            eprintln!("diffusion off: no worker script at {}", script.display());
            return None;
        };
        Some(Self {
            backend: Backend::Mlx {
                python: python.into(),
                script,
                model_dir,
            },
            idle,
        })
    }
}

pub(crate) struct DiffuseWorker {
    config: Arc<DiffuseConfig>,
    child: Arc<Mutex<Option<Connection>>>,
    native: Arc<Mutex<Option<(PathBuf, RewriteModel)>>>,
    uses: Arc<AtomicU64>,
}

impl DiffuseWorker {
    pub(crate) fn new(config: DiffuseConfig) -> Self {
        Self {
            config: Arc::new(config),
            child: Arc::default(),
            native: Arc::default(),
            uses: Arc::default(),
        }
    }

    pub(crate) async fn shutdown(&self) {
        if let Some(mut conn) = self.child.lock().await.take() {
            let _ = conn.child.kill().await;
        }
        {
            let mut slot = self.native.clone().lock_owned().await;
            let _ = tokio::task::spawn_blocking(move || {
                *slot = None;
            })
            .await;
        }
    }

    pub(crate) fn path(&self, registry: &Registry) -> Option<PathBuf> {
        self.native_path(registry)
            .and_then(|p| p.parent().map(Path::to_owned))
            .or_else(|| self.mlx_path(registry))
    }

    fn native_path(&self, registry: &Registry) -> Option<PathBuf> {
        if matches!(
            self.config.backend,
            Backend::Mlx {
                model_dir: Some(_),
                ..
            }
        ) {
            return None;
        }
        RewriteModel::installed(registry)
    }

    fn mlx_path(&self, registry: &Registry) -> Option<PathBuf> {
        match &self.config.backend {
            Backend::Mlx { model_dir, .. } => model_dir.clone().or_else(|| registry.dream()),
            Backend::Native => None,
        }
    }

    /// Starts the worker on first use and writes the request. Errors become the
    /// stream's last frame: the response headers have already gone out.
    async fn send(
        slot: &mut OwnedMutexGuard<Option<Connection>>,
        config: &DiffuseConfig,
        model_dir: &Path,
        request: &[u8],
    ) -> bool {
        if slot.is_none() {
            match timeout(STARTUP, Connection::start(config, model_dir)).await {
                Ok(Ok(conn)) => **slot = Some(conn),
                Ok(Err(err)) => {
                    eprintln!("diffusion worker startup failed: {err}");
                    return false;
                }
                Err(_) => {
                    eprintln!("diffusion worker startup timed out");
                    return false;
                }
            }
        }
        let conn = slot.as_mut().unwrap();
        if conn.stdin.write_all(request).await.is_ok() {
            return true;
        }
        eprintln!("diffusion worker retired: broken pipe");
        if let Some(mut conn) = slot.take() {
            let _ = conn.child.kill().await;
        }
        false
    }

    /// Forwards frames until the worker's done frame. A closed client turns into a
    /// cancel line; the run is still drained so the worker stays in step.
    async fn relay(
        mut slot: OwnedMutexGuard<Option<Connection>>,
        config: Arc<DiffuseConfig>,
        model: (PathBuf, tokio::sync::OwnedRwLockReadGuard<()>),
        request: Vec<u8>,
        out: mpsc::Sender<Vec<u8>>,
        uses: Arc<AtomicU64>,
    ) {
        let (model_dir, _lease) = model;
        if !Self::send(&mut slot, &config, &model_dir, &request).await {
            let _ = out.send(error_line()).await;
            return;
        }
        let idle = config.idle;
        let mut cancelled = false;
        let finished = loop {
            let conn = slot.as_mut().unwrap();
            let frame = tokio::select! {
                read = timeout(FRAME, conn.read()) => read,
                () = out.closed(), if !cancelled => {
                    cancelled = true;
                    if conn.stdin.write_all(b"{\"op\":\"cancel\"}\n").await.is_err() {
                        break false;
                    }
                    continue;
                }
            };
            let frame = match frame {
                Ok(Ok(frame)) => frame,
                failed => {
                    // Do not log a malformed worker frame (it may include text).
                    let reason = if failed.is_err() {
                        "timeout"
                    } else {
                        "broken pipe or invalid frame"
                    };
                    eprintln!("diffusion worker retired: {reason}");
                    break false;
                }
            };
            let done = frame.get("done").is_some_and(|d| d == &Value::Bool(true));
            let mut line = serde_json::to_vec(&frame).unwrap_or_default();
            line.push(b'\n');
            if !cancelled && out.send(line).await.is_err() {
                cancelled = true;
                if conn
                    .stdin
                    .write_all(b"{\"op\":\"cancel\"}\n")
                    .await
                    .is_err()
                {
                    break false;
                }
            }
            if done {
                break true;
            }
        };
        if !finished {
            if let Some(mut conn) = slot.take() {
                let _ = conn.child.kill().await;
            }
            let _ = out.send(error_line()).await;
            return;
        }
        let ticket = uses.fetch_add(1, Ordering::SeqCst) + 1;
        let child = OwnedMutexGuard::mutex(&slot).clone();
        drop(slot);
        tokio::spawn(async move {
            tokio::time::sleep(idle).await;
            if uses.load(Ordering::SeqCst) == ticket
                && let Ok(mut slot) = child.try_lock()
                && let Some(mut conn) = slot.take()
            {
                eprintln!("diffusion worker reaped after idle");
                let _ = conn.child.kill().await;
            }
        });
    }
}

fn error_line() -> Vec<u8> {
    b"{\"done\":true,\"error\":\"diffusion failed\"}\n".to_vec()
}

struct Connection {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    // A partial frame survives a read future dropped by select!.
    partial: Vec<u8>,
}

impl Connection {
    async fn start(config: &DiffuseConfig, model_dir: &Path) -> io::Result<Self> {
        let Backend::Mlx { python, script, .. } = &config.backend else {
            return Err(io::Error::other("MLX diffusion is not configured"));
        };
        let mut command = Command::new(python);
        command
            .arg(script)
            .arg(model_dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .kill_on_drop(true);
        #[cfg(unix)]
        command.process_group(0);
        let mut child = command.spawn()?;
        let mut conn = Self {
            stdin: child.stdin.take().unwrap(),
            stdout: BufReader::new(child.stdout.take().unwrap()),
            partial: Vec::new(),
            child,
        };
        if conn.read().await?.get("ready") == Some(&Value::Bool(true)) {
            Ok(conn)
        } else {
            Err(io::Error::other("diffusion child did not become ready"))
        }
    }

    async fn read(&mut self) -> io::Result<Value> {
        loop {
            let bytes = self.stdout.fill_buf().await?;
            let end = bytes.iter().position(|&b| b == b'\n');
            let n = end.map_or(bytes.len(), |i| i + 1);
            if n == 0 || self.partial.len() + n > MAX_FRAME {
                return Err(io::Error::other("missing or oversized diffusion frame"));
            }
            self.partial.extend_from_slice(&bytes[..n]);
            self.stdout.consume(n);
            if end.is_some() {
                let frame = std::mem::take(&mut self.partial);
                let value: Value = serde_json::from_slice(&frame).map_err(io::Error::other)?;
                return if value.is_object() {
                    Ok(value)
                } else {
                    Err(io::Error::other("diffusion frame is not an object"))
                };
            }
        }
    }
}

#[derive(Deserialize)]
pub(crate) struct Selection {
    #[serde(default)]
    before: String,
    span: String,
    #[serde(default)]
    after: String,
}

fn unavailable(status: StatusCode, error: &str) -> Response {
    (status, Json(json!({"available": false, "error": error}))).into_response()
}

fn tail(text: &str, max_chars: usize) -> &str {
    let start = text
        .char_indices()
        .rev()
        .nth(max_chars.saturating_sub(1))
        .map_or(0, |(i, _)| i);
    &text[start..]
}

fn head(text: &str, max_chars: usize) -> &str {
    let end = text
        .char_indices()
        .nth(max_chars)
        .map_or(text.len(), |(i, _)| i);
    &text[..end]
}

pub(crate) async fn diffuse(
    State(state): State<crate::State>,
    Json(selection): Json<Selection>,
) -> Response {
    let Some(worker) = &state.0.diffuse else {
        return unavailable(StatusCode::SERVICE_UNAVAILABLE, "diffusion not available");
    };
    let chars = selection.span.chars().count();
    if selection.span.trim().is_empty() || chars > MAX_SPAN_CHARS {
        return unavailable(
            StatusCode::BAD_REQUEST,
            "span must hold 1 to 600 characters",
        );
    }
    // Both backends keep a smaller token window; this bounds tokenizer inputs.
    let selection = Selection {
        before: tail(&selection.before, BEFORE_CHARS).to_owned(),
        span: selection.span,
        after: head(&selection.after, AFTER_CHARS).to_owned(),
    };
    let registry = state.0.models.registry();
    let lease = registry.workers.clone().read_owned().await;
    let Ok(mut slot) = timeout(QUEUE, Arc::clone(&worker.child).lock_owned()).await else {
        return unavailable(StatusCode::SERVICE_UNAVAILABLE, "busy");
    };
    if let Some(path) = worker.native_path(registry) {
        if let Some(mut child) = slot.take() {
            let _ = child.child.kill().await;
        }
        return native(worker, path, selection, (slot, lease)).await;
    }
    let line = encode(json!({
        "op": "rewrite",
        "before": selection.before,
        "span": selection.span,
        "after": selection.after,
    }));
    let Some(model_dir) = worker.mlx_path(registry) else {
        return unavailable(
            StatusCode::SERVICE_UNAVAILABLE,
            &format!("{DREAM} not installed"),
        );
    };
    let (tx, rx) = mpsc::channel(64);
    tokio::spawn(DiffuseWorker::relay(
        slot,
        Arc::clone(&worker.config),
        (model_dir, lease),
        line,
        tx,
        Arc::clone(&worker.uses),
    ));
    response(rx)
}

async fn native(
    worker: &DiffuseWorker,
    path: PathBuf,
    selection: Selection,
    guards: (
        OwnedMutexGuard<Option<Connection>>,
        tokio::sync::OwnedRwLockReadGuard<()>,
    ),
) -> Response {
    let mut slot = worker.native.clone().lock_owned().await;
    let idle = worker.config.idle;
    let clock = worker.uses.clone();
    let cache = OwnedMutexGuard::mutex(&slot).clone();
    let ticket = clock.fetch_add(1, Ordering::SeqCst) + 1;
    let (tx, rx) = mpsc::channel(64);
    tokio::spawn(async move {
        let frames = tx.clone();
        let job = tokio::task::spawn_blocking(move || {
            let _guards = guards;
            if frames.is_closed() {
                return Some(());
            }
            if slot.as_ref().is_none_or(|(current, _)| *current != path) {
                *slot = None;
                let model = RewriteModel::load(&path)?;
                *slot = Some((path, model));
            }
            let (_, dream) = slot.as_mut()?;
            dream.rewrite(
                &selection.before,
                &selection.span,
                &selection.after,
                3,
                |frame| frames.blocking_send(encode(frame)).is_ok(),
                || frames.is_closed(),
            )
        });
        if !matches!(job.await, Ok(Some(()))) {
            let _ = tx.send(error_line()).await;
        }
        drop(tx);
        tokio::time::sleep(idle).await;
        if let Ok(mut slot) = cache.try_lock_owned()
            && clock.load(Ordering::SeqCst) == ticket
        {
            let _ = tokio::task::spawn_blocking(move || {
                *slot = None;
            })
            .await;
        }
    });
    response(rx)
}

fn encode(frame: Value) -> Vec<u8> {
    let mut bytes = serde_json::to_vec(&frame).unwrap_or_default();
    bytes.push(b'\n');
    bytes
}

fn response(rx: mpsc::Receiver<Vec<u8>>) -> Response {
    let stream = futures_util::stream::unfold(rx, |mut rx| async move {
        rx.recv().await.map(|line| (Ok::<_, Infallible>(line), rx))
    });
    (
        [(header::CONTENT_TYPE, "application/x-ndjson")],
        Body::from_stream(stream),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cuts_on_char_boundaries() {
        assert_eq!(tail("abcdé", 2), "dé");
        assert_eq!(tail("ab", 5), "ab");
        assert_eq!(head("éabc", 2), "éa");
        assert_eq!(head("ab", 5), "ab");
    }
}
