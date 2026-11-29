use super::{Format, Model, Registry};
use crate::State;
use axum::{
    Json,
    body::Body,
    extract::State as ExtractState,
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use reqwest::{Client, Url};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    convert::Infallible,
    env, io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    fs,
    io::{AsyncReadExt, AsyncWriteExt},
    process::Command,
    sync::mpsc,
};

pub(super) struct Transfers {
    client: Client,
    // Serialize downloads (and preparation, which can use significant memory).
    active: Arc<Mutex<Option<(String, u64)>>>,
    hub: Url,
}

impl Transfers {
    pub(super) fn new() -> io::Result<Self> {
        Ok(Self {
            client: Client::builder()
                .no_proxy()
                .redirect(reqwest::redirect::Policy::limited(5))
                .connect_timeout(Duration::from_secs(20))
                .read_timeout(Duration::from_secs(45))
                .build()
                .map_err(io::Error::other)?,
            active: Arc::default(),
            hub: Url::parse("https://huggingface.co/").unwrap(),
        })
    }

    pub(super) fn progress(&self, id: &str) -> Option<u64> {
        self.active
            .lock()
            .unwrap()
            .as_ref()
            .filter(|(key, _)| key == id)
            .map(|(_, bytes)| *bytes)
    }

    fn reserve(&self, id: &str) -> Option<Job> {
        let mut active = self.active.lock().unwrap();
        if active.is_some() {
            return None;
        }
        *active = Some((id.into(), 0));
        Some(Job(self.active.clone()))
    }
}

struct Job(Arc<Mutex<Option<(String, u64)>>>);
impl Drop for Job {
    fn drop(&mut self) {
        *self.0.lock().unwrap() = None;
    }
}

struct Progress {
    job: Job,
    out: mpsc::Sender<Value>,
    total: u64,
    last: u64,
}
impl Progress {
    fn report(&mut self, bytes: u64) {
        self.job.0.lock().unwrap().as_mut().unwrap().1 = bytes;
        // At most ~200 progress frames per transfer, regardless of chunk size.
        if bytes.saturating_sub(self.last) >= self.total.div_ceil(200) {
            self.last = bytes;
            let _ = self.out.try_send(json!({"bytes":bytes,"total":self.total}));
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Id {
    id: String,
}

type Failure = (StatusCode, Json<Value>);
fn failure(status: StatusCode, error: impl Into<String>) -> Failure {
    (status, Json(json!({"error":error.into()})))
}
pub(crate) fn not_installed(id: &str) -> Failure {
    failure(StatusCode::CONFLICT, format!("{id} not installed"))
}

pub(crate) async fn list(ExtractState(state): ExtractState<State>) -> Response {
    Json(state.0.models.registry().entries()).into_response()
}

pub(crate) async fn download(
    ExtractState(state): ExtractState<State>,
    Json(Id { id }): Json<Id>,
) -> Result<Response, Failure> {
    let model = state
        .0
        .models
        .registry()
        .model(&id)
        .ok_or_else(|| failure(StatusCode::NOT_FOUND, "unknown model"))?;
    start(state, model)
}

fn start(state: State, model: &'static Model) -> Result<Response, Failure> {
    let job = state
        .0
        .models
        .registry()
        .transfers
        .reserve(&model.id)
        .ok_or_else(|| failure(StatusCode::CONFLICT, "a model transfer is already running"))?;
    let (out, rx) = mpsc::channel(16);
    tokio::spawn(async move {
        let registry = state.0.models.registry();
        let mut progress = Progress {
            job,
            total: model.size,
            last: 0,
            out: out.clone(),
        };
        let _ = out.send(json!({"bytes":0,"total":model.size})).await;
        let mut stopping = registry.stopping.subscribe();
        let result = tokio::select! {
            biased;
            _ = stopping.wait_for(|stopped| *stopped) => return,
            () = out.closed() => return,
            result = install(registry, model, &mut progress) => result,
        };
        drop(progress);
        let frame = match result {
            Ok(()) => json!({"done":true,"bytes":model.size,"total":model.size}),
            Err(error) => {
                eprintln!("model transfer {}: {error}", model.id);
                json!({"done":true,"error":error.to_string()})
            }
        };
        let _ = out.send(frame).await;
    });
    let stream = futures_util::stream::unfold(rx, |mut rx| async move {
        let value = rx.recv().await?;
        Some((Ok::<_, Infallible>(format!("{value}\n")), rx))
    });
    Ok((
        [(header::CONTENT_TYPE, "application/x-ndjson")],
        Body::from_stream(stream),
    )
        .into_response())
}

pub(crate) async fn delete(
    ExtractState(state): ExtractState<State>,
    Json(Id { id }): Json<Id>,
) -> Result<Json<Value>, Failure> {
    let registry = state.0.models.registry();
    if !registry.removable(&id) {
        return Err(failure(
            StatusCode::CONFLICT,
            "configured completion model cannot be removed",
        ));
    }
    let _job = registry
        .transfers
        .reserve(&id)
        .ok_or_else(|| failure(StatusCode::CONFLICT, "a model transfer is already running"))?;
    let _workers = registry
        .workers
        .try_write()
        .map_err(|_| failure(StatusCode::CONFLICT, "model in use; try again"))?;
    let (path, checkpoint) = if registry.is_gguf(&id) {
        let file = registry.gguf_path(&id).ok_or_else(|| not_installed(&id))?;
        (file.parent().unwrap().to_path_buf(), file)
    } else {
        let dir = registry.local(&id).ok_or_else(|| not_installed(&id))?;
        (dir.clone(), dir)
    };
    // Retire only workers that might own this checkpoint. They can restart on demand.
    state.0.fast.unload(&checkpoint).await.map_err(|err| {
        failure(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("cannot unload model: {err}"),
        )
    })?;
    if let Some(worker) = &state.0.words {
        worker.unload(registry, &checkpoint).await.map_err(|err| {
            failure(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("cannot unload words model: {err}"),
            )
        })?;
    }
    if let Some(worker) = &state.0.diffuse
        && worker.path(registry).as_ref() == Some(&path)
    {
        worker.shutdown().await;
    }
    fs::remove_dir_all(&path).await.map_err(|err| {
        failure(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("cannot remove model: {err}"),
        )
    })?;
    state.0.models.clear_tokenizer();
    Ok(Json(json!({"id":id,"installed":false})))
}

async fn install(registry: &Registry, model: &Model, progress: &mut Progress) -> io::Result<()> {
    let dest = registry.directory(&model.id).unwrap();
    let installed = match model.format {
        Format::Mlx => registry.local(&model.id).is_some(),
        Format::Gguf => registry
            .canonical_local(&dest)
            .and_then(|dir| model.gguf_checkpoint(&dir))
            .is_some(),
    };
    if installed {
        return Ok(());
    }
    if fs::symlink_metadata(&dest).await.is_ok() {
        return Err(io::Error::other(
            "model directory already exists but is incomplete; move it aside to install",
        ));
    }
    fs::create_dir_all(&registry.root).await?;
    let scratch = registry.root.join(".downloads");
    real_dir(&scratch).await?;
    let stage = scratch.join(&model.id);
    real_dir(&stage).await?;
    let mut received = 0;
    for source in &model.sources {
        for file in &source.files {
            let url = registry
                .transfers
                .hub
                .join(&format!(
                    "{}/resolve/{}/{}?download=true",
                    source.repo, source.revision, file.name
                ))
                .map_err(io::Error::other)?;
            fetch(
                &registry.transfers.client,
                url,
                &stage.join(&file.name),
                file.size,
                &file.sha256,
                |count| progress.report(received + count),
            )
            .await?;
            received += file.size;
        }
    }
    if model.format == Format::Gguf {
        if model.gguf_checkpoint(&stage).is_none() {
            return Err(io::Error::other(
                "download did not contain the pinned GGUF file",
            ));
        }
        let notice = model
            .notice
            .as_deref()
            .filter(|text| !text.is_empty())
            .ok_or_else(|| io::Error::other("GGUF catalog entry is missing its notice"))?;
        let notice_path = stage.join("ARTIFACT-NOTICE.txt");
        match fs::remove_file(&notice_path).await {
            Err(err) if err.kind() != io::ErrorKind::NotFound => return Err(err),
            _ => {}
        }
        let mut file = fs::File::create_new(notice_path).await?;
        file.write_all(notice.as_bytes()).await?;
        file.flush().await?;
        // Publish only after all weights and notices verify. Never run local conversion.
        // Keep the rename synchronous so cancellation cannot release the transfer lock midway.
        return std::fs::rename(&stage, &dest);
    }
    let prepared = if let Some(mode) = &model.prepare {
        let _ = progress
            .out
            .send(json!({"bytes":received,"total":model.size,"preparing":true}))
            .await;
        let out = scratch.join(format!("{}.prepared", model.id));
        remove_dir(&out).await?;
        let script = env::var_os("TOT_MODEL_PREPARE_SCRIPT")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                env::var_os("TOT_DIFFUSE_SCRIPT")
                    .or_else(|| env::var_os("TOT_WORDS_SCRIPT"))
                    .map(|path| PathBuf::from(path).with_file_name("prepare_model.py"))
                    .unwrap_or_else(|| crate::config::worker_script("prepare_model.py"))
            });
        let python = env::var_os("TOT_MODEL_PYTHON")
            .or_else(|| env::var_os("TOT_DIFFUSE_PYTHON").filter(|p| !p.is_empty()))
            .or_else(|| env::var_os("TOT_WORDS_PYTHON").filter(|p| !p.is_empty()))
            .unwrap_or_else(|| {
                script
                    .with_file_name(".venv")
                    .join("bin/python")
                    .into_os_string()
            });
        let status = Command::new(python)
            .arg(script)
            .arg(mode)
            .arg(&stage)
            .arg(&out)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .kill_on_drop(true)
            .status()
            .await
            .map_err(|err| {
                io::Error::other(format!("cannot start local model preparation: {err}"))
            })?;
        if !status.success() || !super::usable(&out) {
            return Err(io::Error::other("local model preparation failed"));
        }
        out
    } else {
        stage.clone()
    };
    if !super::usable(&prepared) {
        return Err(io::Error::other(
            "download did not contain an MLX checkpoint",
        ));
    }
    fs::rename(&prepared, &dest).await?;
    if prepared != stage
        && let Err(error) = remove_dir(&stage).await
    {
        eprintln!("cannot clean verified model sources: {error}");
    }
    Ok(())
}

async fn real_dir(path: &Path) -> io::Result<()> {
    match fs::create_dir(path).await {
        Ok(()) => Ok(()),
        Err(e)
            if e.kind() == io::ErrorKind::AlreadyExists
                && fs::symlink_metadata(path).await?.is_dir() =>
        {
            Ok(())
        }
        Err(e) => Err(e),
    }
}

async fn remove_dir(path: &Path) -> io::Result<()> {
    match fs::remove_dir_all(path).await {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

async fn fetch(
    client: &Client,
    url: Url,
    path: &Path,
    size: u64,
    sha: &str,
    mut progress: impl FnMut(u64),
) -> io::Result<()> {
    let mut offset = match fs::symlink_metadata(path).await {
        Ok(meta) if meta.is_file() => meta.len(),
        Ok(_) => return Err(io::Error::other("download target must be a regular file")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => 0,
        Err(e) => return Err(e),
    };
    if offset > size {
        fs::remove_file(path).await?;
        offset = 0;
    }
    if offset < size {
        let mut request = client.get(url);
        if offset > 0 {
            request = request.header(header::RANGE, format!("bytes={offset}-"));
        }
        let mut response = request.send().await.map_err(http_error)?;
        match response.status() {
            StatusCode::OK => offset = 0, // a server can ignore Range; restart rather than appending
            StatusCode::PARTIAL_CONTENT if offset > 0 => {
                let range = format!("bytes {offset}-{}/{size}", size - 1);
                if response
                    .headers()
                    .get(header::CONTENT_RANGE)
                    .and_then(|v| v.to_str().ok())
                    != Some(&range)
                {
                    return Err(io::Error::other("unexpected download range"));
                }
            }
            code => return Err(io::Error::other(format!("model host returned HTTP {code}"))),
        }
        let mut file = fs::OpenOptions::new()
            .create(true)
            .write(true)
            .append(offset > 0)
            .truncate(offset == 0)
            .open(path)
            .await?;
        progress(offset);
        while let Some(chunk) = response.chunk().await.map_err(http_error)? {
            offset += chunk.len() as u64;
            if offset > size {
                return Err(io::Error::other("model file exceeds catalog size"));
            }
            file.write_all(&chunk).await?;
            file.flush().await?;
            progress(offset);
        }
    }
    if offset != size {
        return Err(io::Error::other(
            "model download interrupted; retry to resume",
        ));
    }
    let mut file = fs::File::open(path).await?;
    let mut digest = Sha256::new();
    let mut buf = vec![0; 256 * 1024];
    loop {
        let n = file.read(&mut buf).await?;
        if n == 0 {
            break;
        }
        digest.update(&buf[..n]);
    }
    if !digest
        .finalize()
        .iter()
        .flat_map(|b| [b >> 4, b & 15])
        .map(|n| b"0123456789abcdef"[usize::from(n)])
        .eq(sha.bytes())
    {
        fs::remove_file(path).await?;
        return Err(io::Error::other(
            "model file SHA-256 mismatch; retry to download it again",
        ));
    }
    progress(size);
    Ok(())
}

fn http_error(error: reqwest::Error) -> io::Error {
    // Do not expose redirected URLs (which can carry a signed query string).
    io::Error::other(format!(
        "model transfer interrupted; retry to resume ({})",
        error.without_url()
    ))
}

#[cfg(test)]
mod tests;
