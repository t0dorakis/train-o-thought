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
    fs::{self, File, FileTimes},
    net::{Ipv4Addr, SocketAddrV4},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, SystemTime},
};
use tokio::{net::TcpListener, sync::Notify, task::JoinHandle};
use tot_engine::{
    Config, State,
    fast::{FastWorker, GenerationRequest},
    prompt::SEPARATOR,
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

fn config(port: u16, dir: &Path) -> Config {
    Config {
        listen: SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0),
        fast_url: worker_url(port),
        fast_model: "gemma-fixture".into(),
        fast_model_dir: None,
        managed_fast: None,
        models_dir: dir.join("models"),
        samples_dir: dir.join("samples"),
        sample_chars: 12000,
        voice: None,
        words: None,
        event_log: dir.join(".train-o-thought/events.jsonl"),
        slow_model_dir: None,
        inkling_python: "python3".into(),
    }
}

async fn engine_with(config: Config) -> Server {
    Server::start(router(State::new(config).unwrap())).await
}

async fn engine(port: u16) -> Server {
    let home = tempfile::tempdir().unwrap();
    let mut server = engine_with(config(port, home.path())).await;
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
        json!({"ok": status.is_success(), "models": ["gemma-fixture"],
            "fast": "gemma-fixture", "slow": "gemma-fixture", "voices": ["none"], "voice": "none"})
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
async fn blank_prompt_skips_the_worker_and_slow_uses_its_own_budget() {
    let (worker, calls) = worker(StatusCode::OK, GOOD).await;
    let engine = engine(worker.port).await;
    let blank = suggest(&engine, json!({"text": "\t\n\u{2003}"})).await;
    let slow = suggest(&engine, json!({"text": "Dann ging es", "tier": "slow"})).await;
    assert_eq!(blank["suggestion"], "");
    assert_eq!(blank["model"], "gemma-fixture");
    assert_eq!(slow["suggestion"], " am frühen Morgen angek");
    assert_eq!(slow["model"], "gemma-fixture");
    assert_eq!(
        *calls.lock().unwrap(),
        [json!({"prompt": "Dann ging es", "max_tokens": 48,
        "stop": ["\n\n"], "temperature": 0.0, "stream": false, "logprobs": true, "top_logprobs": 2})]
    );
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

fn model_dir(root: &Path, id: &str) -> String {
    let path = root.join(id);
    fs::create_dir_all(&path).unwrap();
    fs::write(path.join("config.json"), "{}").unwrap();
    path.canonicalize()
        .unwrap()
        .into_os_string()
        .into_string()
        .unwrap()
}

async fn models(engine: &Server, update: Option<Value>, status: StatusCode) -> Value {
    let url = format!("http://127.0.0.1:{}/models", engine.port);
    let request = match update {
        Some(body) => client().post(url).json(&body),
        None => client().get(url),
    };
    let response = request.send().await.unwrap();
    assert_eq!(response.status(), status);
    response.json().await.unwrap()
}

#[tokio::test]
async fn mixed_updates_are_atomic_and_only_advertised_choices_are_accepted() {
    let (worker, calls) = worker(StatusCode::OK, GOOD).await;
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = config(worker.port, dir.path());
    let other = model_dir(&cfg.models_dir, "Älternativ");
    model_dir(&cfg.models_dir, "inkling-2-mini-4bit");
    fs::create_dir_all(cfg.models_dir.join("incomplete")).unwrap();
    let default = model_dir(dir.path(), "explicit-worker-model");
    cfg.fast_model_dir = Some(default.clone());
    fs::create_dir_all(cfg.samples_dir.join("Stimme")).unwrap();
    cfg.voice = Some("none".into());
    let engine = engine_with(cfg).await;
    let initial = json!({"models": ["gemma-fixture", "Älternativ"], "fast": "gemma-fixture",
        "slow": "gemma-fixture", "voices": ["none", "Stimme"], "voice": "none"});
    assert_eq!(models(&engine, None, StatusCode::OK).await, initial);
    for invalid in [
        json!({"voice": "Stimme", "fast": "Älternativ", "slow": "inkling-2-mini-4bit"}),
        json!({"voice": "../Stimme", "slow": "Älternativ"}),
        json!({"fast": other, "voice": "Stimme"}),
        json!({"fast": "Älternativ", "voice": 12}),
    ] {
        let mut result = models(&engine, Some(invalid), StatusCode::BAD_REQUEST).await;
        assert!(result.as_object_mut().unwrap().remove("error").is_some());
        assert_eq!(result, initial);
        assert_eq!(models(&engine, None, StatusCode::OK).await, initial);
    }
    let next = models(
        &engine,
        Some(json!({"fast": "Älternativ", "slow": "gemma-fixture", "voice": "Stimme"})),
        StatusCode::OK,
    )
    .await;
    assert_eq!(next["voice"], "Stimme");
    assert_eq!(
        suggest(&engine, json!({"tier": "fast", "text": "A"})).await["model"],
        "Älternativ"
    );
    assert_eq!(
        suggest(&engine, json!({"tier": "slow", "text": "A"})).await["model"],
        "gemma-fixture"
    );
    let calls = calls.lock().unwrap();
    assert_eq!(calls[0]["model"], other);
    assert_eq!(calls[1]["model"], default);
}

#[cfg(unix)]
#[tokio::test]
async fn configured_inkling_is_selectable_in_both_tiers_and_uses_the_voice() {
    use std::os::unix::fs::PermissionsExt;

    let (worker, calls) = worker(StatusCode::OK, GOOD).await;
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = config(worker.port, dir.path());
    let model = model_dir(dir.path(), "inkling-fixture");
    cfg.slow_model_dir = Some(model.into());
    cfg.inkling_python = dir.path().join("fake-inkling");
    fs::write(
        &cfg.inkling_python,
        r#"#!/usr/bin/env python3
import json, sys
print(json.dumps({'ready': True}), flush=True)
for line in sys.stdin:
    req = json.loads(line)
    if 'Fixture voice' in req['prompt']:
        reply = f" Budget {req['max_tokens']}. Extra sentence!"
        print(json.dumps({'text': reply, 'generation_tokens': 5}), flush=True)
    else:
        print(json.dumps({'error': 'voice missing'}), flush=True)
"#,
    )
    .unwrap();
    fs::set_permissions(&cfg.inkling_python, fs::Permissions::from_mode(0o700)).unwrap();
    fs::create_dir_all(&cfg.samples_dir).unwrap();
    sample(&cfg.samples_dir.join("voice.md"), "Fixture voice", 1);
    let state = State::new(cfg).unwrap();
    let engine = Server::start(router(state.clone())).await;
    let initial = models(&engine, None, StatusCode::OK).await;
    let inkling = "inkling-2-mini-4bit";
    assert_eq!(initial["models"], json!(["gemma-fixture", inkling]));
    assert_eq!(initial["slow"], inkling);
    let slow = suggest(&engine, json!({"tier": "slow", "text": "Draft"})).await;
    assert_eq!(slow["model"], inkling);
    assert_eq!(slow["suggestion"], " Budget 48. Extra sentence!");
    models(
        &engine,
        Some(json!({"fast": inkling, "slow": "gemma-fixture"})),
        StatusCode::OK,
    )
    .await;
    let fast = suggest(&engine, json!({"tier": "fast", "text": "Draft"})).await;
    assert_eq!(fast["model"], inkling);
    assert_eq!(fast["suggestion"], " Budget 12.");
    assert_eq!(
        suggest(&engine, json!({"tier": "slow", "text": "Draft"})).await["model"],
        "gemma-fixture"
    );
    state.shutdown_inkling().await;
    assert_eq!(calls.lock().unwrap().len(), 1);
}

fn sample(path: &Path, body: impl AsRef<[u8]>, seconds: u64) {
    fs::write(path, body).unwrap();
    File::open(path)
        .unwrap()
        .set_times(
            FileTimes::new().set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(seconds)),
        )
        .unwrap();
}

#[tokio::test]
async fn voices_use_newest_unicode_samples_up_to_the_cap_and_reread_edits() {
    let (worker, calls) = worker(StatusCode::OK, GOOD).await;
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = config(worker.port, dir.path());
    cfg.sample_chars = 7;
    let samples = cfg.samples_dir.clone();
    let named = samples.join("Zürich");
    fs::create_dir_all(named.join("nested")).unwrap();
    for name in [".hidden", "none", "default"] {
        fs::create_dir(samples.join(name)).unwrap();
    }
    sample(&samples.join("old.txt"), "Frühalt", 1);
    sample(&samples.join("new.md"), b" \xffNeu\r\n ", 2);
    sample(&samples.join("blank.md"), "\u{2003}\n", 3);
    sample(&samples.join("ignore.pdf"), "ignore", 4);
    sample(&named.join("nested/part.md"), "ä😀Zürich", 1);
    let engine = engine_with(cfg).await;
    let initial = models(&engine, None, StatusCode::OK).await;
    assert_eq!(initial["voices"], json!(["none", "default", "Zürich"]));
    assert_eq!(initial["voice"], "default");
    suggest(&engine, json!({"text": "Weiter"})).await;
    models(&engine, Some(json!({"voice": "Zürich"})), StatusCode::OK).await;
    suggest(&engine, json!({"text": "Weiter"})).await;
    sample(&named.join("nested/part.md"), " neu\r\nja ", 1);
    suggest(&engine, json!({"text": "Weiter"})).await;
    models(&engine, Some(json!({"voice": "none"})), StatusCode::OK).await;
    suggest(&engine, json!({"text": "Weiter"})).await;
    fs::create_dir(samples.join("Bonn")).unwrap();
    assert_eq!(
        models(&engine, None, StatusCode::OK).await["voices"],
        json!(["none", "default", "Bonn", "Zürich"])
    );
    let calls = calls.lock().unwrap();
    let prompts: Vec<_> = calls
        .iter()
        .map(|c| c["prompt"].as_str().unwrap())
        .collect();
    assert_eq!(
        prompts,
        [
            format!("Neu{SEPARATOR}Früh{SEPARATOR}Weiter"),
            format!("ä😀Züric{SEPARATOR}Weiter"),
            format!("neu\nja{SEPARATOR}Weiter"),
            "Weiter".into()
        ]
    );
}

#[tokio::test]
async fn in_flight_offer_keeps_model_and_voice_during_update() {
    use tokio::sync::mpsc;
    let (sent, mut requests) = mpsc::channel(2);
    let release = Arc::new(Notify::new());
    let block = Arc::clone(&release);
    let worker = Server::start(Router::new().route(
        "/v1/completions",
        post(move |Json(body): Json<Value>| async move {
            let first = body["prompt"].as_str().unwrap().ends_with("First");
            sent.send(body).await.unwrap();
            if first {
                block.notified().await;
            }
            GOOD
        }),
    ))
    .await;
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = config(worker.port, dir.path());
    let other = model_dir(&cfg.models_dir, "other");
    fs::create_dir_all(cfg.samples_dir.join("old")).unwrap();
    sample(&cfg.samples_dir.join("old/style.md"), "old voice", 1);
    cfg.voice = Some("old".into());
    let mut engine = engine_with(cfg).await;
    engine.home = Some(dir);
    let engine = Arc::new(engine);
    let active = Arc::clone(&engine);
    let first =
        tokio::spawn(
            async move { suggest(&active, json!({"tier": "slow", "text": "First"})).await },
        );
    let call = requests.recv().await.unwrap();
    assert_eq!(call["prompt"], format!("old voice{SEPARATOR}First"));
    assert!(call.get("model").is_none());
    models(
        &engine,
        Some(json!({"voice": "none", "slow": "other"})),
        StatusCode::OK,
    )
    .await;
    release.notify_one();
    assert_eq!(first.await.unwrap()["model"], "gemma-fixture");
    assert_eq!(
        suggest(&engine, json!({"tier": "slow", "text": "Next"})).await["model"],
        "other"
    );
    let call = requests.recv().await.unwrap();
    assert_eq!(call["prompt"], "Next");
    assert_eq!(call["model"], other);
    let events = engine.events();
    assert_eq!(events[0]["tier"], "slow");
    assert_eq!(events[0]["voice"], "old");
    assert_eq!(events[0]["model"], "gemma-fixture");
    assert_eq!(events[1]["voice"], "none");
    assert_eq!(events[1]["model"], "other");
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
