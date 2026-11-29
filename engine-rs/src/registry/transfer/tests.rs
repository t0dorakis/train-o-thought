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
    let config = Config {
        listen: "127.0.0.1:0".parse().unwrap(),
        fast_url: "http://127.0.0.1:9/v1/completions".parse().unwrap(),
        managed_fast: None,
        fast_model: "gemma-4-E2B-4bit".into(),
        fast_model_dir: None,
        words: None,
        diffuse: None,
        event_log: temp.path().join("events"),
        home: temp.path().join("home"),
        models_dir: temp.path().join("models"),
        samples_dir: temp.path().join("samples"),
    };
    let mut state = State::new(config).unwrap();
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
