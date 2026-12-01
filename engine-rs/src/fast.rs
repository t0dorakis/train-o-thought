use crate::{
    config::loopback_url,
    inference::NativeLane,
    supervisor::{ManagedFast, Supervisor},
};
use reqwest::{Client, RequestBuilder, StatusCode, Url};
use serde::{Deserialize, Serialize};
use std::{path::Path, sync::Arc, time::Duration};
use tokio::sync::Semaphore;

const MAX_REPLY_BYTES: usize = 256 * 1024;
pub(crate) const STREAM: bool = false;
pub(crate) const LOGPROBS: bool = true;
pub(crate) const TOP_LOGPROBS: u32 = 2;

/// Raw base-model generation. Only pass a vetted local path, or None for the worker default.
#[derive(Clone, Copy, Debug)]
pub struct GenerationRequest<'a> {
    pub prompt: &'a str,
    pub model: Option<&'a str>,
    pub max_tokens: u32,
    pub temperature: f64,
    pub stop: &'a [&'a str],
}

/// Request-local metadata. The first entry in a top-N branch is not
/// necessarily the sampled token for non-greedy generation.
#[derive(Debug, Deserialize)]
pub struct TokenLogprob {
    pub logprob: Option<f64>,
    #[serde(default)]
    pub top_logprobs: Vec<TopLogprob>,
}

#[derive(Debug, Deserialize)]
pub struct TopLogprob {
    pub logprob: f64,
}

#[derive(Debug)]
pub struct GenerationResult {
    pub text: String,
    pub finish_reason: String,
    pub completion_tokens: u32,
    pub logprobs: Option<Vec<TokenLogprob>>,
}

#[derive(Debug)]
pub enum GenerationError {
    Busy,
    Transport(reqwest::Error),
    Status(StatusCode),
    ReplyTooLarge,
    Malformed,
    Unavailable,
    Native(String),
}

pub struct FastWorker {
    client: Client,
    endpoint: Option<(Url, Url)>,
    lane: Arc<Semaphore>,
    managed: Option<Supervisor>,
    native: NativeLane,
}

impl FastWorker {
    pub fn new(completions: &Url) -> Result<Self, Box<dyn std::error::Error>> {
        Self::build(Some(completions), None, Duration::from_secs(60))
    }

    pub(crate) fn with_management(
        completions: Option<&Url>,
        managed: Option<ManagedFast>,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        Self::build(completions, managed, Duration::from_secs(60))
    }

    fn build(
        completions: Option<&Url>,
        managed: Option<ManagedFast>,
        deadline: Duration,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let endpoint = completions
            .map(|url| {
                let completions = loopback_url(url.as_str())?;
                let mut health = completions.clone();
                health.set_path("/health");
                Ok::<_, std::io::Error>((completions, health))
            })
            .transpose()?;
        if managed
            .as_ref()
            .is_some_and(|config| endpoint.as_ref().map(|(url, _)| url) != Some(&config.url()))
        {
            return Err(std::io::Error::other("managed fast endpoint mismatch").into());
        }
        let client = Client::builder()
            .http1_only()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .connect_timeout(Duration::from_secs(1))
            .timeout(deadline)
            .build()?;
        Ok(Self {
            client,
            endpoint,
            lane: Arc::new(Semaphore::new(1)),
            managed: managed.map(Supervisor::new),
            native: NativeLane::default(),
        })
    }

    #[cfg(test)]
    pub(crate) fn for_test(config: ManagedFast, startup: Duration, inference: Duration) -> Self {
        let mut worker = Self::build(Some(&config.url()), Some(config), inference).unwrap();
        worker.managed.as_mut().unwrap().startup = startup;
        worker
    }

    pub(crate) async fn start(&self, model: Option<&str>) {
        if native_path(model).is_some() {
            if let Err(err) = self
                .generate_for_selection(
                    GenerationRequest {
                        prompt: "Hello",
                        model,
                        max_tokens: 1,
                        temperature: 0.,
                        stop: &[],
                    },
                    0,
                )
                .await
            {
                eprintln!("native completion startup failed: {err:?}");
            }
        } else if let (Some(managed), Ok(_permit)) =
            (&self.managed, self.lane.clone().try_acquire_owned())
        {
            managed.ensure(self, model).await;
        }
    }

    pub(crate) async fn unload(&self, path: &Path) -> std::io::Result<()> {
        if native_path(path.to_str()).is_some() {
            // A disconnected request may still own the mapping on a blocking
            // thread, even after dropping the HTTP workers read lock.
            let permit = self
                .lane
                .clone()
                .try_acquire_owned()
                .map_err(std::io::Error::other)?;
            let _permit = self.native.unload_with(Some(path), permit).await?;
            return Ok(());
        }
        if let Some(managed) = &self.managed {
            managed.unload(path).await?;
        }
        Ok(())
    }

    pub(crate) async fn shutdown(&self) {
        self.lane.close();
        if let Some(managed) = &self.managed {
            managed.shutdown().await;
        }
        if let Err(err) = self.native.unload(None).await {
            eprintln!("native completion shutdown failed: {err}");
        }
    }

    pub async fn healthy(&self) -> bool {
        match &self.managed {
            Some(_) if self.native.ready() && !self.lane.is_closed() => true,
            Some(managed) => managed.healthy(self).await,
            None if self.endpoint.is_none() => self.native.ready() && !self.lane.is_closed(),
            None => self.probe().await,
        }
    }

    pub(crate) async fn probe(&self) -> bool {
        let Some((_, health)) = &self.endpoint else {
            return false;
        };
        self.client
            .get(health.clone())
            .timeout(Duration::from_secs(1))
            .send()
            .await
            .is_ok_and(|response| response.status().is_success())
    }

    pub async fn generate(
        &self,
        request: GenerationRequest<'_>,
    ) -> Result<GenerationResult, GenerationError> {
        self.generate_for_selection(request, 0).await
    }

    pub(crate) async fn generate_for_selection(
        &self,
        request: GenerationRequest<'_>,
        revision: u64,
    ) -> Result<GenerationResult, GenerationError> {
        let permit = self
            .lane
            .clone()
            .try_acquire_owned()
            .map_err(|_| GenerationError::Busy)?;
        let Some(managed) = &self.managed else {
            return if self.endpoint.is_some() {
                self.infer(request).await
            } else {
                let path = native_path(request.model).ok_or(GenerationError::Unavailable)?;
                self.native
                    .generate(permit, path, revision, request, self.native_deadline())
                    .await
            };
        };
        self.generate_owned(managed, permit, request, revision)
            .await
    }

    pub(crate) async fn score(
        &self,
        model: Option<&str>,
        prompt: String,
        target: String,
    ) -> Result<f64, GenerationError> {
        if self.endpoint.is_some() {
            return Err(GenerationError::Unavailable);
        }
        let path = native_path(model).ok_or(GenerationError::Unavailable)?;
        let permit = self
            .lane
            .clone()
            .try_acquire_owned()
            .map_err(|_| GenerationError::Busy)?;
        self.native
            .score(permit, path, prompt, target, self.native_deadline())
            .await
    }

    pub(crate) fn supports_scoring(&self) -> bool {
        self.endpoint.is_none()
    }

    async fn generate_owned(
        &self,
        managed: &Supervisor,
        permit: tokio::sync::OwnedSemaphorePermit,
        request: GenerationRequest<'_>,
        revision: u64,
    ) -> Result<GenerationResult, GenerationError> {
        let generate = async {
            if let Some(path) = native_path(request.model) {
                // Keep only one completion model resident when switching formats.
                managed
                    .retire()
                    .await
                    .map_err(|err| GenerationError::Native(err.to_string()))?;
                self.native
                    .generate(permit, path, revision, request, self.native_deadline())
                    .await
            } else {
                let _permit = self
                    .native
                    .release_for_external(permit)
                    .await
                    .map_err(|err| GenerationError::Native(err.to_string()))?;
                self.generate_managed(managed, request).await
            }
        };
        tokio::select! {
            biased;
            () = managed.stopped() => Err(GenerationError::Unavailable),
            result = generate => result,
        }
    }

    fn native_deadline(&self) -> Duration {
        if self.native.ready() {
            Duration::from_secs(60)
        } else {
            Duration::from_secs(120)
        }
    }

    async fn generate_managed(
        &self,
        managed: &Supervisor,
        request: GenerationRequest<'_>,
    ) -> Result<GenerationResult, GenerationError> {
        if !managed.ensure(self, request.model).await {
            return Err(GenerationError::Unavailable);
        }
        // The owned worker was launched with this model; avoid in-process
        // switches that could keep old weights or cache entries alive.
        let request = GenerationRequest {
            model: None,
            ..request
        };
        match self.infer(request).await {
            Err(error) if managed.recover(self, &error, true).await => {
                let retry = self.infer(request).await;
                if let Err(error) = &retry {
                    managed.recover(self, error, false).await;
                }
                retry
            }
            result => result,
        }
    }

    pub(crate) async fn infer(
        &self,
        request: GenerationRequest<'_>,
    ) -> Result<GenerationResult, GenerationError> {
        let (completions, _) = self.endpoint.as_ref().ok_or(GenerationError::Unavailable)?;
        let bytes = read_reply(self.client.post(completions.clone()).json(&WireRequest {
            prompt: request.prompt,
            model: request.model,
            max_tokens: request.max_tokens,
            stop: request.stop,
            temperature: request.temperature,
            stream: STREAM,
            logprobs: LOGPROBS,
            top_logprobs: TOP_LOGPROBS,
        }))
        .await?;
        let wire: WireReply =
            serde_json::from_slice(&bytes).map_err(|_| GenerationError::Malformed)?;
        let first = wire
            .choices
            .into_iter()
            .next()
            .ok_or(GenerationError::Malformed)?;
        Ok(GenerationResult {
            text: first.text,
            finish_reason: first.finish_reason,
            completion_tokens: wire.usage.completion_tokens,
            logprobs: first.logprobs.and_then(|logprobs| logprobs.content),
        })
    }
}

fn native_path(model: Option<&str>) -> Option<&Path> {
    let path = Path::new(model?);
    (path.is_absolute() && path.extension().is_some_and(|ext| ext == "gguf")).then_some(path)
}

async fn read_reply(request: RequestBuilder) -> Result<Vec<u8>, GenerationError> {
    let mut reply = request.send().await.map_err(GenerationError::Transport)?;
    if !reply.status().is_success() {
        return Err(GenerationError::Status(reply.status()));
    }
    let mut body = Vec::new();
    while let Some(chunk) = reply.chunk().await.map_err(GenerationError::Transport)? {
        if chunk.len() > MAX_REPLY_BYTES - body.len() {
            return Err(GenerationError::ReplyTooLarge);
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

#[derive(Serialize)]
struct WireRequest<'a> {
    prompt: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    model: Option<&'a str>,
    max_tokens: u32,
    temperature: f64,
    stop: &'a [&'a str],
    stream: bool,
    logprobs: bool,
    top_logprobs: u32,
}

#[derive(Deserialize)]
struct WireReply {
    choices: Vec<Choice>,
    usage: Usage,
}

#[derive(Deserialize)]
struct Choice {
    text: String,
    finish_reason: String,
    logprobs: Option<Logprobs>,
}

#[derive(Deserialize)]
struct Logprobs {
    content: Option<Vec<TokenLogprob>>,
}

#[derive(Deserialize)]
struct Usage {
    completion_tokens: u32,
}
