use std::{fs, net::TcpListener, os::unix::fs::PermissionsExt, time::Duration};
use tokio::{
    process::Command,
    time::{sleep, timeout},
};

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
        .env_remove("TOT_FAST_URL")
        .env_remove("TOT_WORDS_PYTHON")
        .env_remove("TOT_SLOW_MODEL")
        .env_remove("TOT_VOICE")
        .env("TOT_HOME", root)
        .env("TOT_MODELS_DIR", root)
        .env("TOT_SAMPLES", root.join("samples"))
        .env("TOT_ENGINE_PORT", port.to_string())
        .env("TOT_FAST_MANAGED_PORT", port.to_string())
        .env("TOT_FAST_EXECUTABLE", fixture)
        .env("TOT_FAST_MODEL_DIR", root)
        .kill_on_drop(true)
        .spawn()
        .unwrap();

    timeout(Duration::from_secs(5), async {
        while fs::read_to_string(root.join("calls")).unwrap_or_default() != "Hello\n" {
            sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    let child = fs::read_to_string(root.join("children")).unwrap();
    let mut signal = Command::new("kill");
    assert!(
        signal
            .args(["-INT", &engine.id().unwrap().to_string()])
            .status()
            .await
            .unwrap()
            .success()
    );
    assert!(
        timeout(Duration::from_secs(5), engine.wait())
            .await
            .unwrap()
            .unwrap()
            .success()
    );
    let status = Command::new("kill")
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
