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
        if model.prepare.as_deref() == Some("nano") {
            assert!(
                model
                    .native_unavailable
                    .as_ref()
                    .is_some_and(|reason| !reason.is_empty())
            );
        }
        if model.format == Format::Gguf {
            assert!(model.prepare.is_none());
            assert!(
                model
                    .notice
                    .as_ref()
                    .is_some_and(|notice| !notice.is_empty())
            );
            assert!(names.iter().any(|name| *name == "LICENSE"));
            assert!(!names.iter().any(|name| *name == "ARTIFACT-NOTICE.txt"));
            assert_eq!(
                names.iter().filter(|name| name.ends_with(".gguf")).count(),
                1
            );
            assert!(model.gguf_file().unwrap().size > 4);
        }
    }
}

static FIXTURE: std::sync::LazyLock<Model> = std::sync::LazyLock::new(|| {
    serde_json::from_value(json!({
        "id":"gemma-4-E4B-4bit", "kind":"completion", "size":8, "license":"fixture", "license_url":"https://example.test/license", "redistributable":true,
        "sources":[{"repo":"test/model","revision":"fixture","files":[
            {"name":"config.json","size":2,"sha256":"44136fa355b3678a1146ad16f7e8649e94fb4fc21fe77e8310c060f61caaff8a"},
            {"name":"model.safetensors","size":6,"sha256":"bef57ec7f53a6d40beb640a780a639c83bc29ac8a9816f1fc6c5c6dcd93c4721"}
        ]}]
    })).unwrap()
});

#[tokio::test]
async fn http_transfer_resumes_checksums_and_deletes() {
    let calls = Arc::new(AtomicUsize::new(0));
    let count = calls.clone();
    let (hub, server) = serve(
        Router::new()
            .route(
                "/test/model/resolve/fixture/config.json",
                get(|| async { "{}" }),
            )
            .route(
                "/test/model/resolve/fixture/model.safetensors",
                get(move |headers: HeaderMap| {
                    let n = count.fetch_add(1, Ordering::SeqCst);
                    async move {
                        match n {
                            0 => {
                                assert!(headers.get(header::RANGE).is_none());
                                (StatusCode::OK, "abc").into_response()
                            }
                            1 => {
                                assert_eq!(headers[header::RANGE], "bytes=3-");
                                (
                                    StatusCode::PARTIAL_CONTENT,
                                    [(header::CONTENT_RANGE, "bytes 3-5/6")],
                                    "XYZ",
                                )
                                    .into_response()
                            }
                            2 => {
                                assert!(headers.get(header::RANGE).is_none());
                                (StatusCode::OK, "abcdef").into_response()
                            }
                            _ => panic!("unexpected HTTP retry"),
                        }
                    }
                }),
            ),
    )
    .await;
    let temp = tempfile::tempdir().unwrap();
    let mut state = State::new(fixture_config(temp.path())).unwrap();
    Arc::get_mut(&mut state.0)
        .unwrap()
        .models
        .registry_mut()
        .transfers
        .hub = hub;
    let registry = state.0.models.registry();
    let id = &FIXTURE.id;
    let stage = registry
        .root
        .join(".downloads")
        .join(id)
        .join("model.safetensors");
    let fixture = Router::new()
        .route(
            "/fixture",
            axum::routing::post(|ExtractState(state): ExtractState<State>| async move {
                start(state, &FIXTURE)
            }),
        )
        .with_state(state.clone());
    let (url, engine) = serve(router(state.clone()).merge(fixture)).await;
    let client = Client::new();
    let transfer = || async {
        let res = client
            .post(url.join("fixture").unwrap())
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        res.text()
            .await
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str::<Value>(l).unwrap())
            .collect::<Vec<_>>()
    };
    let frames = transfer().await;
    assert!(
        frames.last().unwrap()["error"]
            .as_str()
            .unwrap()
            .contains("interrupted")
    );
    assert_eq!(fs::read(&stage).await.unwrap(), b"abc");
    assert!(registry.completion(id).is_none());
    let frames = transfer().await;
    assert!(
        frames.last().unwrap()["error"]
            .as_str()
            .unwrap()
            .contains("SHA-256 mismatch")
    );
    assert!(!stage.exists());
    assert!(registry.completion(id).is_none());
    let frames = transfer().await;
    assert_eq!(*frames.first().unwrap(), json!({"bytes":0,"total":8}));
    assert_eq!(
        *frames.last().unwrap(),
        json!({"done":true,"bytes":8,"total":8})
    );
    let path = registry.local(id).unwrap();
    assert_eq!(
        fs::read(path.join("model.safetensors")).await.unwrap(),
        b"abcdef"
    );
    let list = || async {
        let rows = client
            .get(url.join("models").unwrap())
            .send()
            .await
            .unwrap()
            .json::<Vec<Value>>()
            .await
            .unwrap();
        rows.into_iter().find(|row| row["id"] == *id).unwrap()
    };
    assert_eq!(list().await["installed"], true);
    let settings = || async {
        client
            .post(url.join("settings").unwrap())
            .json(&json!({"model":id}))
            .send()
            .await
            .unwrap()
    };
    assert_eq!(settings().await.status(), StatusCode::OK);
    let delete = client
        .post(url.join("models/delete").unwrap())
        .json(&json!({"id":id}))
        .send()
        .await
        .unwrap();
    assert_eq!(delete.status(), StatusCode::OK);
    assert!(!path.exists());
    assert_eq!(list().await["installed"], false);
    let missing = settings().await;
    assert_eq!(missing.status(), StatusCode::CONFLICT);
    assert_eq!(
        missing.json::<Value>().await.unwrap()["error"],
        format!("{id} not installed")
    );
    let missing = client
        .post(url.join("suggest").unwrap())
        .json(&json!({"text":"Rain falls"}))
        .send()
        .await
        .unwrap();
    assert_eq!(missing.status(), StatusCode::CONFLICT);
    assert_eq!(calls.load(Ordering::SeqCst), 3);
    engine.abort();
    server.abort();
}

fn fixture_config(dir: &Path) -> Config {
    Config {
        listen: "127.0.0.1:0".parse().unwrap(),
        fast_url: "http://127.0.0.1:9/v1/completions".parse().unwrap(),
        managed_fast: None,
        fast_model: "gemma-4-E2B-4bit".into(),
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
    serde_json::from_value(json!([{
        "id":"gemma-fixture-Q4_K_M", "kind":"completion", "format":"gguf", "size":20,
        "license":"fixture", "license_url":"https://example.test/license", "redistributable":true,
        "notice":"GGUF fixture attribution.",
        "sources":[{"repo":"test/gguf","revision":"fixture","files":[
            {"name":"LICENSE","size":14,"sha256":"4ce99dd032b384a65ef7848719dac1c12563e640aa3e4f0656a4771ffb8ef2df"},
            {"name":"model.gguf","size":6,"sha256":"0786b7d4d03e3d17c982465d360cea951a5ac0c0f24a0ecd37cb4e7b4a5bf283"}
        ]}]
    }])).unwrap()
});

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
    assert!(!registry.known_completion(id));
    assert!(registry.completion(id).is_none() && registry.words(id).is_none());
    assert!(registry.entries().iter().all(|entry| entry.id != *id));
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
    assert_eq!(transfer().await, done);
    assert_eq!(registry.gguf_path(id).as_ref(), Some(&file));
    assert_eq!(calls.load(Ordering::SeqCst), 4);
    assert_eq!(delete().await, StatusCode::OK);
    engine.abort();
    server.abort();
}
