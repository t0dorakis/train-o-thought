// Shared by the unit and integration tests, not built into the engine.
pub fn managed_fast(dir: &std::path::Path) -> std::path::PathBuf {
    let binary = dir.join("managed-fast");
    let source =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/managed-fast.rs");
    let output = std::process::Command::new("rustc")
        .args(["--edition=2024", "-o"])
        .arg(&binary)
        .arg(source)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    binary
}
