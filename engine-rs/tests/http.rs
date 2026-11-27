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
    net::{Ipv4Addr, SocketAddrV4},
    sync::{Arc, Mutex},
};
use tokio::{net::TcpListener, task::JoinHandle};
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
}

impl Server {
    async fn start(router: Router) -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let task = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        Self { port, task }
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
    Server::start(router(
        State::new(Config {
            listen: SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0),
            fast_url: worker_url(port),
            fast_model: "gemma-fixture".into(),
            fast_model_dir: None,
            words: None,
        })
        .unwrap(),
    ))
    .await
}

fn client() -> Client {
    Client::builder().no_proxy().build().unwrap()
}

async fn suggest(engine: &Server, doc: Value) -> Value {
    let r = client()
        .post(format!("http://127.0.0.1:{}/suggest", engine.port))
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
