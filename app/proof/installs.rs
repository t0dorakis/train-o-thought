use crate::{
    checks::contains,
    fixture::{ALTS, BASE, DREAM, Mode, Server},
    replay::*,
};
use serde_json::{Value, json};

const STORY: &str = "Rain fell. We were walking at the river. Then night came.";
const SPAN: &str = "We were walking at the river.";

fn run(
    name: &str,
    mode: impl FnOnce(&Server),
    events: &[Value],
    at: f64,
) -> (Capture, Vec<(String, Value)>) {
    let home = tempfile::tempdir().unwrap();
    let server = Server::new(home.path(), Mode::Installs, 0);
    mode(&server);
    let name = format!("installs/{name}");
    let capture = Run {
        home: Some(home.path()),
        url: Some(&server.url),
        fake: None,
        realtime: true,
        env: &[("TOT_PROOF_SOUND", "trace")],
        snap: Some(work().join(format!("{name}.png"))),
        video: name.ends_with("dream-action") && std::env::var_os("TOT_PROOF_VIDEO").is_some(),
        ..Run::default()
    }
    .drive(name, STORY, events, at);
    (capture, server.requests())
}

pub fn check() {
    let (cap, requests) = run("first-launch", |_| {}, &[cmd(0.3, "i")], 0.8);
    assert!(
        contains(&cap.nodes, &format!("progress-{BASE}"))
            && contains(&cap.nodes, &format!("cancel-{BASE}"))
    );
    assert!(requests.contains(&("/models/download".into(), json!({"id":BASE}))));
    let (cap, requests) = run(
        "first-launch-cancel",
        |_| {},
        &[cmd(0.3, "i"), press(0.8, &format!("cancel-{BASE}"))],
        1.25,
    );
    assert!(!contains(&cap.nodes, &format!("progress-{BASE}")));
    assert!(cap.cues().contains(&"Cancel"));
    assert!(requests.contains(&("/models/cancel".into(), json!({"id":BASE}))));
    assert_eq!(
        requests
            .iter()
            .filter(|(path, _)| path == "/models/download")
            .count(),
        1
    );

    let x = 410.;
    let word = [point(0.2, "move", x, 126.), point(0.4, "click", x, 126.)];
    let no_auto = |server: &Server| server.omit_auto_install();
    let (cap, requests) = run("word-missing", no_auto, &word, 0.85);
    assert_eq!(cap.nodes["word-download-glyph"]["text"], "↓ 3.4 GB");
    assert!(!requests.iter().any(|(path, _)| path == "/models/download"));
    let install_word = add(&word, [press(0.85, "word-download")]);
    let (cap, _) = run("word-progress", no_auto, &install_word, 1.4);
    assert!(
        cap.nodes["word-download-glyph"]["text"]
            .as_str()
            .unwrap()
            .contains("40%")
    );
    let (cap, requests) = run("word-action", no_auto, &install_word, 3.8);
    assert_eq!(cap.nodes["label-1"]["text"], "strolling");
    assert_eq!(cap.cues(), ["Word", "Download", "DownloadDone"]);
    assert_eq!(
        requests
            .iter()
            .filter(|(path, _)| path == "/alternatives")
            .count(),
        2
    );
    let (cap, requests) = run(
        "word-stale",
        no_auto,
        &add(&install_word, [key(1.3, "Escape")]),
        3.8,
    );
    assert!(!contains(&cap.nodes, "word-list") && !contains(&cap.nodes, "word-download"));
    assert_eq!(
        requests
            .iter()
            .filter(|(path, _)| path == "/alternatives")
            .count(),
        1
    );

    let rewrite = [
        json!({"t":0.2,"type":"drag","x":293,"y":126,"dx":296,"dur":0.3}),
        point(1.3, "click", 540., 126.),
    ];
    let (cap, requests) = run("dream-queued", |_| {}, &rewrite, 1.65);
    assert_eq!(cap.nodes["diffuse-download-glyph"]["text"], "··· ×");
    assert!(requests.contains(&("/models/download".into(), json!({"id":DREAM}))));
    let (cap, requests) = run(
        "dream-queue-cancel",
        |_| {},
        &add(
            &rewrite,
            [cmd(1.65, "i"), press(1.95, &format!("cancel-{DREAM}"))],
        ),
        2.2,
    );
    assert!(
        !contains(&cap.nodes, &format!("cancel-{DREAM}"))
            && contains(&cap.nodes, &format!("cancel-{BASE}"))
    );
    assert!(requests.contains(&("/models/cancel".into(), json!({"id":DREAM}))));
    let (cap, _) = run("dream-progress", |_| {}, &rewrite, 3.2);
    assert!(
        cap.nodes["diffuse-download-glyph"]["text"]
            .as_str()
            .unwrap()
            .contains("40%")
    );
    let (cap, requests) = run(
        "dream-action",
        |_| {},
        &add(&rewrite, [key(6.1, "Enter")]),
        6.4,
    );
    assert_eq!(cap.draft, STORY.replace(SPAN, ALTS[0]));
    assert_eq!(
        requests
            .iter()
            .filter(|(path, _)| path == "/diffuse")
            .count(),
        2
    );
    println!("first launch, queued cancel, word download and Dream rewrite passed");
}
