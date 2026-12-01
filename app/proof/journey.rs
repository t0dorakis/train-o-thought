//! Replay the real app/engine seam; fake mode stands in for model output only.
use crate::{
    fixture::{BASE, OTHER},
    replay::*,
};
use serde_json::{Value, json};
use std::{
    fs,
    net::TcpListener,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};
use ureq::Agent;

pub(crate) struct ChildGuard(pub Child);
impl ChildGuard {
    pub(crate) fn stop(&mut self, signal: &str) {
        if self.0.try_wait().unwrap().is_some() {
            return;
        }
        assert!(
            Command::new("/bin/kill")
                .args([signal, &self.0.id().to_string()])
                .status()
                .unwrap()
                .success()
        );
        let until = Instant::now() + Duration::from_secs(15);
        loop {
            if let Some(code) = self.0.try_wait().unwrap() {
                assert!(code.success());
                return;
            }
            assert!(Instant::now() < until, "engine did not shut down");
            thread::sleep(Duration::from_millis(50));
        }
    }
}
impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

struct Slot(PathBuf);
impl Slot {
    fn take() -> Self {
        let path = std::env::home_dir()
            .unwrap()
            .join("dev/_scratch/mephisto/model-slot");
        let until = Instant::now() + Duration::from_secs(120);
        while let Err(err) = fs::create_dir(&path) {
            assert!(
                err.kind() == std::io::ErrorKind::AlreadyExists && Instant::now() < until,
                "model slot {path:?}: {err}"
            );
            thread::sleep(Duration::from_secs(1));
        }
        fs::write(
            path.join("owner"),
            format!("tot-proof journey {}\n", std::process::id()),
        )
        .unwrap();
        Self(path)
    }
}
impl Drop for Slot {
    fn drop(&mut self) {
        let _ = fs::remove_file(self.0.join("owner"));
        let _ = fs::remove_dir(&self.0);
    }
}

fn children(pid: u32) -> Vec<u32> {
    let output = Command::new("/bin/ps")
        .args(["-ax", "-o", "pid=,ppid="])
        .output()
        .unwrap();
    String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .filter_map(|r| {
            let mut cols = r.split_whitespace();
            let child = cols.next()?.parse().ok()?;
            (cols.next()?.parse::<u32>().ok()? == pid).then_some(child)
        })
        .collect()
}
fn lifecycle(path: &Path, expected: &[(&str, &str)]) {
    let rows: Vec<Value> = fs::read_to_string(path)
        .unwrap()
        .lines()
        .map(|row| serde_json::from_str(row).unwrap())
        .collect();
    let mut by_id = std::collections::BTreeMap::<&str, Vec<&Value>>::new();
    for row in &rows {
        if let Some(id) = row["id"].as_str() {
            by_id.entry(id).or_default().push(row);
        }
    }
    for linked in by_id.values() {
        let kinds: Vec<_> = linked
            .iter()
            .map(|row| row["kind"].as_str().unwrap())
            .collect();
        assert!(
            matches!(
                kinds.as_slice(),
                ["generated"] | ["generated", "displayed"] | ["generated", "displayed", "feedback"]
            ),
            "{linked:?}"
        );
    }
    for (outcome, model) in expected {
        let feedback = rows
            .iter()
            .find(|r| r["kind"] == "feedback" && r["outcome"] == *outcome && r["model"] == *model)
            .unwrap_or_else(|| panic!("missing {outcome} feedback for {model}; see {path:?}"));
        let generated = by_id[feedback["id"].as_str().unwrap()][0];
        assert_eq!(generated["tier"], "fast");
        assert_eq!(generated["suggestion"], feedback["suggestion"]);
        assert!(feedback["visible_ms"].as_f64().unwrap() > 0.);
        assert_eq!(feedback["accepted"], *outcome == "tab");
    }
    println!("Verified {} linked events", rows.len());
}

pub fn run(args: Vec<String>) {
    assert!(
        !args.is_empty(),
        "usage: tot-proof journey fake|small|full [--models-dir DIR] [--owner-window]"
    );
    let mode = &args[0];
    assert!(matches!(mode.as_str(), "fake" | "small" | "full"));
    let fake = mode == "fake";
    let small = mode == "small";
    assert!(
        mode != "full" || args.iter().any(|a| a == "--owner-window"),
        "full mode requires model memory approval"
    );
    let models_arg = args
        .windows(2)
        .find(|p| p[0] == "--models-dir")
        .map(|p| Path::new(&p[1]).canonicalize().unwrap());
    let _slot = small.then(Slot::take);
    let home = tempfile::tempdir().unwrap();
    let out = work().join(mode);
    fs::create_dir_all(&out).unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let bin = root.join(if fake {
        "engine-rs/target/proof/release/tot-engine"
    } else {
        "engine-rs/target/release/tot-engine"
    });
    let port = std::env::var("TOT_JOURNEY_PORT").map_or_else(
        |_| if fake { 0 } else { 8804 },
        |s| s.parse::<u16>().unwrap(),
    );
    assert!(port == 0 || port >= 8790, "use a private engine port");
    let fake_models = home.path().join("models");
    let fake_server =
        fake.then(|| crate::fixture::Server::new(home.path(), crate::fixture::Mode::Journey, 0));
    if fake {
        for (id, file, size) in [
            (BASE, "gemma-4-E2B-Q4_K_M.gguf", 3_426_640_128),
            (OTHER, "gemma-4-E4B.Q4_K_M.gguf", 5_335_273_984),
        ] {
            let dir = fake_models.join(id);
            fs::create_dir_all(&dir).unwrap();
            fs::File::create(dir.join(file))
                .unwrap()
                .set_len(size)
                .unwrap();
        }
    }
    let agent: Agent = Agent::config_builder()
        .proxy(None)
        .timeout_global(Some(Duration::from_secs(110)))
        .build()
        .into();
    let call = |url: &str, route: &str, body: Option<Value>| -> Result<Value, ureq::Error> {
        let endpoint = format!("{url}/{route}");
        let mut reply = if let Some(body) = body {
            agent.post(endpoint).send_json(body)?
        } else {
            agent.get(endpoint).call()?
        };
        reply.body_mut().read_json()
    };
    let command = || {
        let mut c = Command::new(&bin);
        for (k, _) in std::env::vars_os().filter(|(k, _)| k.to_string_lossy().starts_with("TOT_")) {
            c.env_remove(k);
        }
        c.env("TOT_HOME", home.path());
        if let Some(dir) = &models_arg {
            c.env("TOT_MODELS_DIR", dir);
        }
        if let Some(server) = &fake_server {
            c.env("TOT_MODELS_DIR", &fake_models)
                .env("TOT_FAST_URL", format!("{}/v1/completions", server.url))
                .env("TOT_WORDS_FIXTURE", &server.url);
        }
        if small {
            c.env("TOT_WORDS_MODEL", "");
        }
        c
    };
    let source = home.path().join("source.md");
    fs::write(
        &source,
        "In the evening, the ferry drifted away from the lights. ".repeat(8),
    )
    .unwrap();
    assert!(
        command()
            .arg("voice")
            .arg(&source)
            .args(["--name", "ferry"])
            .status()
            .unwrap()
            .success()
    );
    let launch = |label: &str| {
        use std::io::{BufRead, BufReader};
        let log = fs::File::create(out.join(format!("{label}.log"))).unwrap();
        let mut process = ChildGuard(
            command()
                .arg("--app-sidecar")
                .env("TOT_ENGINE_PORT", port.to_string())
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(log)
                .spawn()
                .unwrap(),
        );
        let mut ready = String::new();
        BufReader::new(process.0.stdout.take().unwrap())
            .read_line(&mut ready)
            .unwrap();
        let bound = ready
            .trim_end()
            .strip_prefix("ready ")
            .unwrap()
            .parse::<u16>()
            .unwrap();
        let url = format!("http://127.0.0.1:{bound}");
        let until = Instant::now() + Duration::from_secs(120);
        loop {
            assert!(
                process.0.try_wait().unwrap().is_none(),
                "engine exited; see {out:?}"
            );
            if let Ok(health) = call(&url, "health", None) {
                assert_eq!(health["ok"], true);
                break;
            }
            assert!(Instant::now() < until, "engine not ready; see {out:?}");
            thread::sleep(Duration::from_millis(100));
        }
        (process, url, bound)
    };
    let gone = |bound| {
        for host in ["127.0.0.1", "::1"] {
            assert!(
                TcpListener::bind((host, bound)).is_ok(),
                "port {bound} still bound on {host}"
            );
        }
    };
    let (mut process, url, bound) = launch("engine");
    let state = call(&url, "settings", None).unwrap();
    assert_eq!(state["model"], BASE);
    let texts = state["texts"].as_array().unwrap();
    assert_eq!(texts.len(), 1);
    assert_eq!(texts[0]["path"], "ferry/ferry.md");
    assert_eq!(texts[0]["on"], false);
    if fake || small {
        assert!(
            command()
                .args(["bench", "--port", &bound.to_string()])
                .stdout(fs::File::create(out.join("bench.md")).unwrap())
                .status()
                .unwrap()
                .success()
        );
    }
    let events = read(root.join("app/proof/engine-journey.json"));
    let events = events["events"].as_array().unwrap();
    let events_log = home.path().join(".train-o-thought/events.jsonl");
    let replay = |name: &str, at, events: &[Value], video| {
        Run {
            fake: None,
            url: Some(&url),
            home: Some(home.path()),
            realtime: true,
            video,
            snap: Some(out.join(format!("{name}.png"))),
            ..Run::default()
        }
        .drive(Path::new(mode).join(name), "We were walkin", events, at)
    };
    if small {
        let cap = replay("gemma-tab", 2.5, &events[..3], false);
        assert!(
            cap.draft.starts_with("We were walking") && cap.draft.len() > "We were walking".len()
        );
        lifecycle(&events_log, &[("tab", BASE)]);
    } else {
        assert_eq!(
            state["models"],
            json!([{"id":BASE,"trial":false},{"id":OTHER,"trial":false}]),
            "use an isolated completion catalog"
        );
        let alternatives = call(
            &url,
            "alternatives",
            Some(json!({"before":"We were ","word":"walking","after":" at the river."})),
        )
        .unwrap();
        let replacement = alternatives["alternatives"][0]["word"].as_str().unwrap();
        let cap = replay("journey", 16., events, true);
        assert!(
            cap.draft.starts_with(&format!("We were {replacement} "))
                && cap.draft.ends_with(" a moment later"),
            "{}",
            cap.draft
        );
        let selected = call(&url, "settings", None).unwrap();
        assert_eq!(selected["texts"][0]["on"], true);
        assert_eq!(selected["model"], OTHER);
        assert!(crate::checks::prefixed(&cap.nodes, "surprise-"));
        fs::copy(&events_log, out.join("events.jsonl")).unwrap();
        lifecycle(&events_log, &[("tab", BASE), ("escape", OTHER)]);
        call(
            &url,
            "settings",
            Some(json!({"model":BASE,"texts":[{"path":"ferry/ferry.md","on":false}]})),
        )
        .unwrap();
        let menu = replay("word-menu", 13.5, events, false).nodes;
        assert_eq!(menu["label-0"]["text"], "walking");
        assert_eq!(menu["label-1"]["text"], replacement);
        assert!(
            command()
                .args(["stats", "--since", "1"])
                .stdout(fs::File::create(out.join("stats.txt")).unwrap())
                .status()
                .unwrap()
                .success()
        );
    }
    fs::copy(&events_log, out.join("events.jsonl")).unwrap();
    assert!(
        children(process.0.id()).is_empty(),
        "model work must not spawn child processes"
    );
    process.stop("-INT");
    gone(bound);
    if !small {
        let (mut process, url, bound) = launch("restarted");
        assert_eq!(call(&url, "settings", None).unwrap()["model"], OTHER);
        let offer = call(
            &url,
            "suggest",
            Some(json!({"text":"The last ferry cast off"})),
        )
        .unwrap();
        assert!(!offer["suggestion"].as_str().unwrap().is_empty());
        assert!(children(process.0.id()).is_empty());
        process.stop("-TERM");
        gone(bound);
    }
    println!("{mode} engine journey passed; evidence in {out:?}");
}
