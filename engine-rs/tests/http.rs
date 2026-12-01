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
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use tokio::{net::TcpListener, sync::Notify, task::JoinHandle};
use tot_engine::{
    Config, DiffuseConfig, State,
    fast::{FastWorker, GenerationRequest},
    router,
};

const SEPARATOR: &str = "\n\n* * *\n\n";
const GOOD: &str = include_str!("fixtures/completion-success.json");
const BLANK: &str = include_str!("fixtures/completion-blank.json");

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
        fast_url: Some(worker_url(port)),
        fast_model: "gemma-fixture".into(),
        fast_model_dir: None,
        managed_fast: None,
        models_dir: dir.join("models"),
        samples_dir: dir.join("samples"),
        words: None,
        diffuse: None,
        event_log: dir.join(".train-o-thought/events.jsonl"),
        home: dir.into(),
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
        "lp_mean": -0.25, "tokens": 1, "margin_first": 1.0, "tier": "fast",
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
        "stop": [], "stream": false, "logprobs": true, "top_logprobs": 2});
    assert_eq!(*calls.lock().unwrap(), [expected.clone(), expected]);
    let events = engine.events();
    assert_eq!(events.len(), 2);
    assert_eq!(events[0]["id"], first["id"]);
    assert_eq!(events[1]["after_space"], true);
}

#[tokio::test]
async fn blank_prompt_skips_the_worker() {
    let (worker, calls) = worker(StatusCode::OK, GOOD).await;
    let engine = engine(worker.port).await;
    let blank = suggest(&engine, json!({"text": "\t\n\u{2003}"})).await;
    assert_eq!(blank["suggestion"], "");
    assert_eq!(blank["model"], "gemma-fixture");
    assert!(calls.lock().unwrap().is_empty());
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
    fs::write(path.join("model.gguf"), "fixture").unwrap();
    path.join("model.gguf")
        .canonicalize()
        .unwrap()
        .into_os_string()
        .into_string()
        .unwrap()
}

async fn request(
    engine: &Server,
    path: &str,
    method: reqwest::Method,
    body: Option<Value>,
) -> reqwest::Response {
    let mut request = client().request(method, format!("http://127.0.0.1:{}/{path}", engine.port));
    if let Some(body) = body {
        request = request.json(&body);
    }
    request.send().await.unwrap()
}

async fn settings(engine: &Server, body: Option<Value>) -> Value {
    let method = if body.is_some() {
        reqwest::Method::POST
    } else {
        reqwest::Method::GET
    };
    request(engine, "settings", method, body)
        .await
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap()
}

async fn post_json(engine: &Server, path: &str, body: Option<Value>) -> Value {
    request(engine, path, reqwest::Method::POST, body)
        .await
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap()
}

#[tokio::test]
async fn settings_validate_atomically_and_restore_on_restart() {
    let (worker, _) = worker(StatusCode::OK, GOOD).await;
    let home = tempfile::tempdir().unwrap();
    let cfg = || config(worker.port, home.path());
    let samples = cfg().samples_dir;
    let trial = "lfm2.5-2.6b-base-Q4_K_M";
    let trial_dir = cfg().models_dir.join(trial);
    fs::create_dir_all(&trial_dir).unwrap();
    let trial_file = trial_dir.join("LFM2.5-2.6B-Base.Q4_K_M.gguf");
    fs::File::create(&trial_file)
        .unwrap()
        .set_len(1_674_454_080)
        .unwrap();
    let tokenizer = tokenizers::Tokenizer::new(
        tokenizers::models::wordlevel::WordLevel::builder()
            .vocab(
                [("steam power".into(), 0), ("steam".into(), 1)]
                    .into_iter()
                    .collect(),
            )
            .build()
            .unwrap(),
    );
    tokenizer
        .save(trial_dir.join("tokenizer.json"), false)
        .unwrap();
    fs::create_dir_all(samples.join("voice/nested")).unwrap();
    let path = "voice/nested/Train.md";
    fs::write(samples.join(path), "steam power").unwrap();
    fs::write(samples.join("ignore.pdf"), "skip").unwrap();
    std::os::unix::fs::symlink(samples.join(path), samples.join("alias.md")).unwrap();
    let engine = engine_with(cfg()).await;
    let saved = home.path().join(".train-o-thought/settings.json");
    let prompt = home.path().join("prompt.md");
    assert_eq!(
        fs::read_to_string(&prompt).unwrap(),
        "{{voice}}\n\n* * *\n\n{{draft}}"
    );
    let initial = json!({"model":"gemma-fixture", "models":[{"id":"gemma-fixture","trial":false},{"id":trial,"trial":true}],
        "temperature":0.,"tokens":12,"texts":[{"path":path,"name":"Train","on":false,"share":1.,"chars":11,"tokens":null}],"prompt_path":prompt});
    assert_eq!(settings(&engine, None).await, initial);
    let changed = settings(
        &engine,
        Some(json!({"model":trial,"temperature":1.2,"tokens":24,
        "texts":[{"path":path,"on":false,"share":0.5}]})),
    )
    .await;
    assert_eq!(
        changed["texts"],
        json!([{"path":path,"name":"Train","on":false,"share":0.5,"chars":5,"tokens":1}])
    );
    assert_eq!(changed["model"], trial);
    assert_eq!(changed["temperature"], 1.2);
    assert_eq!(changed["tokens"], 24);
    let persisted = fs::read(&saved).unwrap();
    for invalid in [
        json!({"model":"unknown"}),
        json!({"model":trial_file}),
        json!({"model":null}),
        json!({"model":42}),
        json!({"temperature":-0.01}),
        json!({"temperature":1.21}),
        json!({"temperature":null}),
        json!({"temperature":".4"}),
        json!({"tokens":-4}),
        json!({"tokens":13}),
        json!({"tokens":4.5}),
        json!({"tokens":null}),
        json!({"texts":null}),
        json!({"texts":{}}),
        json!({"voice":"none"}),
        json!({"texts":[{"path":"../Train.md"}]}),
        json!({"texts":[{"path":samples.join(path)}]}),
        json!({"texts":[{"path":"alias.md"}]}),
        json!({"texts":[{"on":true}]}),
        json!({"texts":[{"path":null}]}),
        json!({"texts":[{"path":path},{"path":path,"on":true}]}),
        json!({"texts":[{"path":path,"on":null}]}),
        json!({"texts":[{"path":path,"on":1}]}),
        json!({"texts":[{"path":path,"share":1.01}]}),
        json!({"texts":[{"path":path,"share":0.049}]}),
        json!({"texts":[{"path":path,"share":null}]}),
        json!({"texts":[{"path":path,"share":"half"}]}),
        json!({"texts":[{"path":path,"name":"renamed"}]}),
        json!({"model":"gemma-fixture","temperature":0.,"tokens":4,"texts":[{"path":path,"on":true},{"path":"missing.txt","on":true}]}),
    ] {
        assert_eq!(
            request(
                &engine,
                "settings",
                reqwest::Method::POST,
                Some(invalid.clone())
            )
            .await
            .status(),
            StatusCode::BAD_REQUEST,
            "{invalid}"
        );
        assert_eq!(fs::read(&saved).unwrap(), persisted);
        assert_eq!(settings(&engine, None).await, changed);
    }
    let bad_json = client()
        .post(format!("http://127.0.0.1:{}/settings", engine.port))
        .header("Content-Type", "application/json")
        .body("{")
        .send()
        .await
        .unwrap();
    assert_eq!(bad_json.status(), StatusCode::BAD_REQUEST);
    drop(engine);
    let engine = engine_with(cfg()).await;
    assert_eq!(settings(&engine, None).await, changed);
    for tokens in [4, 8, 12, 24] {
        let view = settings(&engine, Some(json!({"tokens":tokens}))).await;
        assert_eq!(view["tokens"], tokens);
        assert_eq!(view["texts"], changed["texts"]);
    }
    let view = settings(
        &engine,
        Some(json!({"temperature":0., "texts":[{"path":path,"share":0.05,"on":true}]})),
    )
    .await;
    assert_eq!(view["temperature"], 0.);
    assert_eq!(view["texts"][0]["share"], 0.05);
    assert_eq!(view["texts"][0]["on"], true);
    assert_eq!(view["texts"][0]["chars"], 0);
}

#[tokio::test]
async fn rescan_renders_zero_one_and_three_nodes_in_list_order() {
    let (worker, calls) = worker(StatusCode::OK, GOOD).await;
    let dir = tempfile::tempdir().unwrap();
    let cfg = config(worker.port, dir.path());
    let samples = cfg.samples_dir.clone();
    let engine = engine_with(cfg).await;
    let body = json!({"text":"Über {{voice}} \t"});
    let draft = "Über {{voice}}";
    let assert_render = |want: String, paths: Vec<&'static str>| {
        let engine = &engine;
        let calls = &calls;
        let body = body.clone();
        async move {
            let preview = post_json(engine, "context", Some(body.clone())).await;
            let parts = preview["parts"].as_array().unwrap();
            assert_eq!(
                parts
                    .iter()
                    .map(|p| p["text"].as_str().unwrap())
                    .collect::<String>(),
                want
            );
            assert_eq!(
                parts
                    .iter()
                    .filter_map(|p| p["path"].as_str())
                    .collect::<Vec<_>>(),
                paths
            );
            assert!(
                parts
                    .iter()
                    .all(|p| p["chars"] == p["text"].as_str().unwrap().chars().count())
            );
            assert_eq!(preview["chars"], want.chars().count());
            suggest(engine, body).await;
            let calls = calls.lock().unwrap();
            let wire = calls.last().unwrap();
            assert_eq!(wire["prompt"], want);
            for key in [
                "max_tokens",
                "temperature",
                "stop",
                "stream",
                "logprobs",
                "top_logprobs",
            ] {
                assert_eq!(wire[key], preview["settings"][key]);
            }
            preview
        }
    };
    assert_render(draft.into(), vec![]).await;
    fs::create_dir_all(samples.join("b")).unwrap();
    fs::write(samples.join("a.txt"), "Café crème melts").unwrap();
    assert_eq!(settings(&engine, None).await["texts"], json!([]));
    post_json(&engine, "rescan", None).await;
    settings(
        &engine,
        Some(
            json!({"texts":[{"path":"a.txt","on":true,"share":0.5}],"temperature":0.4,"tokens":8}),
        ),
    )
    .await;
    let one = assert_render(format!("Café{SEPARATOR}{draft}"), vec!["a.txt"]).await;
    assert_eq!(one["settings"]["max_tokens"], 8);
    assert_eq!(one["settings"]["temperature"], 0.4);
    assert_eq!(one["parts"][0]["kind"], "text");
    fs::write(samples.join("b/z.md"), "{{draft}} is literal").unwrap();
    fs::write(samples.join("c.md"), "Über den Bach").unwrap();
    fs::write(
        dir.path().join("prompt.md"),
        format!("Lead {{{{draft}}}}\n{{{{voice}}}}{SEPARATOR}End."),
    )
    .unwrap();
    let list = post_json(&engine, "rescan", None).await;
    assert_eq!(list["texts"][0]["share"], 0.5);
    assert_eq!(list["texts"][2]["path"], "c.md");
    settings(
        &engine,
        Some(json!({"texts":[{"path":"b/z.md","on":true},{"path":"c.md","on":true,"share":0.65}]})),
    )
    .await;
    assert_render(format!("Lead {draft}\nCafé{SEPARATOR}{{{{draft}}}} is literal{SEPARATOR}Über den{SEPARATOR}End."), vec!["a.txt","b/z.md","c.md"]).await;
    settings(&engine, Some(json!({"texts":[{"path":"a.txt","on":false},{"path":"b/z.md","on":false},{"path":"c.md","on":false}]}))).await;
    assert_render(format!("Lead {draft}\nEnd."), vec![]).await;
    fs::remove_file(samples.join("c.md")).unwrap();
    assert_eq!(
        post_json(&engine, "rescan", None).await["texts"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
}

#[tokio::test]
async fn fast_keeps_first_nonempty_line() {
    let (worker, calls) = worker(StatusCode::OK, r#"{"choices":[{"text":"\n \r\n then the ferry arrived.\nNext line","finish_reason":"length"}],"usage":{"completion_tokens":12}}"#).await;
    let engine = engine(worker.port).await;
    assert_eq!(
        suggest(&engine, json!({"text":"We waited;"})).await["suggestion"],
        " then the ferry arrived."
    );
    assert_eq!(calls.lock().unwrap()[0]["stop"], json!([]));
}

#[tokio::test]
async fn registry_lists_uninstalled_kinds_and_refuses_unknown_downloads() {
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = config(9, dir.path());
    cfg.fast_url = None;
    let engine = engine_with(cfg).await;
    let rows: Vec<Value> = request(&engine, "models", reqwest::Method::GET, None)
        .await
        .json()
        .await
        .unwrap();
    for (kind, id) in [
        ("completion", "lfm2.5-2.6b-base-Q4_K_M"),
        ("words", "words-gemma-4-E2B-Q4_K_M"),
        ("diffusion", "dream-v0-base-7b-Q4_K_M"),
    ] {
        let row = rows.iter().find(|r| r["id"] == id).unwrap();
        assert_eq!(row["kind"], kind);
        assert_eq!(row["installed"], false);
        assert!(row["size"].as_u64().unwrap() > 0 && row["license"].is_string());
    }
    assert_eq!(
        request(
            &engine,
            "models/download",
            reqwest::Method::POST,
            Some(json!({"id":"../models"}))
        )
        .await
        .status(),
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn retired_metaphor_route_is_not_served() {
    let engine = engine(1).await;
    let response = client()
        .post(format!("http://127.0.0.1:{}/metaphors", engine.port))
        .json(&json!({"word": "ferry"}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn context_previews_the_wire_prompt_without_generating_or_logging() {
    let (worker, calls) = worker(StatusCode::OK, GOOD).await;
    let home = tempfile::tempdir().unwrap();
    let cfg = config(worker.port, home.path());
    fs::create_dir_all(&cfg.samples_dir).unwrap();
    fs::write(cfg.samples_dir.join("voice.md"), "Café on the platform.").unwrap();
    let mut engine = engine_with(cfg).await;
    engine.home = Some(home);
    settings(
        &engine,
        Some(json!({"texts":[{"path":"voice.md","on":true,"share":0.20}]})),
    )
    .await;
    let body = json!({"text": "Über die Brücke \t"});
    let preview: Value = client()
        .post(format!("http://127.0.0.1:{}/context", engine.port))
        .json(&body)
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(calls.lock().unwrap().is_empty());
    assert!(!engine.event_log().exists());
    assert!(preview.get("voice").is_none() && preview.get("voice_text").is_none());
    assert_eq!(preview["parts"][0]["path"], "voice.md");
    assert_eq!(preview["model"], "gemma-fixture");
    assert_eq!(preview["tokens"], Value::Null); // A borrowed default has no known tokenizer.
    let parts = preview["parts"].as_array().unwrap();
    let parts: Vec<_> = parts.iter().map(|p| p["text"].as_str().unwrap()).collect();
    assert_eq!(parts, ["Café", SEPARATOR, "Über die Brücke"]);
    assert_eq!(preview["chars"], parts.concat().chars().count());
    suggest(&engine, body).await;
    let calls = calls.lock().unwrap();
    assert_eq!(calls[0]["prompt"], parts.concat());
    for setting in [
        "max_tokens",
        "temperature",
        "stop",
        "stream",
        "logprobs",
        "top_logprobs",
    ] {
        assert_eq!(preview["settings"][setting], calls[0][setting], "{setting}");
    }
}

#[tokio::test]
async fn in_flight_offer_keeps_model_and_samples_during_update() {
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
    let cfg = config(worker.port, dir.path());
    let other = model_dir(&cfg.models_dir, "other");
    fs::create_dir_all(cfg.samples_dir.join("old")).unwrap();
    fs::write(cfg.samples_dir.join("old/style.md"), "old voice").unwrap();
    let mut engine = engine_with(cfg).await;
    engine.home = Some(dir);
    let engine = Arc::new(engine);
    settings(
        &engine,
        Some(json!({"texts":[{"path":"old/style.md","on":true}]})),
    )
    .await;
    let active = Arc::clone(&engine);
    let first = tokio::spawn(async move { suggest(&active, json!({"text": "First"})).await });
    let call = requests.recv().await.unwrap();
    assert_eq!(call["prompt"], format!("old voice{SEPARATOR}First"));
    assert!(call.get("model").is_none());
    settings(
        &engine,
        Some(json!({"model":"other","texts":[{"path":"old/style.md","on":false}]})),
    )
    .await;
    release.notify_one();
    assert_eq!(first.await.unwrap()["model"], "gemma-fixture");
    assert_eq!(
        suggest(&engine, json!({"text": "Next"})).await["model"],
        "other"
    );
    let call = requests.recv().await.unwrap();
    assert_eq!(call["prompt"], "Next");
    assert_eq!(call["model"], other);
    let events = engine.events();
    assert_eq!(events[0]["tier"], "fast");
    assert_eq!(events[0]["model"], "gemma-fixture");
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
            temperature: 0.,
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

#[tokio::test]
async fn delete_removes_only_a_scanned_text_and_forgets_its_choice() {
    let (worker, _) = worker(StatusCode::OK, GOOD).await;
    let home = tempfile::tempdir().unwrap();
    let cfg = config(worker.port, home.path());
    let samples = cfg.samples_dir.clone();
    fs::create_dir_all(samples.join("b")).unwrap();
    fs::write(samples.join("a.md"), "Kept a while.").unwrap();
    fs::write(samples.join("b/c.md"), "Stays.").unwrap();
    fs::write(home.path().join("outside.md"), "Not a text.").unwrap();
    let engine = engine_with(cfg).await;
    settings(
        &engine,
        Some(json!({"texts":[{"path":"a.md","on":true,"share":0.5}]})),
    )
    .await;
    for (body, status) in [
        (json!({"path":"missing.md"}), StatusCode::NOT_FOUND),
        (json!({"path":"../outside.md"}), StatusCode::NOT_FOUND),
        (json!({"path":"b"}), StatusCode::NOT_FOUND),
        (json!({"name":"a.md"}), StatusCode::BAD_REQUEST),
    ] {
        let reply = request(&engine, "texts/delete", reqwest::Method::POST, Some(body)).await;
        assert_eq!(reply.status(), status);
    }
    assert!(home.path().join("outside.md").exists());
    let view = post_json(&engine, "texts/delete", Some(json!({"path":"a.md"}))).await;
    assert!(!samples.join("a.md").exists() && samples.join("b/c.md").exists());
    let paths: Vec<_> = view["texts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["path"].as_str().unwrap())
        .collect();
    assert_eq!(paths, ["b/c.md"]);
    let saved = fs::read_to_string(home.path().join(".train-o-thought/settings.json")).unwrap();
    assert!(!saved.contains("a.md"), "{saved}");
    fs::write(samples.join("a.md"), "Back again.").unwrap();
    let back = post_json(&engine, "rescan", None).await;
    assert_eq!(back["texts"][0]["path"], "a.md");
    // Forgotten: a re-created file starts like any new text, off at full share.
    assert_eq!(back["texts"][0]["on"], false);
    assert_eq!(back["texts"][0]["share"], 1.0);
}

#[tokio::test]
async fn context_reports_the_selected_models_window() {
    let (worker, _) = worker(StatusCode::OK, GOOD).await;
    let home = tempfile::tempdir().unwrap();
    let cfg = config(worker.port, home.path());
    for (id, config) in [
        ("flat", json!({"max_position_embeddings": 4096})),
        (
            "nested",
            json!({"text_config": {"max_position_embeddings": 131072, "sliding_window": 512}}),
        ),
    ] {
        let dir = model_dir(&cfg.models_dir, id);
        fs::write(
            Path::new(&dir).with_file_name("config.json"),
            config.to_string(),
        )
        .unwrap();
    }
    let engine = engine_with(cfg).await;
    let window = async |engine: &Server| {
        post_json(engine, "context", Some(json!({"text": "A"}))).await["context_window"].clone()
    };
    assert_eq!(window(&engine).await, Value::Null); // A borrowed default has no config.
    settings(&engine, Some(json!({"model":"flat"}))).await;
    assert_eq!(window(&engine).await, 4096);
    settings(&engine, Some(json!({"model":"nested"}))).await;
    assert_eq!(window(&engine).await, 131072);
}

#[test]
fn cli_help_goes_to_stdout() {
    for (args, expected) in [
        (&[][..], "Usage: tot"),
        (&["--help"][..], "Commands:"),
        (
            &["texts", "update", "--help"][..],
            "Usage: tot texts update",
        ),
        (&["diffuse", "--help"][..], "START:END"),
    ] {
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_tot-engine"))
            .arg("agent")
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success());
        assert!(output.stderr.is_empty());
        assert!(String::from_utf8_lossy(&output.stdout).contains(expected));
    }
}

#[tokio::test]
async fn cli_through_authenticated_sidecar() {
    use std::os::unix::fs::PermissionsExt;
    const TOKEN: &str = "00000000000000000000000000000001";
    let (upstream, calls) = worker(StatusCode::OK, GOOD).await;
    let home = tempfile::tempdir().unwrap();
    let root = home.path();
    fs::create_dir(root.join("samples")).unwrap();
    let draft = root.join("samples/active.md");
    fs::write(&draft, "Synthetic private draft").unwrap();
    fs::hard_link(&draft, root.join("samples/alias.md")).unwrap();
    let mut cfg = diffuse_engine(root, 100);
    cfg.fast_url = Some(worker_url(upstream.port));
    let state = State::for_app(cfg, draft.clone()).unwrap();
    let server = Server::start(tot_engine::app_router(state.clone(), TOKEN)).await;
    let discovery = root.join("agent-session.json");
    fs::write(
        &discovery,
        json!({"port":server.port,"token":TOKEN}).to_string(),
    )
    .unwrap();
    fs::set_permissions(&discovery, fs::Permissions::from_mode(0o600)).unwrap();
    for (route, token) in [("settings", ""), ("settings", "wrong"), ("health", "wrong")] {
        let response = client()
            .get(format!("http://127.0.0.1:{}/{route}", server.port))
            .bearer_auth(token)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    }
    let launch = |args: &[&str]| {
        let mut command = tokio::process::Command::new(env!("CARGO_BIN_EXE_tot-engine"));
        command
            .env_clear()
            .env("TOT_HOME", root)
            .env("TOT_APP_SUPPORT_DIR", root)
            .env("TOT_MODELS_DIR", root.join("models"))
            .env("TOT_AGENT", "test-agent")
            .arg("agent")
            .args(args);
        async move {
            let output = command.output().await.unwrap();
            let result: Value = serde_json::from_slice(if output.status.success() {
                &output.stdout
            } else {
                &output.stderr
            })
            .unwrap();
            (output.status.success(), result)
        }
    };
    let ok = |(success, value): (bool, Value)| {
        assert!(success, "{value}");
        value
    };
    let denied = |(success, value): (bool, Value)| {
        assert!(!success, "{value}");
        value
    };
    let status = ok(launch(&["--json", "status"]).await);
    assert_eq!(status["app_running"], true);
    assert_eq!(status["engine_ready"], true);
    assert_eq!(status["selected_model"], "gemma-fixture");
    assert_eq!(status["settings"]["switches"]["agent_draft_read"], false);
    denied(launch(&["draft"]).await);
    denied(launch(&["context", "--file", draft.to_str().unwrap()]).await);
    denied(launch(&["texts", "read", "alias.md"]).await);
    denied(launch(&["texts", "update", "active.md", "--text", "bad", "--yes"]).await);
    denied(launch(&["texts", "delete", "note.md"]).await);
    denied(launch(&["prompt", "replace", "--yes", "--text", "{{draft}}"]).await);
    let old = ok(launch(&["prompt", "read"]).await)["text"]
        .as_str()
        .unwrap()
        .to_string();
    let backup = ok(launch(&[
        "prompt",
        "replace",
        "--yes",
        "--text",
        "{{voice}} cue: {{draft}}",
    ])
    .await);
    assert_eq!(
        fs::read_to_string(backup["backup"].as_str().unwrap()).unwrap(),
        old
    );
    ok(launch(&[
        "texts",
        "add",
        "note.md",
        "--text",
        "Rivière north",
        "--as",
        "pi",
    ])
    .await);
    denied(launch(&["texts", "add", "note.md", "--text", "no overwrite"]).await);
    ok(launch(&[
        "texts",
        "update",
        "note.md",
        "--text",
        "River south",
        "--yes",
    ])
    .await);
    assert_eq!(
        ok(launch(&["texts", "read", "note.md"]).await)["text"],
        "River south"
    );
    ok(launch(&["texts", "switch", "note.md", "on"]).await);
    ok(launch(&["texts", "share", "note.md", "0.7"]).await);
    let listing = ok(launch(&["texts", "list"]).await);
    assert_eq!(listing["texts"].as_array().unwrap().len(), 1);
    assert_eq!(listing["texts"][0]["on"], true);
    assert_eq!(listing["texts"][0]["share"], 0.7);
    ok(launch(&[
        "settings",
        "update",
        "--temperature",
        "0.2",
        "--tokens",
        "8",
    ])
    .await);
    assert_eq!(ok(launch(&["settings", "get"]).await)["temperature"], 0.2);
    let context = ok(launch(&["context", "--text", "Rain falls", "--tokens", "4"]).await);
    assert_eq!(context["prompt"], "River cue: Rain falls");
    assert_eq!(context["settings"]["max_tokens"], 4);
    let offer = ok(launch(&[
        "suggest",
        "--text",
        "Rain falls",
        "--temperature",
        "0.6",
        "--tokens",
        "4",
    ])
    .await);
    assert_eq!(offer["model"], "gemma-fixture");
    assert_eq!(
        calls.lock().unwrap().last().unwrap()["prompt"],
        context["prompt"]
    );
    assert_eq!(calls.lock().unwrap().last().unwrap()["temperature"], 0.6);
    assert_eq!(ok(launch(&["settings", "get"]).await)["tokens"], 8);

    // Match the saved app settings, enabled voice and template through both
    // entry points. The fixture returns a truncated last word, so this also
    // checks that both paths apply the same shaping.
    let app: Value = client()
        .post(format!("http://127.0.0.1:{}/suggest", server.port))
        .bearer_auth(TOKEN)
        .json(&json!({"text":"Rain falls"}))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    let cli = ok(launch(&[
        "suggest",
        "--text",
        "Rain falls",
        "--temperature",
        "0.2",
        "--tokens",
        "8",
        "--json",
    ])
    .await);
    assert_eq!(app["suggestion"], " am frühen Morgen");
    assert_eq!(cli["suggestion"], app["suggestion"]);
    {
        let calls = calls.lock().unwrap();
        assert_eq!(calls[calls.len() - 2], calls[calls.len() - 1]);
    }
    denied(launch(&["suggest", "--unknown"]).await);
    denied(launch(&["suggest", "--text", "x", "--file", "x.md"]).await);

    denied(
        launch(&[
            "words",
            "alternatives",
            "--text",
            "The river",
            "--word",
            "river",
        ])
        .await,
    );
    denied(launch(&["words", "surprise", "--text", "The river"]).await);
    denied(launch(&["evaluate", "--variant", "a.md", "--variant", "b.md"]).await);
    let file = root.join("test.md");
    fs::write(&file, "ébc.").unwrap();
    let file = file.to_str().unwrap();
    denied(launch(&["diffuse", "--file", file, "--span", "1:3", "--apply", "0"]).await);
    let rewritten = ok(launch(&[
        "diffuse", "--file", file, "--span", "1:3", "--apply", "0", "--yes", "--states",
    ])
    .await);
    assert_eq!(rewritten["states"].as_array().unwrap().len(), 2);
    assert_eq!(rewritten["applied"], 0);
    assert_eq!(fs::read_to_string(file).unwrap(), "é a b.");
    let prefs = root.join(".train-o-thought/app.json");
    fs::write(&prefs, "{\"agent_draft_read\":true}").unwrap();
    assert_eq!(
        ok(launch(&["draft"]).await)["text"],
        "Synthetic private draft"
    );
    denied(launch(&["context", "--file", draft.to_str().unwrap()]).await);
    fs::write(&prefs, "{\"agent_draft_read\":false}").unwrap();
    denied(launch(&["draft"]).await);
    let rows = fs::read_to_string(root.join(".train-o-thought/events.jsonl")).unwrap();
    let events = rows
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .collect::<Vec<_>>();
    let row = |tool: &str| events.iter().find(|row| row["tool"] == tool).unwrap();
    assert_eq!(row("texts_add")["agent"], "pi");
    assert_eq!(row("texts_add")["change"]["range"], json!([0, 0]));
    assert_eq!(row("texts_add")["change"]["inserted_range"], json!([0, 13]));
    assert_eq!(row("texts_update")["agent"], "test-agent");
    assert_eq!(row("texts_update")["change"]["replaced"], "Rivière north");
    assert_eq!(row("prompt_replace")["change"]["replaced"], old);
    assert_eq!(row("diffuse_apply")["change"]["range"], json!([1, 3]));
    assert_eq!(
        row("diffuse_apply")["change"]["inserted_range"],
        json!([1, 5])
    );
    assert_eq!(row("diffuse_apply")["change"]["replaced"], "bc");
    assert!(events.iter().all(|row| row["ts"].as_f64().unwrap() > 0.));
    assert!(!rows.contains("Synthetic private draft"));
    state.shutdown_words().await;
    drop(server);
    fs::remove_file(discovery).unwrap();
    assert_eq!(ok(launch(&["status"]).await)["app_running"], false);
    assert_eq!(
        ok(launch(&["texts", "read", "note.md"]).await)["text"],
        "River south"
    );
    denied(launch(&["suggest", "--text", "Rain falls"]).await);
}

fn diffuse_engine(dir: &Path, idle_ms: u64) -> Config {
    let mut config = config(9, dir);
    config.diffuse = Some(DiffuseConfig::fixture(
        "/bin/sh".into(),
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/diffuse-child.sh"),
        dir.join("diffuse.log"),
        std::time::Duration::from_millis(idle_ms),
    ));
    config
}

async fn diffuse_lines(port: u16, span: &str) -> (StatusCode, Vec<Value>) {
    let mut r = client()
        .post(format!("http://127.0.0.1:{port}/diffuse"))
        .json(&json!({"before": "x", "span": span, "after": "y"}))
        .send()
        .await
        .unwrap();
    let status = r.status();
    let mut body = Vec::new();
    while let Some(chunk) = r.chunk().await.unwrap() {
        body.extend_from_slice(&chunk);
    }
    let lines = String::from_utf8(body)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    (status, lines)
}

fn diffuse_log(dir: &Path) -> Vec<String> {
    fs::read_to_string(dir.join("diffuse.log"))
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

#[tokio::test]
async fn diffuse_without_weights_says_not_available() {
    let engine = engine(9).await;
    let (status, lines) = diffuse_lines(engine.port, "a whole sentence").await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(
        lines,
        [json!({"available": false, "error": "diffusion not available"})]
    );
}

#[tokio::test]
async fn diffuse_streams_states_starts_lazily_and_reuses_the_worker() {
    let home = tempfile::tempdir().unwrap();
    let engine = engine_with(diffuse_engine(home.path(), 60_000)).await;
    assert!(diffuse_log(home.path()).is_empty(), "never at startup");
    let (status, lines) = diffuse_lines(engine.port, "a b").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        lines,
        [
            json!({"alts":1,"tokens":2,"steps":2}),
            json!({"alt":0,"step":1,"state":[1," b"]}),
            json!({"alt":0,"step":2,"state":[" a b"]}),
            json!({"alt":0,"text":" a b","keep":true}),
            json!({"done":true,"model":"dream-fixture","ms":1}),
        ]
    );
    let (_, again) = diffuse_lines(engine.port, "a b").await;
    assert_eq!(again.len(), 5);
    let log = diffuse_log(home.path());
    assert_eq!(log.iter().filter(|l| *l == "start").count(), 1, "{log:?}");
    assert_eq!(
        serde_json::from_str::<Value>(&log[1]).unwrap(),
        json!({"op":"rewrite","before":"x","span":"a b","after":"y"})
    );
    let (status, lines) = diffuse_lines(engine.port, " ").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(lines[0]["available"], false);
}

#[tokio::test]
async fn a_closed_client_cancels_the_run_and_the_next_request_proceeds() {
    let home = tempfile::tempdir().unwrap();
    let engine = engine_with(diffuse_engine(home.path(), 60_000)).await;
    let mut r = client()
        .post(format!("http://127.0.0.1:{}/diffuse", engine.port))
        .json(&json!({"before": "x", "span": "slow one", "after": "y"}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::OK);
    let first = r.chunk().await.unwrap().unwrap();
    assert!(String::from_utf8_lossy(&first).starts_with("{\"alts\""));
    drop(r);
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
    while !diffuse_log(home.path())
        .iter()
        .any(|l| l.contains("cancel"))
    {
        assert!(tokio::time::Instant::now() < deadline, "no cancel line");
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    let (status, lines) = diffuse_lines(engine.port, "a b").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(lines.last().unwrap()["done"], true);
    assert_eq!(
        diffuse_log(home.path())
            .iter()
            .filter(|l| *l == "start")
            .count(),
        1
    );
}

#[tokio::test]
async fn a_bad_frame_retires_the_worker_and_idle_reaps_it() {
    let home = tempfile::tempdir().unwrap();
    let engine = engine_with(diffuse_engine(home.path(), 150)).await;
    let (status, lines) = diffuse_lines(engine.port, "broken frame").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(lines, [json!({"done":true,"error":"diffusion failed"})]);
    let (_, lines) = diffuse_lines(engine.port, "a b").await;
    assert_eq!(lines.len(), 5);
    tokio::time::sleep(std::time::Duration::from_millis(600)).await;
    let (_, lines) = diffuse_lines(engine.port, "a b").await;
    assert_eq!(lines.len(), 5);
    // broken frame, a fresh start, and one more after the idle reap
    assert_eq!(
        diffuse_log(home.path())
            .iter()
            .filter(|l| *l == "start")
            .count(),
        3
    );
}

#[tokio::test]
async fn a_worker_that_cannot_start_ends_the_stream_with_an_error() {
    let home = tempfile::tempdir().unwrap();
    let mut config = config(9, home.path());
    config.diffuse = Some(DiffuseConfig::fixture(
        "/bin/sh".into(),
        home.path().join("missing-worker.sh"),
        home.path().into(),
        std::time::Duration::from_secs(60),
    ));
    let engine = engine_with(config).await;
    let (status, lines) = diffuse_lines(engine.port, "a b c").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(lines, [json!({"done":true,"error":"diffusion failed"})]);
}
