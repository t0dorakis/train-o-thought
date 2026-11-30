use super::{Model, Registry};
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
    io,
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    fs,
    io::{AsyncReadExt, AsyncWriteExt},
    sync::{Notify, watch},
};

pub(super) struct Transfers {
    client: Client,
    queue: Arc<Mutex<Vec<Arc<Transfer>>>>,
    hub: Url,
}

struct Transfer {
    id: String,
    ready: Notify,
    cancel: watch::Sender<bool>,
    frames: watch::Sender<Value>,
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
            queue: Arc::default(),
            hub: Url::parse("https://huggingface.co/").unwrap(),
        })
    }

    pub(super) fn status(&self, id: &str) -> (bool, Option<u64>) {
        let queue = self.queue.lock().unwrap();
        match queue.iter().position(|entry| entry.id == id) {
            Some(0) => (
                false,
                Some(queue[0].frames.borrow()["bytes"].as_u64().unwrap_or(0)),
            ),
            Some(_) => (true, None),
            None => (false, None),
        }
    }

    fn insert(&self, queue: &mut Vec<Arc<Transfer>>, id: &str, total: u64) -> Job {
        let first = if queue.is_empty() {
            json!({"bytes":0,"total":total})
        } else {
            json!({"queued":true,"total":total})
        };
        let entry = Arc::new(Transfer {
            id: id.into(),
            ready: Notify::new(),
            cancel: watch::channel(false).0,
            frames: watch::channel(first).0,
        });
        if queue.is_empty() {
            entry.ready.notify_one();
        }
        queue.push(entry.clone());
        Job {
            queue: self.queue.clone(),
            entry,
        }
    }

    fn reserve_delete(&self) -> Option<Job> {
        let mut queue = self.queue.lock().unwrap();
        queue.is_empty().then(|| self.insert(&mut queue, "", 0))
    }
}

struct Job {
    queue: Arc<Mutex<Vec<Arc<Transfer>>>>,
    entry: Arc<Transfer>,
}
impl Drop for Job {
    fn drop(&mut self) {
        let mut queue = self.queue.lock().unwrap();
        let head = queue
            .first()
            .is_some_and(|entry| Arc::ptr_eq(entry, &self.entry));
        queue.retain(|entry| !Arc::ptr_eq(entry, &self.entry));
        if head && let Some(next) = queue.first() {
            next.ready.notify_one();
        }
    }
}

struct Progress<'a> {
    entry: &'a Transfer,
    total: u64,
    last: u64,
}
impl Progress<'_> {
    fn report(&mut self, bytes: u64) {
        // At most ~200 progress updates per transfer, regardless of chunk size.
        if bytes.saturating_sub(self.last) >= self.total.div_ceil(200) {
            self.last = bytes;
            self.entry
                .frames
                .send_replace(json!({"bytes":bytes,"total":self.total}));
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

pub(crate) fn missing_model(registry: &Registry, id: &str, status: StatusCode) -> Failure {
    let download = registry.model(id).map(|model| {
        let model = registry.download_model(model);
        json!({"id":model.id,"size":model.size})
    });
    (
        status,
        Json(json!({"available":false,"error":format!("{id} not installed"),"download":download})),
    )
}

pub(crate) async fn list(ExtractState(state): ExtractState<State>) -> Response {
    Json(state.0.models.registry().entries()).into_response()
}

pub(crate) async fn download(
    ExtractState(state): ExtractState<State>,
    Json(Id { id }): Json<Id>,
) -> Result<Response, Failure> {
    let registry = state.0.models.registry();
    let model = registry
        .model(&id)
        .ok_or_else(|| failure(StatusCode::NOT_FOUND, "unknown model"))?;
    let model = registry.download_model(model);
    let (first, rx) = {
        let mut queue = registry.transfers.queue.lock().unwrap();
        let job = (!queue.iter().any(|entry| entry.id == model.id))
            .then(|| registry.transfers.insert(&mut queue, &model.id, model.size));
        let entry = queue.iter().find(|entry| entry.id == model.id).unwrap();
        let mut rx = entry.frames.subscribe();
        let first = rx.borrow_and_update().clone();
        if let Some(job) = job {
            tokio::spawn(run(state.clone(), model, job));
        }
        (first, rx)
    };
    let stream = futures_util::stream::unfold((Some(first), rx), |(first, mut rx)| async move {
        let value = if let Some(first) = first {
            first
        } else {
            rx.changed().await.ok()?;
            rx.borrow_and_update().clone()
        };
        Some((Ok::<_, Infallible>(format!("{value}\n")), (None, rx)))
    });
    Ok((
        [(header::CONTENT_TYPE, "application/x-ndjson")],
        Body::from_stream(stream),
    )
        .into_response())
}

async fn run(state: State, model: &'static Model, job: Job) {
    let registry = state.0.models.registry();
    let mut stopping = registry.stopping.subscribe();
    let mut cancel = job.entry.cancel.subscribe();
    let transfer = async {
        job.entry.ready.notified().await;
        job.entry
            .frames
            .send_replace(json!({"bytes":0,"total":model.size}));
        let mut progress = Progress {
            entry: &job.entry,
            total: model.size,
            last: 0,
        };
        install(registry, model, &mut progress).await
    };
    let frame = tokio::select! {
        biased;
        _ = stopping.wait_for(|stopped| *stopped) => return,
        _ = cancel.wait_for(|cancelled| *cancelled) => json!({"done":true,"cancelled":true}),
        result = transfer => match result {
            Ok(()) => json!({"done":true,"bytes":model.size,"total":model.size}),
            Err(error) => {
                eprintln!("model transfer {}: {error}", model.id);
                json!({"done":true,"error":error.to_string()})
            }
        }
    };
    // Release the queue before notifying clients so an immediate retry is a new job.
    let entry = job.entry.clone();
    drop(job);
    entry.frames.send_replace(frame);
}

pub(crate) async fn cancel(
    ExtractState(state): ExtractState<State>,
    Json(Id { id }): Json<Id>,
) -> Result<Json<Value>, Failure> {
    let registry = state.0.models.registry();
    let model = registry
        .model(&id)
        .ok_or_else(|| failure(StatusCode::NOT_FOUND, "unknown model"))?;
    let id = &registry.download_model(model).id;
    let queue = registry.transfers.queue.lock().unwrap();
    if let Some(entry) = queue.iter().find(|entry| &entry.id == id) {
        entry.cancel.send_replace(true);
    }
    Ok(Json(json!({"id":id})))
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
        .reserve_delete()
        .ok_or_else(|| failure(StatusCode::CONFLICT, "a model transfer is already running"))?;
    let _workers = registry
        .workers
        .try_write()
        .map_err(|_| failure(StatusCode::CONFLICT, "model in use; try again"))?;
    let checkpoint = registry.checkpoint(&id).ok_or_else(|| not_installed(&id))?;
    let path = checkpoint.parent().unwrap().to_path_buf();
    // Retire only workers that might own this checkpoint. They can restart on demand.
    state.0.fast.unload(&checkpoint).await.map_err(|err| {
        failure(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("cannot unload model: {err}"),
        )
    })?;
    if let Some(worker) = &state.0.words {
        worker.unload(&checkpoint).await.map_err(|err| {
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
    let installed = registry
        .model(&id)
        .is_some_and(|m| m.kind == super::Kind::Words)
        && registry.words(&id).is_some();
    Ok(Json(json!({"id":id,"installed":installed})))
}

async fn install(
    registry: &Registry,
    model: &Model,
    progress: &mut Progress<'_>,
) -> io::Result<()> {
    let dest = registry.directory(&model.id).unwrap();
    if registry.gguf_path(&model.id).is_some() {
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
            let url = match source.host {
                super::Host::Huggingface => registry.transfers.hub.join(&format!(
                    "{}/resolve/{}/{}?download=true",
                    source.repo, source.revision, file.name
                )),
                super::Host::Github => Url::parse(&format!(
                    "https://raw.githubusercontent.com/{}/{}/{}",
                    source.repo, source.revision, file.name
                )),
            }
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
    if model.gguf_checkpoint(&stage).is_none() {
        return Err(io::Error::other(
            "download did not contain the pinned GGUF file",
        ));
    }
    if model.notice.is_empty() {
        return Err(io::Error::other("GGUF catalog entry is missing its notice"));
    }
    let notice_path = stage.join("ARTIFACT-NOTICE.txt");
    match fs::remove_file(&notice_path).await {
        Err(err) if err.kind() != io::ErrorKind::NotFound => return Err(err),
        _ => {}
    }
    let mut file = fs::File::create_new(notice_path).await?;
    file.write_all(model.notice.as_bytes()).await?;
    file.flush().await?;
    // Keep the rename synchronous so cancellation cannot release the transfer lock midway.
    std::fs::rename(&stage, &dest)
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
