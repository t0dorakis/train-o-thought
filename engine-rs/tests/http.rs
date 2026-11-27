use axum::{
    Json, Router,
    body::Body,
    http::StatusCode,
    response::Response,
    routing::{get, post},
};
use reqwest::{Client, Url};
use serde_json::{Value, json};
use std::{
    fs,
    net::{Ipv4Addr, SocketAddrV4},
    path::PathBuf,
    sync::{Arc, Mutex},
};
use tokio::{net::TcpListener, sync::Notify, task::JoinHandle};
use tot_engine::{
    Config, State,
    fast::{FastWorker, GenerationRequest},
    router,
};

const GOOD: &str = include_str!("fixtures/mlx-success.json");
const BLANK: &str = include_str!("fixtures/mlx-blank.json");

struct Server {
    port: u16,
    task: JoinHandle<()>,
    home: Option<tempfile::TempDir>,
}

impl Server {
    async fn start(router: Router) -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let task = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        Self {
            port,
            task,
            home: None,
        }
    }
}

impl Server {
    fn event_log(&self) -> PathBuf {
        self.home
            .as_ref()
            .unwrap()
            .path()
            .join(".train-o-thought/events.jsonl")
    }

    fn events(&self) -> Vec<Value> {
        fs::read_to_string(self.event_log())
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.task.abort();
    }
}

type Calls = Arc<Mutex<Vec<Value>>>;

async fn worker(status: StatusCode, reply: &'static str) -> (Server, Calls) {
    let calls = Calls::default();
    let capture = Arc::clone(&calls);
    let router = Router::new()
        .route("/health", get(move || async move { status }))
        .route(
            "/v1/completions",
            post(move |Json(body): Json<Value>| async move {
                capture.lock().unwrap().push(body);
                Response::builder()
                    .status(status)
                    .body(Body::from(reply))
                    .unwrap()
            }),
        );
    (Server::start(router).await, calls)
}

fn worker_url(port: u16) -> Url {
    Url::parse(&format!("http://127.0.0.1:{port}/v1/completions")).unwrap()
}

async fn engine(port: u16) -> Server {
    let home = tempfile::tempdir().unwrap();
    let mut server = Server::start(router(
        State::new(Config {
            listen: SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0),
            fast_url: worker_url(port),
            fast_model: "gemma-fixture".into(),
            fast_model_dir: None,
            words: None,
            event_log: home.path().join(".train-o-thought/events.jsonl"),
            slow_model_dir: None,
            inkling_python: "python3".into(),
        })
        .unwrap(),
    ))
    .await;
    server.home = Some(home);
    server
}

fn client() -> Client {
    Client::builder().no_proxy().build().unwrap()
}

async fn suggest(engine: &Server, doc: Value) -> Value {
    suggest_on(engine.port, doc).await
}

async fn suggest_on(port: u16, doc: Value) -> Value {
    let r = client()
        .post(format!("http://127.0.0.1:{port}/suggest"))
        .json(&doc)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::OK);
    let offer: Value = r.json().await.unwrap();
    assert!(offer["ms"].is_u64());
    assert_eq!(
        uuid::Uuid::parse_str(offer["id"].as_str().unwrap())
            .unwrap()
            .get_version_num(),
        4
    );
    offer
}

async fn record(engine: &Server, route: &str, body: Value) {
    let reply = client()
        .post(format!("http://127.0.0.1:{}/{route}", engine.port))
        .json(&body)
        .send()
        .await
        .unwrap();
    assert_eq!(reply.status(), StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn overlapping_suggest_requests_keep_confidence_and_lifecycle_separate() {
    let started = Arc::new(Notify::new());
    let release = Arc::new(Notify::new());
    let worker = Server::start(Router::new().route("/v1/completions", post({
        let started = Arc::clone(&started);
        let release = Arc::clone(&release);
        move |Json(body): Json<Value>| async move {
            if body["prompt"] == "Café!" {
                started.notify_one();
                release.notified().await;
                return GOOD;
            }
            r#"{"choices":[{"text":" grünt","finish_reason":"stop"}],"usage":{"completion_tokens":2}}"#
        }
    }))).await;
    let engine = engine(worker.port).await;
    let first = tokio::spawn(suggest_on(engine.port, json!({"text": "Café!"})));
    tokio::time::timeout(std::time::Duration::from_secs(3), started.notified())
        .await
        .unwrap();
    let blank = suggest(&engine, json!({"text": "\n"})).await;
    let busy = suggest(&engine, json!({"text": "Another"})).await;
    assert_fallback(&busy);
    release.notify_one();
    let first = first.await.unwrap();
    let second = suggest(&engine, json!({"text": "Café\n"})).await;
    assert_eq!(second["suggestion"], "grünt");
    let unseen = suggest(&engine, json!({"text": "Nicht gezeigt"})).await;
    assert!(!unseen["suggestion"].as_str().unwrap().is_empty());

    for (offer, outcome, accepted) in [(&first, "tab", true), (&second, "escape", false)] {
        record(&engine, "displayed", json!({"id": offer["id"]})).await;
        record(
            &engine,
            "feedback",
            json!({"id": offer["id"], "outcome": outcome,
            "accepted": accepted, "visible_ms": 120, "suggestion": offer["suggestion"],
            "tier": "fast", "model": offer["model"], "extra": "not logged"}),
        )
        .await;
    }

    let rows = engine.events();
    assert_eq!(rows.len(), 9);
    assert!(rows.iter().all(|row| row["ts"].as_f64().unwrap() > 0.0));
    let generated = rows.iter().find(|row| row["id"] == first["id"]).unwrap();
    for (key, value) in json!({"kind": "generated", "lp_first": -0.25, "lp_min": -0.25,
        "lp_mean": -0.25, "tokens": 1, "margin_first": 1.0, "tier": "fast", "voice": "none",
        "doc_chars": 5, "after_punct": true, "after_space": false, "after_newline": false,
        "suggestion": first["suggestion"], "model": first["model"], "ms": first["ms"]
    })
    .as_object()
    .unwrap()
    {
        assert_eq!(&generated[key], value, "{key}");
    }
    assert!(generated.get("text").is_none());
    let unseen_rows: Vec<_> = rows
        .iter()
        .filter(|row| row["id"] == unseen["id"])
        .collect();
    assert_eq!(unseen_rows.len(), 1);
    assert_eq!(unseen_rows[0]["kind"], "generated");
    assert!(unseen_rows[0].get("tokens").is_none());
    let blank_row = rows.iter().find(|row| row["id"] == blank["id"]).unwrap();
    assert_eq!(blank_row["after_newline"], true);
    assert!(blank_row.get("tokens").is_none());
    assert!(rows.iter().any(|row| row["kind"] == "error"));
    for (offer, outcome, accepted) in [(&first, "tab", true), (&second, "escape", false)] {
        let lifecycle: Vec<_> = rows.iter().filter(|row| row["id"] == offer["id"]).collect();
        assert_eq!(
            lifecycle
                .iter()
                .map(|row| row["kind"].as_str().unwrap())
                .collect::<Vec<_>>(),
            ["generated", "displayed", "feedback"]
        );
        assert_eq!(lifecycle[2]["outcome"], outcome);
        assert_eq!(lifecycle[2]["accepted"], accepted);
        assert_eq!(lifecycle[2]["visible_ms"], 120);
        assert!(lifecycle[2].get("extra").is_none());
        if !accepted {
            assert!(lifecycle[0].get("lp_first").is_none());
        }
    }
}

async fn health(engine: &Server, status: StatusCode) {
    let r = client()
        .get(format!("http://127.0.0.1:{}/health", engine.port))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), status);
    assert_eq!(
        r.json::<Value>().await.unwrap(),
        json!({"ok": status.is_success()})
    );
}

#[tokio::test]
async fn fast_offer_preserves_spaces_and_has_unique_id() {
    let (worker, calls) = worker(StatusCode::OK, GOOD).await;
    let engine = engine(worker.port).await;
    health(&engine, StatusCode::OK).await;
    let first = suggest(&engine, json!({"text": "Dann ging es", "tier": "fast"})).await;
    let second = suggest(&engine, json!({"text": "Dann ging es \t"})).await;
    assert_eq!(first["suggestion"], " am frühen Morgen");
    assert_eq!(second["suggestion"], "am frühen Morgen");
    assert_eq!(first["model"], "gemma-fixture");
    assert_ne!(first["id"], second["id"]);
    let expected = json!({"prompt": "Dann ging es", "max_tokens": 12, "temperature": 0.0,
        "stop": ["\n"], "stream": false, "logprobs": true, "top_logprobs": 2});
    assert_eq!(*calls.lock().unwrap(), [expected.clone(), expected]);
    let events = engine.events();
    assert_eq!(events.len(), 2);
    assert_eq!(events[0]["id"], first["id"]);
    assert_eq!(events[1]["after_space"], true);
}

#[tokio::test]
async fn blank_prompt_and_unsupported_slow_skip_the_worker() {
    let (worker, calls) = worker(StatusCode::OK, GOOD).await;
    let engine = engine(worker.port).await;
    let blank = suggest(&engine, json!({"text": "\t\n\u{2003}"})).await;
    let slow = suggest(&engine, json!({"text": "Dann ging es", "tier": "slow"})).await;
    assert_eq!(blank["suggestion"], "");
    assert_eq!(blank["model"], "gemma-fixture");
    assert_fallback(&slow);
    assert!(calls.lock().unwrap().is_empty());
    let models = client()
        .get(format!("http://127.0.0.1:{}/models", engine.port))
        .send()
        .await
        .unwrap();
    assert_eq!(models.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn blank_completion_keeps_the_model_id() {
    let (worker, calls) = worker(StatusCode::OK, BLANK).await;
    let engine = engine(worker.port).await;
    let blank = suggest(&engine, json!({"text": "A"})).await;
    assert_eq!(blank["suggestion"], "");
    assert_eq!(blank["model"], "gemma-fixture");
    assert_eq!(calls.lock().unwrap().len(), 1);
    let events = engine.events();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["id"], blank["id"]);
    assert!(events[0].get("lp_first").is_none());
}

fn assert_fallback(offer: &Value) {
    assert_eq!(offer["suggestion"], "");
    assert_eq!(offer["model"], "");
    assert_eq!(offer["ms"], 0);
}

#[tokio::test]
async fn unavailable_worker_falls_back_and_is_not_ready() {
    let (worker, calls) = worker(StatusCode::SERVICE_UNAVAILABLE, "offline").await;
    let engine = engine(worker.port).await;
    health(&engine, StatusCode::SERVICE_UNAVAILABLE).await;
    assert_fallback(&suggest(&engine, json!({"text": "A"})).await);
    assert_eq!(calls.lock().unwrap().len(), 1);

    // Bind but don't listen, so the port is reserved yet connections are refused.
    let closed = tokio::net::TcpSocket::new_v4().unwrap();
    closed.bind((Ipv4Addr::LOCALHOST, 0).into()).unwrap();
    let offline = self::engine(closed.local_addr().unwrap().port()).await;
    health(&offline, StatusCode::SERVICE_UNAVAILABLE).await;
    assert_fallback(&suggest(&offline, json!({"text": "A"})).await);
}

#[tokio::test]
async fn malformed_worker_replies_fall_back() {
    for reply in [
        "not-json",
        r#"{"choices":[],"usage":{"completion_tokens":1}}"#,
        r#"{"choices":[{}]}"#,
    ] {
        let (worker, _) = worker(StatusCode::OK, reply).await;
        let engine = engine(worker.port).await;
        assert_fallback(&suggest(&engine, json!({"text": "A"})).await);
    }
}

#[tokio::test]
async fn adapter_keeps_raw_text_token_count_and_request_local_logprobs() {
    let (worker, calls) = worker(StatusCode::OK, GOOD).await;
    let result = FastWorker::new(&worker_url(worker.port))
        .unwrap()
        .generate(GenerationRequest {
            prompt: "Un texte",
            model: Some("/models/gemma-4-E2B-4bit"),
            max_tokens: 48,
            stop: &["\n\n"],
        })
        .await
        .unwrap();
    assert_eq!(result.text, " am frühen Morgen angek");
    assert_eq!(result.finish_reason, "length");
    assert_eq!(result.completion_tokens, 12);
    let lp = result.logprobs.unwrap();
    assert_eq!(lp[0].logprob, Some(-0.25));
    assert_eq!(lp[0].top_logprobs[1].logprob, -1.25);
    assert_eq!(lp[1].logprob, None);
    assert_eq!(
        *calls.lock().unwrap(),
        [json!({"prompt": "Un texte", "max_tokens": 48,
        "model": "/models/gemma-4-E2B-4bit", "stop": ["\n\n"], "temperature": 0.0,
        "stream": false, "logprobs": true, "top_logprobs": 2})]
    );
}
