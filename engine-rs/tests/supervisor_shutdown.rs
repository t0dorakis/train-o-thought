use axum::{Router, http::StatusCode};
use std::{
    env, fs,
    net::{Ipv4Addr, TcpListener},
    os::unix::fs::PermissionsExt,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, BufReader},
    process::Command,
    time::{sleep, timeout},
};

fn fixture_path() -> std::ffi::OsString {
    // The fake MLX executable uses /usr/bin/env python3. Do not inherit other settings.
    env::var_os("PATH").unwrap_or_else(|| "/usr/bin:/bin".into())
}

#[tokio::test]
async fn cli_fixture_ignores_hostile_parent_environment() {
    let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .await
        .unwrap();
    let upstream = format!("http://{}/v1/completions", listener.local_addr().unwrap());
    let requests = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&requests);
    let trap = Router::new().fallback(move || async move {
        count.fetch_add(1, Ordering::Relaxed);
        StatusCode::SERVICE_UNAVAILABLE
    });
    let server = tokio::spawn(async move { axum::serve(listener, trap).await.unwrap() });

    // Re-run the actual CLI fixture in a hostile parent without mutating this
    // process's environment while other Cargo tests may be running.
    let output = Command::new(env::current_exe().unwrap())
        .args([
            "--exact",
            "ctrl_c_reaps_managed_child_during_cold_generation",
            "--nocapture",
        ])
        .env_clear()
        .env("PATH", fixture_path())
        .env("TOT_ENGINE_PORT", "not-a-number")
        .env("TOT_FAST_URL", upstream)
        .kill_on_drop(true)
        .output()
        .await
        .unwrap();

    server.abort();
    let hits = requests.load(Ordering::Relaxed);
    assert_eq!(hits, 0, "fixture contacted the fake production upstream");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && stdout.contains("1 passed"),
        "CLI fixture did not pass under hostile settings:\n{stdout}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    eprintln!("CLI fixture passed under hostile settings; trap requests: {hits}");
}

#[tokio::test]
async fn bundled_sidecar_starts_without_weights_and_stops_on_parent_eof() {
    let root = tempfile::tempdir().unwrap();
    let mut engine = Command::new(env!("CARGO_BIN_EXE_tot-engine"))
        .arg("--app-sidecar")
        .env_clear()
        .env("TOT_HOME", root.path())
        .env("TOT_MODELS_DIR", root.path())
        .env("TOT_ENGINE_PORT", "0")
        .env("TOT_FAST_MANAGED_PORT", "8766")
        .env("TOT_FAST_EXECUTABLE", "/usr/bin/false")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(engine.stdout.take().unwrap()).lines();
    let ready = timeout(Duration::from_secs(5), lines.next_line())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(ready.as_deref(), Some("ready"));
    assert!(root.path().join("prompt.md").is_file());
    assert!(engine.try_wait().unwrap().is_none());
    drop(engine.stdin.take());
    assert!(
        timeout(Duration::from_secs(5), engine.wait())
            .await
            .unwrap()
            .unwrap()
            .success()
    );
}

#[tokio::test]
async fn ctrl_c_reaps_managed_child_during_cold_generation() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let fixture = root.join("mlx_lm.server");
    fs::write(&fixture, include_str!("fixtures/managed-fast.py")).unwrap();
    fs::set_permissions(&fixture, fs::Permissions::from_mode(0o700)).unwrap();
    fs::write(root.join("config.json"), "{}").unwrap();
    fs::write(root.join("cold"), "").unwrap();
    let port = TcpListener::bind("[::1]:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let mut engine = Command::new(env!("CARGO_BIN_EXE_tot-engine"))
        .env_clear()
        .env("PATH", fixture_path())
        .env("TOT_HOME", root)
        .env("TOT_MODELS_DIR", root)
        .env("TOT_ENGINE_PORT", "0")
        .env("TOT_FAST_MANAGED_PORT", port.to_string())
        .env("TOT_FAST_EXECUTABLE", fixture)
        .env("TOT_FAST_MODEL_DIR", root)
        .kill_on_drop(true)
        .spawn()
        .unwrap();

    let started = timeout(Duration::from_secs(5), async {
        loop {
            if fs::read_to_string(root.join("calls")).unwrap_or_default() == "Hello\n" {
                break true;
            }
            if engine.try_wait().unwrap().is_some() {
                break false;
            }
            sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
    // Shut down even if readiness failed so the managed fixture is reaped.
    if let Some(pid) = engine.id() {
        assert!(
            Command::new("/bin/kill")
                .env_clear()
                .args(["-INT", &pid.to_string()])
                .status()
                .await
                .unwrap()
                .success()
        );
    }
    let exit = timeout(Duration::from_secs(5), engine.wait())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        started,
        Ok(true),
        "managed worker never received the startup prompt (engine {exit})"
    );
    assert!(exit.success());
    let child = fs::read_to_string(root.join("children")).unwrap();
    let status = Command::new("/bin/kill")
        .env_clear()
        .args(["-0", child.trim()])
        .output()
        .await
        .unwrap();
    assert!(
        !status.status.success(),
        "managed worker remained alive or unreaped"
    );
    assert!(tokio::net::TcpStream::connect(("::1", port)).await.is_err());
}
