use crate::{
    State,
    prompt::{doc_tail, is_space, shape},
};
use axum::{Json, extract::State as ExtractState};
use regex::Regex;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    io,
    path::Path,
    process::Stdio,
    sync::{Arc, LazyLock},
    time::{Duration, Instant},
};

#[cfg(test)]
#[path = "inkling_tests.rs"]
mod tests;
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::{Child, ChildStdin, ChildStdout, Command},
    sync::Mutex,
    time::timeout,
};

pub(crate) const MODEL_ID: &str = "inkling-2-mini-4bit";
const SYSTEM: &str = "You are a ghost-writer inside a text editor. Continue the writer's text exactly \
where it stops, in the same voice, language and style. Write only the next words.";
const METAPHOR_SYSTEM: &str = "You help a writer find fresh figurative language. \
Answer with exactly three alternatives for the bracketed word or phrase: short metaphors or vivid images \
that fit the sentence grammatically and keep the writer's tone. One per line, no numbering, \
no quotes, no explanation, each at most four words.";
const END: &str = "<|end_message|>";
const MAX_REQUEST: usize = 1024 * 1024;
const MAX_REPLY: usize = 256 * 1024;

fn open_turn(system: &str, user: &str, model_prefix: &str) -> String {
    format!(
        "<|message_system|><|content_text|>{system}{END}\
        <|message_system|><|content_text|>Thinking effort level: 0{END}\
        <|message_user|><|content_text|>{user}{END}\
        <|message_model|><|content_text|>{model_prefix}"
    )
}

fn continuation_prompt(samples: &str, text: &str) -> String {
    let user = if samples.is_empty() {
        "Continue my text.".into()
    } else {
        format!("Here are examples of how I write:\n\n{samples}\n\nContinue my text in this voice.")
    };
    open_turn(SYSTEM, &user, doc_tail(text))
}

fn metaphor_prompt(before: &str, word: &str, after: &str) -> String {
    let start = before
        .rfind(". ")
        .into_iter()
        .chain(before.rfind('\n'))
        .max()
        .map_or(0, |i| i + 1);
    let end = after
        .find(['.', '!', '?', '\n'])
        .map(|i| i + 1)
        .or_else(|| after.char_indices().nth(200).map(|(i, _)| i))
        .unwrap_or(after.len());
    let sentence = format!("{}[{word}]{}", &before[start..], &after[..end]);
    open_turn(METAPHOR_SYSTEM, sentence.trim_matches(is_space), "")
}

fn before_end(raw: &str) -> &str {
    raw.split_once(END).map_or(raw, |(text, _)| text)
}

fn clean_metaphors(raw: &str) -> Vec<String> {
    static BULLET: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(?:\d+[.)]|[-•*])").unwrap());
    before_end(raw)
        // Python splitlines' full set of boundaries; splitting CRLF twice only adds an empty line.
        .split([
            '\n', '\r', '\x0b', '\x0c', '\x1c', '\x1d', '\x1e', '\u{85}', '\u{2028}', '\u{2029}',
        ])
        .map(|line| {
            let prefix = line.trim_start_matches(is_space);
            let phrase = BULLET
                .find(prefix)
                .map_or(line, |m| prefix[m.end()..].trim_start_matches(is_space));
            phrase
                .trim_matches([' ', '"', '\'', '“', '”', ',', ';', '.'])
                .trim_matches(is_space)
        })
        .filter(|s| {
            !s.is_empty()
                && s.split(is_space)
                    .filter(|word| !word.is_empty())
                    .take(7)
                    .count()
                    <= 6
        })
        .take(3)
        .map(str::to_owned)
        .collect()
}

#[derive(Serialize)]
struct Generate {
    op: &'static str,
    prompt: String,
    max_tokens: u32,
    temperature: f32,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Reply {
    Generated {
        text: String,
        generation_tokens: u32,
    },
    Error {
        #[serde(rename = "error")]
        _error: String,
    },
}

#[derive(Deserialize)]
struct Ready {
    ready: bool,
}

struct Session {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
}

impl Session {
    fn spawn(command: &mut Command) -> io::Result<Self> {
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .kill_on_drop(true)
            .spawn()?;
        let input = child.stdin.take().expect("piped stdin");
        let output = BufReader::new(child.stdout.take().expect("piped stdout"));
        Ok(Self {
            child,
            input,
            output,
        })
    }

    async fn read<T: DeserializeOwned>(&mut self) -> io::Result<T> {
        let mut line = Vec::new();
        (&mut self.output)
            .take(MAX_REPLY as u64 + 1)
            .read_until(b'\n', &mut line)
            .await?;
        if line.len() > MAX_REPLY || line.last() != Some(&b'\n') {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "missing or oversized Inkling frame",
            ));
        }
        Ok(serde_json::from_slice(&line)?)
    }

    async fn exchange(&mut self, frame: &[u8]) -> io::Result<Reply> {
        self.input.write_all(frame).await?;
        self.read().await
    }

    async fn stop(mut self) {
        // kill() waits to reap. Closing stdin separately isn't enough during native inference.
        let _ = self.child.kill().await;
    }
}

pub(crate) struct Inkling {
    command: Arc<Launch>,
    session: Arc<Mutex<Option<Session>>>,
}

struct Launch {
    python: std::path::PathBuf,
    script: std::path::PathBuf,
    model: std::path::PathBuf,
    startup_timeout: Duration,
    generation_timeout: Duration,
}

impl Inkling {
    pub(crate) fn new(python: &Path, model: &Path) -> Self {
        Self {
            command: Arc::new(Launch {
                python: python.into(),
                script: Path::new(env!("CARGO_MANIFEST_DIR")).join("../engine/inkling_worker.py"),
                model: model.into(),
                startup_timeout: Duration::from_secs(120),
                generation_timeout: Duration::from_secs(60),
            }),
            session: Arc::default(),
        }
    }

    async fn generate(
        &self,
        prompt: String,
        max_tokens: u32,
        temperature: f32,
    ) -> Option<(String, u32)> {
        // No unbounded queue in front of a model. Slow suggestions and metaphors share this lane.
        let mut slot = self.session.clone().try_lock_owned().ok()?;
        let mut frame = serde_json::to_vec(&Generate {
            op: "generate",
            prompt,
            max_tokens,
            temperature,
        })
        .ok()?;
        if frame.len() >= MAX_REQUEST {
            return None;
        }
        frame.push(b'\n');
        let launch = self.command.clone();
        // Once admitted, keep ownership until the reply is read or the child is reaped,
        // even if the HTTP caller goes away. Never leave a stale reply for the next call.
        tokio::spawn(async move {
            if slot.is_none() {
                let Ok(mut child) = Session::spawn(
                    Command::new(&launch.python)
                        .arg(&launch.script)
                        .arg(&launch.model),
                ) else {
                    eprintln!("could not start Inkling worker");
                    return None;
                };
                if !matches!(
                    timeout(launch.startup_timeout, child.read::<Ready>()).await,
                    Ok(Ok(Ready { ready: true }))
                ) {
                    eprintln!("Inkling worker did not become ready");
                    child.stop().await;
                    return None;
                }
                *slot = Some(child);
            }
            let child = slot.as_mut().expect("ready Inkling child");
            match timeout(launch.generation_timeout, child.exchange(&frame)).await {
                Ok(Ok(Reply::Generated {
                    text,
                    generation_tokens,
                })) => Some((text, generation_tokens)),
                Ok(Ok(Reply::Error { .. })) => {
                    eprintln!("Inkling worker reported a generation error");
                    None
                }
                _ => {
                    eprintln!("Inkling worker retired: timeout or invalid exchange");
                    slot.take().expect("failed Inkling child").stop().await;
                    None
                }
            }
        })
        .await
        .ok()?
    }

    pub(crate) async fn suggest(&self, samples: &str, text: &str, slow: bool) -> Option<String> {
        let (max_tokens, sentences) = if slow { (48, 2) } else { (12, 1) };
        let (raw, tokens) = self
            .generate(continuation_prompt(samples, text), max_tokens, 0.0)
            .await?;
        Some(shape(
            before_end(&raw),
            text,
            sentences,
            tokens >= max_tokens,
        ))
    }

    pub(crate) async fn shutdown(&self) {
        if let Some(child) = self.session.lock().await.take() {
            child.stop().await;
        }
    }
}

#[derive(Deserialize)]
pub(crate) struct MetaphorRequest {
    #[serde(default)]
    before: String,
    #[serde(default)]
    word: String,
    #[serde(default)]
    after: String,
}

#[derive(Default, Serialize)]
pub(crate) struct MetaphorResponse {
    metaphors: Vec<String>,
    model: &'static str,
    ms: u64,
}

pub(crate) async fn metaphors(
    ExtractState(state): ExtractState<State>,
    Json(body): Json<MetaphorRequest>,
) -> Json<MetaphorResponse> {
    let start = Instant::now();
    let Some(worker) = &state.0.inkling else {
        return Json(MetaphorResponse::default());
    };
    let prompt = metaphor_prompt(&body.before, &body.word, &body.after);
    let Some((raw, _)) = worker.generate(prompt, 40, 0.7).await else {
        return Json(MetaphorResponse::default());
    };
    Json(MetaphorResponse {
        metaphors: clean_metaphors(&raw),
        model: MODEL_ID,
        ms: (start.elapsed().as_secs_f64() * 1000.0).round() as u64,
    })
}
