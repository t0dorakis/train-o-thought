use serde_json::{Value, json};
use std::{net::IpAddr, time::Duration};

#[derive(Clone)]
pub struct Engine {
    base: String,
    agent: ureq::Agent,
}
#[derive(serde::Deserialize)]
pub struct Settings {
    pub model: String,
    pub models: Vec<Model>,
    pub temperature: f32,
    pub tokens: usize,
    pub texts: Vec<Sample>,
    pub prompt_path: std::path::PathBuf,
}
#[derive(serde::Deserialize)]
pub struct Model {
    pub id: String,
    pub trial: bool,
}
#[derive(Clone, serde::Deserialize)]
pub struct Checkpoint {
    pub id: String,
    pub kind: String,
    pub size: Option<u64>,
    pub license: Option<String>,
    pub trial: bool,
    pub installed: bool,
    pub removable: bool,
    pub downloading: Option<u64>,
    #[serde(default)]
    pub queued: bool,
    #[serde(default)]
    pub recommended: bool,
    #[serde(default)]
    pub download_id: Option<String>,
}

#[derive(Clone, serde::Deserialize)]
pub struct Download {
    pub id: String,
    pub size: u64,
}

#[derive(Clone, Copy)]
pub enum Transfer {
    Starting,
    Queued,
    Running(u64),
}

#[derive(serde::Deserialize)]
pub struct Sample {
    pub path: String,
    pub name: String,
    pub on: bool,
    pub share: f32,
    #[serde(skip)]
    pub sealed: bool,
    pub tokens: Option<usize>,
}

#[derive(Debug)]
pub struct Offer {
    pub id: String,
    pub displayed: Option<(f64, std::time::Instant)>,
    pub text: String,
    pub used: usize,
    pub model: String,
}
impl Offer {
    pub fn rest(&self) -> &str {
        &self.text[self.used..]
    }
}
impl Engine {
    pub fn new() -> Option<Self> {
        let base =
            std::env::var("TOT_ENGINE_URL").unwrap_or_else(|_| "http://127.0.0.1:8765".into());
        Self::at(base, None)
    }

    pub fn sidecar(port: u16, token: &str) -> Option<Self> {
        Self::at(format!("http://127.0.0.1:{port}"), Some(token))
    }

    fn at(base: String, token: Option<&str>) -> Option<Self> {
        let uri: ureq::http::Uri = base.parse().ok()?;
        let host = uri.host()?.trim_matches(['[', ']']);
        if uri.scheme_str() != Some("http")
            || !(host == "localhost" || host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback()))
        {
            return None;
        }
        use ureq::{
            SendBody,
            http::{Request, header},
            middleware::MiddlewareNext,
        };
        let authorization = token.map(|token| {
            let mut value =
                header::HeaderValue::from_str(&format!("Bearer {token}")).expect("sidecar token");
            value.set_sensitive(true);
            value
        });
        let agent = ureq::Agent::config_builder()
            .proxy(None)
            .max_redirects(0)
            .middleware(
                move |mut request: Request<SendBody>, next: MiddlewareNext| {
                    if let Some(value) = &authorization {
                        request
                            .headers_mut()
                            .insert(header::AUTHORIZATION, value.clone());
                    }
                    next.handle(request)
                },
            )
            .timeout_global(Some(Duration::from_secs(45)))
            .build()
            .into();
        Some(Self {
            base: base.trim_end_matches('/').to_owned(),
            agent,
        })
    }
    pub fn post<T: serde::de::DeserializeOwned>(&self, route: &str, body: Value) -> Option<T> {
        self.agent
            .post(format!("{}/{route}", self.base))
            .send_json(body)
            .ok()?
            .body_mut()
            .with_config()
            .limit(8 * 1024 * 1024)
            .read_json()
            .ok()
    }
    pub fn alternatives<T: serde::de::DeserializeOwned>(
        &self,
        body: Value,
    ) -> Option<Result<T, Download>> {
        let mut res = self
            .agent
            .post(format!("{}/alternatives", self.base))
            .config()
            .http_status_as_error(false)
            .build()
            .send_json(body)
            .ok()?;
        let status = res.status().as_u16();
        let body = res.body_mut().with_config().limit(64 * 1024);
        match status {
            200 => body.read_json().ok().map(Ok),
            409 => body
                .read_json::<Value>()
                .ok()
                .and_then(|v| Self::missing(&v))
                .map(Err),
            _ => None,
        }
    }

    pub fn missing(frame: &Value) -> Option<Download> {
        serde_json::from_value(frame["download"].clone()).ok()
    }

    pub fn suggest(&self, text: String) -> Option<Offer> {
        let mut res = self
            .agent
            .post(format!("{}/suggest", self.base))
            .send_json(json!({"text":text,"tier":"fast"}))
            .ok()?;
        let body: Value = res
            .body_mut()
            .with_config()
            .limit(1024 * 1024)
            .read_json()
            .ok()?;
        Some(Offer {
            id: body["id"].as_str()?.into(),
            displayed: None,
            text: body["suggestion"].as_str()?.into(),
            model: body["model"].as_str()?.into(),
            used: 0,
        })
    }
    /// Streams /diffuse frames (NDJSON) to `each` until it returns false or the
    /// stream ends. Dropping the response closes the connection, which cancels the run.
    pub fn diffuse(&self, body: Value, mut each: impl FnMut(Value) -> bool) {
        use std::io::BufRead;
        let Ok(mut res) = self
            .agent
            .post(format!("{}/diffuse", self.base))
            .config()
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(120)))
            .build()
            .send_json(body)
        else {
            each(json!({"available": false}));
            return;
        };
        if !res.status().is_success() {
            each(
                res.body_mut()
                    .with_config()
                    .limit(64 * 1024)
                    .read_json()
                    .unwrap_or_else(|_| json!({"available":false})),
            );
            return;
        }
        if !each(json!({"open": true})) {
            return;
        }
        let reader = res
            .into_body()
            .into_with_config()
            .limit(16 * 1024 * 1024)
            .reader();
        for line in std::io::BufReader::new(reader).lines() {
            let Some(frame) = line.ok().and_then(|l| serde_json::from_str(&l).ok()) else {
                break;
            };
            if !each(frame) {
                return;
            }
        }
    }
    pub fn models(&self) -> Option<Vec<Checkpoint>> {
        self.agent
            .get(format!("{}/models", self.base))
            .call()
            .ok()?
            .body_mut()
            .with_config()
            .limit(64 * 1024)
            .read_json()
            .ok()
    }

    pub fn download_model(&self, id: &str, mut each: impl FnMut(Transfer)) -> Result<bool, String> {
        use std::io::BufRead;
        let response = self
            .agent
            .post(format!("{}/models/download", self.base))
            .config()
            .timeout_global(None)
            .build()
            .send_json(json!({"id": id}))
            .map_err(|_| "download unavailable".to_owned())?;
        let reader = response
            .into_body()
            .into_with_config()
            .limit(128 * 1024)
            .reader();
        for line in std::io::BufReader::new(reader).lines() {
            let Some(frame) = line
                .ok()
                .and_then(|line| serde_json::from_str::<Value>(&line).ok())
            else {
                break;
            };
            if frame["done"].as_bool() == Some(true) {
                return frame["error"]
                    .as_str()
                    .map_or_else(|| Ok(frame["cancelled"] != true), |err| Err(err.to_owned()));
            }
            if frame["queued"] == true {
                each(Transfer::Queued);
            } else if let Some(bytes) = frame["bytes"].as_u64() {
                each(Transfer::Running(bytes));
            }
        }
        Err("download interrupted · click to resume".into())
    }

    pub fn settings(&self) -> Option<Settings> {
        self.agent
            .get(format!("{}/settings", self.base))
            .call()
            .ok()?
            .body_mut()
            .with_config()
            .limit(8 * 1024 * 1024)
            .read_json()
            .ok()
    }
}

// One FIFO for both endpoints: feedback cannot overtake its display. Drain on exit.
pub struct Events {
    tx: Option<std::sync::mpsc::Sender<(&'static str, Value)>>,
    worker: Option<std::thread::JoinHandle<()>>,
}
impl Events {
    pub fn new(engine: Option<Engine>, fake: bool) -> Self {
        let (tx, rx) = std::sync::mpsc::channel::<(&str, Value)>();
        let worker = std::thread::spawn(move || {
            for (route, body) in rx {
                if fake {
                    let id = body["id"].as_str().unwrap();
                    if route == "displayed" {
                        eprintln!("tot-event displayed {id}");
                    } else {
                        eprintln!(
                            "tot-event feedback {id} {} {}",
                            body["outcome"].as_str().unwrap(),
                            body["visible_ms"]
                        );
                    }
                } else if let Some(e) = &engine {
                    let _ = e
                        .agent
                        .post(format!("{}/{route}", e.base))
                        .config()
                        .timeout_global(Some(Duration::from_secs(2)))
                        .build()
                        .send_json(body);
                }
            }
        });
        Self {
            tx: Some(tx),
            worker: Some(worker),
        }
    }
    pub fn send(&self, route: &'static str, body: Value) {
        let _ = self.tx.as_ref().unwrap().send((route, body));
    }
}
impl Drop for Events {
    fn drop(&mut self) {
        self.tx.take();
        let _ = self.worker.take().unwrap().join();
    }
}
pub fn prefix(before: &str) -> String {
    let start = before.char_indices().rev().nth(7999).map_or(0, |(i, _)| i);
    before[start..].into()
}
