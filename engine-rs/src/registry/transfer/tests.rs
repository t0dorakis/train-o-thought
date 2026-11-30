use super::*;
use crate::{Config, router};
use axum::{Router, http::HeaderMap, routing::get};
use std::sync::atomic::{AtomicUsize, Ordering};

async fn serve(router: Router) -> (Url, tokio::task::JoinHandle<()>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
    (
        url,
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() }),
    )
}

#[test]
fn catalog_has_pinned_sources_and_consistent_totals() {
    let mut ids = std::collections::HashSet::new();
    for model in super::super::CATALOG.iter() {
        assert!(ids.insert(&model.id));
        assert!(!model.sources.is_empty() && !model.license.is_empty());
        assert!(model.license_url.starts_with("https://"));
        let mut names = std::collections::HashSet::new();
        let mut size = 0;
        for source in &model.sources {
            assert_eq!(source.revision.len(), 40);
            assert!(source.revision.bytes().all(|b| b.is_ascii_hexdigit()));
            let (owner, repo) = source.repo.split_once('/').unwrap();
            assert!(!owner.is_empty() && !repo.is_empty() && !repo.contains('/'));
            for file in &source.files {
                assert!(names.insert(&file.name));
                assert!(!file.name.contains(['/', '\\', '?', '#']) && !file.name.starts_with('.'));
                assert_eq!(file.sha256.len(), 64);
                assert!(file.sha256.bytes().all(|b| b.is_ascii_hexdigit()));
                size += file.size;
            }
        }
        assert_eq!(model.size, size);
        assert!(!model.notice.is_empty());
        assert!(names.iter().any(|name| *name == "LICENSE"));
        assert!(!names.iter().any(|name| *name == "ARTIFACT-NOTICE.txt"));
        assert_eq!(
            names.iter().filter(|name| name.ends_with(".gguf")).count(),
            1
        );
        assert!(model.gguf_file().unwrap().size > 4);
    }
}

fn fixture_config(dir: &Path) -> Config {
    Config {
        listen: "127.0.0.1:0".parse().unwrap(),
        fast_url: None,
        managed_fast: None,
        fast_model: "gemma-4-E2B-Q4_K_M".into(),
        fast_model_dir: None,
        words: None,
        diffuse: None,
        event_log: dir.join("events"),
        home: dir.join("home"),
        models_dir: dir.join("models"),
        samples_dir: dir.join("samples"),
    }
}

static GGUF: std::sync::LazyLock<Vec<Model>> = std::sync::LazyLock::new(|| {
    serde_json::from_value(json!([fixture_model("gemma-fixture-Q4_K_M")])).unwrap()
});

fn fixture_model(id: &str) -> Value {
    json!({
        "id":id, "kind":"completion", "format":"gguf", "size":20,
        "license":"fixture", "license_url":"https://example.test/license", "redistributable":true,
        "notice":"GGUF fixture attribution.",
        "sources":[{"repo":"test/gguf","revision":"fixture","files":[
            {"name":"LICENSE","size":14,"sha256":"4ce99dd032b384a65ef7848719dac1c12563e640aa3e4f0656a4771ffb8ef2df"},
            {"name":"model.gguf","size":6,"sha256":"0786b7d4d03e3d17c982465d360cea951a5ac0c0f24a0ecd37cb4e7b4a5bf283"}
        ]}]
    })
}

#[test]
fn word_artifact_uses_the_pinned_completion_file_and_not_the_borrowed_endpoint() {
    let temp = tempfile::tempdir().unwrap();
    let mut config = fixture_config(temp.path());
    config.fast_url = Some("http://127.0.0.1:1".parse().unwrap());
    let registry = Registry::new(&config).unwrap();
    let base = &config.fast_model;
    let words = super::super::WORDS;
    assert!(registry.completion(base).is_some());
    assert!(registry.words(words).is_none());
    let model = registry.download_model(registry.model(words).unwrap());
    assert_eq!(model.id, *base);
    let dir = registry.directory(base).unwrap();
    std::fs::create_dir_all(&dir).unwrap();
    let gguf = model.gguf_file().unwrap();
    std::fs::File::create(dir.join(&gguf.name))
        .unwrap()
        .set_len(gguf.size)
        .unwrap();
    assert_eq!(registry.words(words), registry.gguf_path(base));
    let row = registry
        .entries()
        .into_iter()
        .find(|entry| entry.id == words)
        .unwrap();
    assert!(row.installed && !row.removable);
    assert_eq!(row.download_id, *base);
}

#[tokio::test]
async fn transfers_survive_disconnect_queue_and_cancel_explicitly() {
    let started = Arc::new(Notify::new());
    let release = Arc::new(Notify::new());
    let (hub, server) = serve(
        Router::new()
            .route(
                "/test/gguf/resolve/fixture/LICENSE",
                get({
                    let (started, release) = (started.clone(), release.clone());
                    move || {
                        let (started, release) = (started.clone(), release.clone());
                        async move {
                            started.notify_one();
                            release.notified().await;
                            "fixture notice"
                        }
                    }
                }),
            )
            .route(
                "/test/gguf/resolve/fixture/model.gguf",
                get(|| async { "GGUFab" }),
            ),
    )
    .await;
    let temp = tempfile::tempdir().unwrap();
    let mut state = State::new(fixture_config(temp.path())).unwrap();
    let registry = Arc::get_mut(&mut state.0).unwrap().models.registry_mut();
    let rows: Vec<Model> = ["one", "two", "three"]
        .into_iter()
        .map(|id| serde_json::from_value(fixture_model(id)).unwrap())
        .collect();
    registry.catalog = Box::leak(rows.into_boxed_slice());
    registry.transfers.hub = hub;
    let registry = state.0.models.registry();
    let (url, engine) = serve(router(state.clone())).await;
    let client = Client::new();
    let post = |route: &str, id: &str| {
        client
            .post(url.join(route).unwrap())
            .json(&json!({"id":id}))
            .timeout(Duration::from_secs(5))
    };
    let first = post("models/download", "one").send().await.unwrap();
    tokio::time::timeout(Duration::from_secs(2), started.notified())
        .await
        .unwrap();
    drop(first);
    let two = post("models/download", "two").send().await.unwrap();
    let mut three = post("models/download", "three").send().await.unwrap();
    assert_eq!(
        three.chunk().await.unwrap().unwrap().as_ref(),
        b"{\"queued\":true,\"total\":20}\n"
    );
    assert_eq!(registry.transfers.status("two"), (true, None));
    assert_eq!(registry.transfers.status("three"), (true, None));
    post("models/cancel", "two")
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    assert!(two.text().await.unwrap().contains("\"cancelled\":true"));
    assert!(!registry.root.join("two").exists());
    release.notify_one();
    tokio::time::timeout(Duration::from_secs(2), started.notified())
        .await
        .unwrap();
    assert!(registry.gguf_path("one").is_some());
    assert_eq!(registry.transfers.status("three"), (false, Some(0)));
    post("models/cancel", "three")
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    assert!(three.text().await.unwrap().contains("\"cancelled\":true"));
    assert!(!registry.root.join("three").exists());
    assert_eq!(registry.transfers.status("three"), (false, None));
    engine.abort();
    server.abort();
}

#[tokio::test]
async fn gguf_http_download_resume_verify_remove_and_reinstall() {
    let calls = Arc::new(AtomicUsize::new(0));
    let count = calls.clone();
    let (hub, server) = serve(
        Router::new()
            .route(
                "/test/gguf/resolve/fixture/LICENSE",
                get(|| async { "fixture notice" }),
            )
            .route(
                "/test/gguf/resolve/fixture/model.gguf",
                get(move |headers: HeaderMap| {
                    let n = count.fetch_add(1, Ordering::SeqCst);
                    async move {
                        if n == 1 {
                            assert_eq!(headers[header::RANGE], "bytes=4-");
                            return (
                                StatusCode::PARTIAL_CONTENT,
                                [(header::CONTENT_RANGE, "bytes 4-5/6")],
                                "XX",
                            )
                                .into_response();
                        }
                        assert!(headers.get(header::RANGE).is_none());
                        match n {
                            0 => "GGUF".into_response(),
                            2 | 3 => "GGUFab".into_response(),
                            _ => panic!("unexpected download"),
                        }
                    }
                }),
            ),
    )
    .await;
    let temp = tempfile::tempdir().unwrap();
    let mut state = State::new(fixture_config(temp.path())).unwrap();
    let registry = Arc::get_mut(&mut state.0).unwrap().models.registry_mut();
    registry.catalog = &GGUF;
    registry.transfers.hub = hub;
    let registry = state.0.models.registry();
    let id = &GGUF[0].id;
    let dir = registry.root.join(id);
    let staged = registry.root.join(".downloads").join(id).join("model.gguf");
    let (url, engine) = serve(router(state.clone())).await;
    let client = Client::new();
    let transfer = || async {
        let response = client
            .post(url.join("models/download").unwrap())
            .json(&json!({"id":id}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let frames: Vec<Value> = response
            .text()
            .await
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(frames[0], json!({"bytes":0,"total":20}));
        assert!(frames.iter().all(|frame| frame.get("preparing").is_none()));
        frames.last().unwrap().clone()
    };
    assert!(!dir.exists());
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    assert!(
        transfer().await["error"]
            .as_str()
            .unwrap()
            .contains("interrupted")
    );
    assert_eq!(fs::read(&staged).await.unwrap(), b"GGUF");
    assert!(!dir.exists());
    assert!(
        transfer().await["error"]
            .as_str()
            .unwrap()
            .contains("SHA-256 mismatch")
    );
    assert!(!staged.exists() && !dir.exists());
    let done = json!({"done":true,"bytes":20,"total":20});
    assert_eq!(transfer().await, done);
    let file = dir.canonicalize().unwrap().join("model.gguf");
    assert_eq!(registry.gguf_path(id).as_ref(), Some(&file));
    assert_eq!(fs::read(&file).await.unwrap(), b"GGUFab");
    assert_eq!(
        fs::read(dir.join("LICENSE")).await.unwrap(),
        b"fixture notice"
    );
    assert_eq!(
        fs::read(dir.join("ARTIFACT-NOTICE.txt")).await.unwrap(),
        b"GGUF fixture attribution."
    );
    assert!(!staged.exists());
    assert!(registry.known_completion(id));
    assert!(registry.completion(id).is_some());
    let row = registry
        .entries()
        .into_iter()
        .find(|entry| entry.id == *id)
        .unwrap();
    assert!(row.installed && row.removable);
    assert_eq!(registry.words(id).as_ref(), Some(&file));
    assert_eq!(
        client
            .post(url.join("settings").unwrap())
            .json(&json!({"model":id}))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    assert_eq!(transfer().await, done); // Already published; never overwrite in place.
    assert_eq!(calls.load(Ordering::SeqCst), 3);
    let delete = || async {
        client
            .post(url.join("models/delete").unwrap())
            .json(&json!({"id":id}))
            .send()
            .await
            .unwrap()
            .status()
    };
    let worker = registry.workers.read().await;
    assert_eq!(delete().await, StatusCode::CONFLICT);
    drop(worker);
    assert_eq!(delete().await, StatusCode::OK);
    assert!(!dir.exists() && registry.gguf_path(id).is_none());
    for (route, body) in [
        ("settings", json!({"model":id})),
        ("suggest", json!({"text":"Rain falls"})),
    ] {
        let response = client
            .post(url.join(route).unwrap())
            .json(&body)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::CONFLICT);
        assert_eq!(
            response.json::<Value>().await.unwrap()["error"],
            format!("{id} not installed")
        );
    }
    assert_eq!(transfer().await, done);
    assert_eq!(registry.gguf_path(id).as_ref(), Some(&file));
    assert_eq!(calls.load(Ordering::SeqCst), 4);
    assert_eq!(delete().await, StatusCode::OK);
    engine.abort();
    server.abort();
}
