use super::*;
use crate::{Config, router};
use serde_json::{Value, json};

fn fixture() -> Inkling {
    let mut worker = Inkling::new(Path::new("python3"), Path::new("unused-model-path"));
    let launch = Arc::get_mut(&mut worker.command).unwrap();
    launch.script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/inkling_stdio.py");
    worker
}

#[tokio::test]
async fn exact_continuations_use_tier_budgets_and_keep_raw_output_unshaped() {
    let worker = fixture();
    assert_eq!(
        worker.generate("reuse".into(), 48, 0.0).await.unwrap(),
        ("raw\ncontinued<|end_message|>ignored".into(), 3)
    );
    let pid = worker.session.lock().await.as_ref().unwrap().child.id();
    let long = format!("{} Am Morgen \t", "ä".repeat(6001));
    assert_eq!(
        worker
            .suggest("Äpfel.\n\n* * *\n\nÜberall.", &long, true)
            .await
            .as_deref(),
        Some("kam Licht. Dann Regen!")
    );
    assert_eq!(
        worker.suggest("", "Am Morgen", false).await.as_deref(),
        Some(" ging es")
    );
    assert_eq!(
        worker.session.lock().await.as_ref().unwrap().child.id(),
        pid
    );
    worker.shutdown().await;
    assert!(worker.session.lock().await.is_none());
}

#[tokio::test]
async fn valid_error_keeps_framing_but_bad_frame_eof_and_timeout_retire_the_child() {
    let mut worker = fixture();
    Arc::get_mut(&mut worker.command)
        .unwrap()
        .generation_timeout = Duration::from_secs(1);
    assert!(worker.generate("error".into(), 48, 0.0).await.is_none());
    assert!(worker.session.lock().await.is_some());
    for failure in ["invalid", "oversize", "eof", "hang"] {
        assert!(
            worker.generate(failure.into(), 48, 0.0).await.is_none(),
            "{failure}"
        );
        assert!(worker.session.lock().await.is_none(), "{failure}");
        assert!(
            worker.generate("reuse".into(), 48, 0.0).await.is_some(),
            "{failure}"
        );
    }
    worker.shutdown().await;
}

#[tokio::test]
async fn cancellation_does_not_release_lane_or_leave_stale_reply() {
    let mut worker = fixture();
    Arc::get_mut(&mut worker.command)
        .unwrap()
        .generation_timeout = Duration::from_secs(1);
    let request = worker.generate("hang".into(), 48, 0.0);
    assert!(timeout(Duration::from_millis(10), request).await.is_err());
    assert!(worker.generate("reuse".into(), 48, 0.0).await.is_none());
    // Shutdown waits for the detached transaction to retire the worker.
    worker.shutdown().await;
    assert!(worker.generate("reuse".into(), 48, 0.0).await.is_some());
    worker.shutdown().await;
}

#[tokio::test]
async fn http_slow_and_metaphors_route_to_inkling_and_disabled_metaphors_are_empty() {
    for enabled in [true, false] {
        let home = tempfile::tempdir().unwrap();
        // Keep this fixture entirely independent of the live engine and its settings.
        let closed = tokio::net::TcpSocket::new_v4().unwrap();
        closed.bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let config = Config {
            listen: "127.0.0.1:0".parse().unwrap(),
            fast_url: format!("http://{}/v1/completions", closed.local_addr().unwrap())
                .parse()
                .unwrap(),
            fast_model: "base-fixture".into(),
            fast_model_dir: None,
            managed_fast: None,
            words: None,
            event_log: home.path().join("events.jsonl"),
            slow_model_dir: enabled.then(|| home.path().join("unused-model-path")),
            inkling_python: "python3".into(),
            models_dir: home.path().join("models"),
            samples_dir: home.path().join("samples"),
            sample_chars: 12000,
            voice: None,
        };
        let mut state = State::new(config).unwrap();
        Arc::get_mut(&mut state.0).unwrap().inkling = enabled.then(fixture);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let app = router(state.clone());
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let post =
            |path: &str, body: Value| client.post(format!("{url}/{path}")).json(&body).send();
        if enabled {
            let offer = post("suggest", json!({"text": "Am Morgen", "tier": "slow"}))
                .await
                .unwrap()
                .error_for_status()
                .unwrap()
                .json::<Value>()
                .await
                .unwrap();
            assert_eq!(offer["suggestion"], " kam Licht. Dann Regen!");
            assert_eq!(offer["model"], MODEL_ID);
            assert!(offer["ms"].is_u64());
            assert!(uuid::Uuid::parse_str(offer["id"].as_str().unwrap()).is_ok());
        }
        let response = post("metaphors", json!({"before": "Es war schön.\nDann. ein ", "word": "Fluss", "after": " aus Licht! Noch mehr."}))
            .await.unwrap().error_for_status().unwrap().json::<Value>().await.unwrap();
        if enabled {
            assert_eq!(
                response["metaphors"],
                json!(["erste Flamme", "die Brücke", "Lichtpfad"])
            );
            assert_eq!(response["model"], MODEL_ID);
            assert!(response["ms"].is_u64());
        } else {
            assert_eq!(response, json!({"metaphors": [], "model": "", "ms": 0}));
        }
        server.abort();
        state.shutdown_inkling().await;
    }
}
