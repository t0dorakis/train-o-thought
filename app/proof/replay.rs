use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

pub fn work() -> PathBuf {
    let path = std::env::var_os("TOT_PROOF_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("proof/work"));
    fs::create_dir_all(&path).unwrap();
    path.canonicalize().unwrap()
}

pub fn key(t: f64, name: &str) -> Value {
    json!({"t":t,"type":"key","name":name})
}
pub fn cmd(t: f64, name: &str) -> Value {
    json!({"t":t,"type":"key","name":name,"cmd":true})
}
pub fn typed(t: f64, text: &str) -> Value {
    json!({"t":t,"type":"type","text":text,"every":0.02})
}
pub fn press(t: f64, key: &str) -> Value {
    json!({"t":t,"type":"click","key":key})
}
pub fn settings_end(t: f64) -> Value {
    json!({"t":t,"type":"wheel","x":180,"y":540,"dy":-3000})
}
pub fn mark(t: f64) -> Value {
    json!({"t":t,"type":"mark","name":"grammar-ready:"})
}
pub fn point(t: f64, kind: &str, x: f64, y: f64) -> Value {
    json!({"t":t,"type":kind,"x":x,"y":y})
}
pub fn add(events: &[Value], more: impl IntoIterator<Item = Value>) -> Vec<Value> {
    events.iter().cloned().chain(more).collect()
}
pub fn read(path: impl AsRef<Path>) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

pub struct Run<'a> {
    pub fake: Option<&'a str>,
    pub url: Option<&'a str>,
    pub home: Option<&'a Path>,
    pub realtime: bool,
    pub size: &'a str,
    pub snap: Option<PathBuf>,
    pub video: bool,
    pub env: &'a [(&'a str, &'a str)],
    pub app: Option<&'a Path>,
}

impl Default for Run<'_> {
    fn default() -> Self {
        Self {
            fake: Some(" river"),
            url: None,
            home: None,
            realtime: false,
            size: "1080x720",
            snap: None,
            video: false,
            env: &[],
            app: None,
        }
    }
}

pub struct Capture {
    pub draft: String,
    pub nodes: Value,
    pub ordered: Vec<Value>,
    pub log: String,
}

impl Capture {
    pub fn check(
        self,
        expected: &str,
        rendered: Option<&str>,
        ghost: Option<&str>,
        inspecting: bool,
    ) -> Self {
        assert_eq!(self.draft, expected);
        assert_eq!(self.nodes.get("context-view").is_some(), inspecting);
        assert_eq!(self.nodes.get("editor").is_none(), inspecting);
        if !inspecting {
            let text = self.nodes["editor"]["text"].as_str().unwrap();
            let expected = rendered.unwrap_or(expected);
            if self.nodes.get("choice-gap").is_some() {
                // The display field may have a transparent spacer on a forced
                // visual line. The saved draft (checked above) never has it.
                assert!(
                    ["\n·\n", "·\n", "\n·"]
                        .iter()
                        .any(|space| text.match_indices(space).any(|(at, _)| [
                            &text[..at],
                            &text[at + space.len()..]
                        ]
                        .concat()
                            == expected)),
                    "projected {text:?}, expected {expected:?}"
                );
            } else {
                assert_eq!(text, expected);
            }
        }
        assert_eq!(self.nodes["ghost"]["text"].as_str(), ghost);
        self
    }

    pub fn cues(&self) -> Vec<&str> {
        self.log
            .lines()
            .filter_map(|line| line.strip_prefix("tot-cue "))
            .collect()
    }

    pub fn measured(self, expected: &[&str]) -> Self {
        let actual: Vec<_> = self
            .log
            .lines()
            .filter_map(|line| line.strip_prefix("tot-event "))
            .collect();
        assert_eq!(actual, expected);
        self
    }
}

impl Run<'_> {
    pub fn drive(
        &self,
        stem: impl AsRef<Path>,
        initial: &str,
        events: &[Value],
        at: f64,
    ) -> Capture {
        let stem = work().join(stem);
        // Keep decimal points in case names rather than interpreting them as extensions.
        let file = |ext| PathBuf::from(format!("{}.{ext}", stem.display()));
        fs::create_dir_all(stem.parent().unwrap()).unwrap();
        let draft = file("md");
        fs::write(&draft, initial).unwrap();
        self.drive_file(&draft, &stem, events, at)
    }

    pub fn drive_file(&self, draft: &Path, stem: &Path, events: &[Value], at: f64) -> Capture {
        let file = |ext| PathBuf::from(format!("{}.{ext}", stem.display()));
        let script = file("json");
        let tree = file("tree");
        fs::create_dir_all(stem.parent().unwrap()).unwrap();
        fs::write(&script, json!({"events":events}).to_string()).unwrap();
        let isolated = tempfile::tempdir().unwrap();
        let binary = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/release/train-o-thought");
        let mut command = Command::new(self.app.unwrap_or(&binary));
        command
            .arg(draft)
            .arg("--script")
            .arg(&script)
            .args(["--at", &at.to_string(), "--size", self.size, "--scale", "1"])
            .arg("--tree")
            .arg(&tree);
        for (k, _) in std::env::vars_os().filter(|(k, _)| k.to_string_lossy().starts_with("TOT_")) {
            command.env_remove(k);
        }
        command
            .env("TOT_HOME", self.home.unwrap_or(isolated.path()))
            .envs(self.env.iter().copied());
        if let Some(url) = self.url {
            command.env("TOT_ENGINE_URL", url);
        }
        if let Some(fake) = self.fake {
            command.args(["--fake-suggest", fake]);
        }
        if self.realtime {
            command.arg("--realtime");
        }
        if let Some(snap) = &self.snap {
            command.arg("--snap").arg(snap);
        }
        if self.video {
            command.arg("--video").arg(file("mp4")).args([
                "--fps",
                "24",
                "--duration",
                &at.to_string(),
            ]);
        }
        let output = command.output().unwrap();
        fs::write(file("log"), &output.stderr).unwrap();
        let log = String::from_utf8(output.stderr).unwrap();
        assert!(
            output.status.success(),
            "{}: {}\n{log}",
            stem.display(),
            output.status
        );
        let expected: Vec<_> = events
            .iter()
            .filter_map(|e| {
                if e["type"] != "mark" {
                    return None;
                }
                let voice = e["name"].as_str()?.strip_prefix("grammar-ready:")?;
                Some(format!(
                    "tot-grammar-ready voice={} at={:.3}",
                    json!(voice),
                    e["t"].as_f64().unwrap()
                ))
            })
            .collect();
        assert_eq!(
            log.lines()
                .filter(|l| l.starts_with("tot-grammar-ready "))
                .collect::<Vec<_>>(),
            expected,
            "{}",
            stem.display()
        );
        let ordered = read(tree)["elements"].as_array().unwrap().clone();
        let nodes = Value::Object(
            ordered
                .iter()
                .filter_map(|n| Some((n["key"].as_str()?.to_owned(), n.clone())))
                .collect(),
        );
        let draft = fs::read_to_string(draft).unwrap();
        fs::write(file("md"), &draft).unwrap();
        Capture {
            draft,
            nodes,
            ordered,
            log,
        }
    }
}
