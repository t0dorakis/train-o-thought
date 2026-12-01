//! Exercise the real `tot` CLI and app with a deterministic Dream worker.
use crate::{journey::ChildGuard, replay::*};
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader},
    os::unix::fs::PermissionsExt,
    path::Path,
    process::{Command, Stdio},
};

const BEFORE: &str = "Über old words landed.\n\nNext paragraph.";
const AFTER: &str = "Über a b landed.\n\nNext paragraph.";

fn local_date(args: &[&str]) -> String {
    let output = Command::new("/bin/date").args(args).output().unwrap();
    assert!(output.status.success());
    String::from_utf8(output.stdout).unwrap().trim().into()
}

pub fn check() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path().canonicalize().unwrap();
    let out = work().join("seals");
    fs::create_dir_all(&out).unwrap();
    let engine =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../engine-rs/target/proof/release/tot-engine");
    let port = std::env::var("TOT_SEAL_PROOF_PORT").unwrap_or_else(|_| "0".into());
    let settings = home.join(".train-o-thought/settings.json");
    let support = home.join("support");
    let models = home.join("models");
    let worker_log = out.join("dream-worker.jsonl");
    let engine_log = out.join("engine.log");
    let env = [
        ("TOT_APP_SUPPORT_DIR", support.to_str().unwrap()),
        ("TOT_MODELS_DIR", models.to_str().unwrap()),
        ("TOT_ENGINE_PORT", port.as_str()),
        ("TOT_PROOF_DIFFUSE_LOG", worker_log.to_str().unwrap()),
        ("TOT_PROOF_SOUND", "no-device"),
    ];
    let command = |binary: &Path| {
        let mut c = Command::new(binary);
        for (k, _) in std::env::vars_os().filter(|(k, _)| k.to_string_lossy().starts_with("TOT_")) {
            c.env_remove(k);
        }
        c.env("TOT_HOME", &home).envs(env);
        c
    };
    let draft = home.join("draft.md");
    fs::write(&draft, "The owner's draft.").unwrap();
    let file = home.join("scene.md");
    fs::write(&file, BEFORE).unwrap();
    let mut service = ChildGuard(
        command(&engine)
            .arg("--app-sidecar")
            .env("TOT_ACTIVE_DRAFT", &draft)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(fs::File::create(engine_log).unwrap())
            .spawn()
            .expect(
                "build the proof engine with --features proof-fixtures --target-dir target/proof",
            ),
    );
    let mut ready = String::new();
    BufReader::new(service.0.stdout.take().unwrap())
        .read_line(&mut ready)
        .unwrap();
    let cols: Vec<_> = ready.split_whitespace().collect();
    assert_eq!(cols[0], "ready");
    fs::create_dir_all(&support).unwrap();
    let session = support.join("agent-session.json");
    fs::write(
        &session,
        json!({"port": cols[1].parse::<u16>().unwrap(), "token": cols[2]}).to_string(),
    )
    .unwrap();
    fs::set_permissions(&session, fs::Permissions::from_mode(0o600)).unwrap();
    let tot = home.join("tot");
    std::os::unix::fs::symlink(&engine, &tot).unwrap();
    let cli = |args: &[&str]| {
        let result = command(&tot).args(args).output().unwrap();
        assert!(
            result.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        serde_json::from_slice::<Value>(&result.stdout).unwrap()
    };
    let reply = cli(&[
        "diffuse",
        "--file",
        file.to_str().unwrap(),
        "--span",
        "4:14",
        "--apply",
        "0",
        "--yes",
        "--as",
        "proof-agent",
    ]);
    assert_eq!(reply["applied"], 0);
    assert_eq!(fs::read_to_string(&file).unwrap(), AFTER);
    let voice = "sealed-voice.md";
    cli(&["texts", "add", voice, "--text", "A voice sample from tot."]);
    assert_eq!(cli(&["texts", "list"])["texts"][0]["on"], false);
    cli(&["texts", "switch", voice, "on"]);
    cli(&["texts", "share", voice, "0.7"]);
    cli(&[
        "texts",
        "update",
        voice,
        "--text",
        "A changed voice sample from tot.",
        "--yes",
    ]);
    let sample = &cli(&["texts", "list"])["texts"][0];
    assert_eq!(sample["on"], false);
    assert_eq!(sample["share"], 0.7);
    service.stop("-TERM");
    fs::remove_file(session).unwrap();
    fs::copy(
        home.join(".train-o-thought/events.jsonl"),
        out.join("events.jsonl"),
    )
    .unwrap();

    let sidecar = |file: &Path| {
        home.join(".train-o-thought/provenance").join(format!(
            "{}.json",
            file.strip_prefix("/").unwrap().display()
        ))
    };
    let sidecar = sidecar(&file);
    let original = fs::read(&sidecar).unwrap();
    fs::write(out.join("cli-sidecar.json"), &original).unwrap();
    let span = &read(&sidecar)["spans"][0];
    assert_eq!(span["from"], 5);
    assert_eq!(span["to"], 9);
    assert_eq!(span["was"], " old words");
    let capture = |name: &str, events: &[Value], text: &str, open, sealed| {
        fs::write(&file, AFTER).unwrap();
        fs::write(&sidecar, &original).unwrap();
        let run = Run {
            fake: Some(""),
            home: Some(&home),
            size: if name.ends_with("narrow") {
                "390x720"
            } else {
                "1080x720"
            },
            snap: Some(out.join(format!("{name}.png"))),
            ..Run::default()
        };
        let cap = run
            .drive_file(&file, &out.join(name), events, 1.05)
            .check(text, None, None, false);
        assert_eq!(cap.nodes.get("seal-0").is_some(), sealed, "{name}");
        assert_eq!(cap.nodes.get("seal-list").is_some(), open, "{name}");
        cap
    };
    let open = [press(0.25, "seal-0")];
    let indices = capture("sealed", &[], AFTER, false, true);
    let review = capture("review", &open, AFTER, true, true);
    let narrow = capture("review-narrow", &open, AFTER, true, true);
    let today = local_date(&["+%Y-%m-%d"]);
    let when = (span["at"].as_f64().unwrap() as i64).to_string();
    let date = local_date(&["-r", &when, "+%Y-%m-%d"]);
    let clock = local_date(&["-r", &when, "+%H:%M"]);
    let stamp = if date == today {
        clock
    } else {
        format!("{date} {clock}")
    };
    for cap in [&review, &narrow] {
        assert_eq!(
            cap.nodes["seal-meta"]["text"],
            format!("A · tot diffuse · {stamp}")
        );
    }

    let past = span["at"].as_f64().unwrap() as i64 - 2 * 86_400;
    let mut older = read(&sidecar);
    older["spans"][0]["at"] = json!(past);
    older["spans"][0]["via"] = json!("texts_update");
    fs::write(&sidecar, older.to_string()).unwrap();
    let older = Run {
        home: Some(&home),
        fake: Some(""),
        ..Run::default()
    }
    .drive_file(&file, &out.join("older-review"), &open, 0.6);
    let stamp = local_date(&["-r", &past.to_string(), "+%Y-%m-%d %H:%M"]);
    assert_eq!(
        older.nodes["seal-meta"]["text"],
        format!("A · tot texts update · {stamp}")
    );
    assert_eq!(review.nodes["seal-before"]["text"], "before:  old words");
    assert!(review.nodes.get("choice-space").is_some());
    capture(
        "escape",
        &add(&open, [key(0.55, "Escape")]),
        AFTER,
        false,
        true,
    );
    capture(
        "toggle",
        &add(&open, [press(0.55, "seal-0")]),
        AFTER,
        false,
        true,
    );
    capture(
        "take-ownership",
        &add(&open, [press(0.55, "seal-keep")]),
        AFTER,
        false,
        false,
    );
    assert!(!sidecar.exists());
    capture(
        "restore",
        &add(&open, [press(0.55, "seal-restore")]),
        BEFORE,
        false,
        false,
    );
    capture(
        "restore-undo",
        &add(&open, [press(0.55, "seal-restore"), cmd(0.8, "z")]),
        AFTER,
        false,
        false,
    );
    let shifted = capture(
        "shift",
        &[cmd(0.2, "Up"), typed(0.4, "First.\n\n")],
        &format!("First.\n\n{AFTER}"),
        false,
        true,
    );
    assert_eq!(read(&sidecar)["spans"][0]["from"], 13);
    assert!(
        shifted.nodes["seal-0"]["rect"][1].as_f64() > indices.nodes["seal-0"]["rect"][1].as_f64()
    );
    let absorb = [
        cmd(0.1, "Up"),
        key(0.15, "Right"),
        key(0.2, "Right"),
        key(0.25, "Right"),
        key(0.3, "Right"),
        key(0.35, "Right"),
        key(0.4, "Right"),
        key(0.45, "Backspace"),
        typed(0.5, "x"),
    ];
    capture(
        "one-word-absorbed",
        &absorb,
        &AFTER.replacen(" a b", " x b", 1),
        false,
        true,
    );
    assert_eq!(
        read(&sidecar)["spans"][0]["remaining"],
        json!([{"start":8,"end":9}])
    );
    capture(
        "last-word-absorbed",
        &add(
            &absorb,
            [
                key(0.6, "Right"),
                key(0.65, "Right"),
                key(0.7, "Backspace"),
                typed(0.75, "y"),
            ],
        ),
        &AFTER.replacen(" a b", " x y", 1),
        false,
        false,
    );
    assert!(!sidecar.exists());
    // Same byte length and valid boundaries, but stale content must not be trusted.
    let external = AFTER.replacen(" a b", " z b", 1);
    fs::write(&file, &external).unwrap();
    fs::write(&sidecar, &original).unwrap();
    let invalid = Run {
        home: Some(&home),
        fake: Some(""),
        ..Run::default()
    }
    .drive_file(&file, &out.join("invalid"), &[], 0.3)
    .check(&external, None, None, false);
    assert!(invalid.nodes.get("seal-0").is_none());

    // Never start the normal first-launch download from a fixture run.
    fs::write(
        home.join(".train-o-thought/app.json"),
        r#"{"checked_recommended":true,"sound":false}"#,
    )
    .unwrap();
    let contents = home.join("Seal Proof.app/Contents");
    let app = contents.join("MacOS/train-o-thought");
    fs::create_dir_all(app.parent().unwrap()).unwrap();
    fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("target/release/train-o-thought"),
        &app,
    )
    .unwrap();
    fs::create_dir_all(contents.join("Resources")).unwrap();
    fs::copy(&engine, contents.join("Resources/tot-engine")).unwrap();
    let sheet = Run {
        app: Some(&app),
        fake: None,
        home: Some(&home),
        env: &env,
        realtime: true,
        snap: Some(out.join("voice.png")),
        ..Run::default()
    }
    .drive_file(&draft, &out.join("voice"), &[cmd(0.55, "i")], 1.35)
    .check("The owner's draft.", None, None, true);
    assert_eq!(sheet.nodes["text-seal-0"]["text"], "A");
    assert_eq!(read(settings)["texts"][voice]["on"], false);
    let switch = &sheet.nodes["text-on-0"];
    assert_eq!(switch["role"], "switch");
    assert_eq!(switch["fill"], "#ffffffff"); // Off: white track; on: black track.
    println!("Agent seal replays: {}", out.display());
}
