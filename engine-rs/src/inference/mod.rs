//! In-process inference. Each lane owns one mutable context; matching causal
//! lanes can share a read-only model.
//! No llama.cpp call (including destruction) belongs on an async executor thread.
mod completion;
mod dream;
mod logits;
pub(crate) mod rewrite;
pub(crate) use completion::CONTEXT as COMPLETION_CONTEXT;
pub(crate) mod words;

use crate::fast::{GenerationError, GenerationRequest, GenerationResult};
use completion::Completion;
use llama_cpp_2::{
    LogOptions,
    llama_backend::LlamaBackend,
    model::{LlamaModel, params::LlamaModelParams},
    send_logs_to_tracing,
};
use std::collections::HashMap;
use std::sync::Weak;
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, LazyLock, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::sync::OwnedSemaphorePermit;

// llama.cpp has one process-wide backend, shared by native lanes. Inference
// contexts themselves are exclusive and never outlive their model.
pub(crate) static BACKEND: LazyLock<Result<LlamaBackend, String>> = LazyLock::new(|| {
    // Native loader diagnostics can include model metadata. Log our
    // errors at the caller, never model-emitted text or prompt data.
    send_logs_to_tracing(LogOptions::default().with_logs_enabled(false));
    LlamaBackend::init().map_err(|e| e.to_string())
});

// Weak entries never keep a deleted or idle checkpoint resident. The lanes
// hold a registry read lease during load; deletion unloads both before unlinking.
static CAUSAL_MODELS: LazyLock<Mutex<HashMap<PathBuf, Weak<LlamaModel>>>> =
    LazyLock::new(Mutex::default);

fn causal_model(
    backend: &LlamaBackend,
    path: &Path,
    cancelled: Arc<AtomicBool>,
) -> Result<Arc<LlamaModel>, String> {
    let get =
        |models: &HashMap<PathBuf, Weak<LlamaModel>>| models.get(path).and_then(Weak::upgrade);
    if let Some(model) = get(&CAUSAL_MODELS.lock().unwrap()) {
        return Ok(model);
    }
    // Don't block a warm lookup (or an unrelated checkpoint) on a cold load.
    let loaded = Arc::new(
        LlamaModel::load_from_file(
            backend,
            path,
            &LlamaModelParams::default()
                .with_n_gpu_layers(u32::MAX)
                .with_progress_callback(move |_| !cancelled.load(Ordering::Relaxed)),
        )
        .map_err(|e| e.to_string())?,
    );
    let mut models = CAUSAL_MODELS.lock().unwrap();
    if let Some(model) = get(&models) {
        return Ok(model);
    }
    models.retain(|_, model| model.strong_count() > 0);
    models.insert(path.to_owned(), Arc::downgrade(&loaded));
    Ok(loaded)
}

#[derive(Default)]
pub(crate) struct NativeLane {
    slot: Arc<Mutex<Option<(PathBuf, Completion)>>>,
    ready: Arc<AtomicBool>,
}

/// Dropping the awaiting HTTP request signals cancellation, but not admission:
/// the closure holds the permit until the last native operation has returned.
struct CancelOnDrop(Arc<AtomicBool>);

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

impl NativeLane {
    pub(crate) fn ready(&self) -> bool {
        self.ready.load(Ordering::Acquire)
    }

    pub(crate) async fn unload(&self, path: Option<&Path>) -> std::io::Result<()> {
        self.unload_with(path, ()).await
    }

    pub(crate) async fn release_for_external(
        &self,
        permit: OwnedSemaphorePermit,
    ) -> std::io::Result<OwnedSemaphorePermit> {
        if self.ready() {
            self.unload_with(None, permit).await
        } else {
            Ok(permit)
        }
    }

    pub(super) async fn unload_with<T: Send + 'static>(
        &self,
        path: Option<&Path>,
        admission: T,
    ) -> std::io::Result<T> {
        let slot = self.slot.clone();
        let ready = self.ready.clone();
        let path = path.map(Path::to_owned);
        tokio::task::spawn_blocking(move || {
            let mut slot = slot.lock().unwrap();
            if path.is_none()
                || slot
                    .as_ref()
                    .is_some_and(|(current, _)| Some(current) == path.as_ref())
            {
                *slot = None;
                ready.store(false, Ordering::Release);
            }
            admission
        })
        .await
        .map_err(std::io::Error::other)
    }

    pub(crate) async fn generate(
        &self,
        permit: OwnedSemaphorePermit,
        path: &Path,
        revision: u64,
        request: GenerationRequest<'_>,
        deadline: Duration,
    ) -> Result<GenerationResult, GenerationError> {
        let prompt = request.prompt.to_owned();
        let stops: Vec<_> = request.stop.iter().map(|s| (*s).to_owned()).collect();
        let (limit, temperature) = (request.max_tokens, request.temperature);
        self.run(permit, path, deadline, move |model, check| {
            model.generate(revision, &prompt, limit, temperature, &stops, check)
        })
        .await
    }

    pub(crate) async fn score(
        &self,
        permit: OwnedSemaphorePermit,
        path: &Path,
        prompt: String,
        target: String,
        deadline: Duration,
    ) -> Result<f64, GenerationError> {
        self.run(permit, path, deadline, move |model, check| {
            model.score(&prompt, &target, check)
        })
        .await
    }

    async fn run<T: Send + 'static>(
        &self,
        permit: OwnedSemaphorePermit,
        path: &Path,
        deadline: Duration,
        operation: impl FnOnce(
            &mut Completion,
            &dyn Fn() -> Result<(), GenerationError>,
        ) -> Result<T, GenerationError>
        + Send
        + 'static,
    ) -> Result<T, GenerationError> {
        let slot = self.slot.clone();
        let ready = self.ready.clone();
        let cancel = CancelOnDrop(Arc::default());
        let cancelled = cancel.0.clone();
        let path = path.to_owned();
        let job = tokio::task::spawn_blocking(move || {
            let _permit = permit;
            let mut slot = slot.lock().unwrap();
            let check = || {
                if cancelled.load(Ordering::Relaxed) {
                    Err(GenerationError::Unavailable)
                } else {
                    Ok(())
                }
            };
            check()?;
            if slot.as_ref().is_none_or(|(current, _)| *current != path) {
                ready.store(false, Ordering::Release);
                *slot = None;
                let backend = BACKEND
                    .as_ref()
                    .map_err(|e| GenerationError::Native(e.clone()))?;
                let model = Completion::load(backend, &path, cancelled.clone());
                check()?;
                let model = model.map_err(GenerationError::Native)?;
                check()?;
                *slot = Some((path, model));
            }
            let (_, model) = slot.as_mut().unwrap();
            let result = operation(model, &check);
            if result.is_ok() {
                ready.store(true, Ordering::Release);
            } else if !ready.load(Ordering::Acquire) {
                // Before readiness there is no useful warmed model to retain.
                *slot = None;
            }
            result
        });
        tokio::time::timeout(deadline, job)
            .await
            .map_err(|_| GenerationError::Unavailable)?
            .map_err(|e| GenerationError::Native(e.to_string()))?
    }
}
