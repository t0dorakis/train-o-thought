use crate::{
    config::loopback_url,
    supervisor::{ManagedFast, Supervisor},
};
use reqwest::{Client, RequestBuilder, StatusCode, Url};
use serde::{Deserialize, Serialize};
use std::time::Duration;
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

/// Request-local metadata. The first entry in MLX's top-N branch is not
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
}

pub struct FastWorker {
    client: Client,
    completions: Url,
    health: Url,
    lane: Semaphore,
    managed: Option<Supervisor>,
}

impl FastWorker {
    pub fn new(completions: &Url) -> Result<Self, Box<dyn std::error::Error>> {
        Self::build(completions, None, Duration::from_secs(60))
    }

    pub(crate) fn with_management(
        completions: &Url,
        managed: Option<ManagedFast>,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        Self::build(completions, managed, Duration::from_secs(60))
    }

    fn build(
        completions: &Url,
        managed: Option<ManagedFast>,
        deadline: Duration,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let completions = loopback_url(completions.as_str())?;
        if managed
            .as_ref()
            .is_some_and(|config| config.url() != completions)
        {
            return Err(std::io::Error::other("managed fast endpoint mismatch").into());
        }
        let mut health = completions.clone();
        health.set_path("/health");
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
            completions,
            health,
            lane: Semaphore::new(1),
            managed: managed.map(Supervisor::new),
        })
    }

    #[cfg(test)]
    pub(crate) fn for_test(config: ManagedFast, startup: Duration, inference: Duration) -> Self {
        let mut worker = Self::build(&config.url(), Some(config), inference).unwrap();
        worker.managed.as_mut().unwrap().startup = startup;
        worker
    }

    pub(crate) async fn start(&self, model: Option<&str>) {
        if let Some(managed) = &self.managed
            && let Ok(_permit) = self.lane.try_acquire()
        {
            managed.ensure(self, model).await;
        }
    }

    pub(crate) async fn unload(&self, path: &std::path::Path) -> std::io::Result<()> {
        if let Some(managed) = &self.managed {
            managed.unload(path).await?;
        }
        Ok(())
    }

    pub(crate) async fn shutdown(&self) {
        if let Some(managed) = &self.managed {
            managed.shutdown().await;
        }
    }

    pub async fn healthy(&self) -> bool {
        match &self.managed {
            Some(managed) => managed.healthy(self).await,
            None => self.probe().await,
        }
    }

    pub(crate) async fn probe(&self) -> bool {
        self.client
            .get(self.health.clone())
            .timeout(Duration::from_secs(1))
            .send()
            .await
            .is_ok_and(|response| response.status().is_success())
    }

    pub async fn generate(
        &self,
        request: GenerationRequest<'_>,
    ) -> Result<GenerationResult, GenerationError> {
        let _permit = self.lane.try_acquire().map_err(|_| GenerationError::Busy)?;
        let Some(managed) = &self.managed else {
            return self.infer(request).await;
        };
        tokio::select! {
            biased;
            () = managed.stopped() => Err(GenerationError::Unavailable),
            result = self.generate_managed(managed, request) => result,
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
        let bytes = read_reply(
            self.client
                .post(self.completions.clone())
                .json(&WireRequest {
                    prompt: request.prompt,
                    model: request.model,
                    max_tokens: request.max_tokens,
                    stop: request.stop,
                    temperature: request.temperature,
                    stream: STREAM,
                    logprobs: LOGPROBS,
                    top_logprobs: TOP_LOGPROBS,
                }),
        )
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
