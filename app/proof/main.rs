mod checks;
mod choices;
mod diffusion;
mod fixture;
mod grammar;
mod installs;
mod journey;
mod navigation;
mod replay;
mod scroll;
mod seals;
mod settings;

use fixture::{Mode, Server};
use replay::*;
use serde_json::Value;

fn main() {
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        Some("check") => checks::all(),
        Some("choices") => choices::check(),
        Some("diffusion") => diffusion::check(),
        Some("snap") => snap(),
        Some("installs") => installs::check(),
        Some("settings") => settings::check(),
        Some("navigation") => navigation::check(),
        Some("scroll") => scroll::check(),
        Some("seals") => seals::check(),
        Some("look") => look(args.collect()),
        Some("journey") => journey::run(args.collect()),
        _ => panic!(
            "usage: tot-proof check|choices|diffusion|settings|navigation|scroll|seals|installs|snap|look|journey"
        ),
    }
}

fn snap() {
    let home = tempfile::tempdir().unwrap();
    let server = Server::new(home.path(), Mode::Models, 0);
    let out = work().join("snap");
    std::fs::create_dir_all(&out).unwrap();
    for width in [1080, 390] {
        let x = width as f64 / 6. + 102.;
        let sentence = "We were walking at the river.";
        for (view, draft, events, end, expected) in [
            ("writing", sentence, vec![], 0.25, "editor"),
            ("white", sentence, vec![cmd(0.2, "i")], 0.8, "feature-tab"),
            (
                "words",
                sentence,
                vec![point(0.2, "move", x, 126.), point(0.4, "click", x, 126.)],
                1.5,
                "word-list",
            ),
            (
                "grammar",
                "This is an test.\n",
                vec![cmd(0.2, "g"), mark(0.9)],
                1.1,
                "grammar-mark-8-10-0",
            ),
        ] {
            let white = view == "white";
            let name = format!("{view}-{width}");
            let run = Run {
                fake: (!white).then_some(""),
                url: white.then_some(server.url.as_str()),
                home: white.then_some(home.path()),
                realtime: white,
                size: &format!("{width}x720"),
                snap: Some(out.join(format!("{name}.png"))),
                ..Run::default()
            };
            let cap = run
                .drive(format!("snap-{name}"), draft, &events, end)
                .check(draft, None, None, white);
            assert!(
                cap.nodes.get(expected).is_some(),
                "{name}: missing {expected}"
            );
        }
    }
    println!("{}", out.display());
}

fn look(args: Vec<String>) {
    assert!(
        args.len() >= 4,
        "usage: look NAME DRAFT EVENTS AT [--fake-suggest TEXT | --context-fixture | --diffuse-fixture] [--size WxH] [--video]"
    );
    let name = &args[0];
    assert!(!name.is_empty() && name != "." && name != ".." && !name.contains('/'));
    let mut opts = args[4..].iter();
    let mut size = "1080x720";
    let mut fake = None;
    let mut mode = None;
    let mut video = false;
    while let Some(opt) = opts.next() {
        match opt.as_str() {
            "--size" => size = opts.next().unwrap(),
            "--fake-suggest" => fake = Some(opts.next().unwrap().as_str()),
            "--context-fixture" => {
                assert!(mode.is_none());
                mode = Some(Mode::Context);
            }
            "--diffuse-fixture" => {
                assert!(mode.is_none());
                mode = Some(Mode::States);
            }
            "--video" => video = true,
            _ => panic!("unknown look option {opt}"),
        }
    }
    let engine = std::env::var("TOT_ENGINE_URL").ok();
    assert_eq!(
        [engine.is_some(), fake.is_some(), mode.is_some()]
            .into_iter()
            .filter(|v| *v)
            .count(),
        1,
        "choose one fixture, fake suggestion or private TOT_ENGINE_URL"
    );
    assert!(
        !engine
            .as_deref()
            .is_some_and(|u| u.trim_end_matches('/').ends_with(":8765")),
        "use a private engine"
    );
    let home = tempfile::tempdir().unwrap();
    let server = mode.map(|m| Server::new(home.path(), m, 0));
    let url = server
        .as_ref()
        .map(|s| s.url.as_str())
        .or(engine.as_deref());
    let stem = format!("look/{name}");
    let out = work().join(&stem);
    let cap = Run {
        url,
        fake,
        home: Some(home.path()),
        realtime: fake.is_none(),
        size,
        snap: Some(out.with_file_name(format!("{name}.png"))),
        video,
        env: &[("TOT_PROOF_DIFFUSE_TIMING", "1")],
        ..Run::default()
    }
    .drive(
        stem,
        &args[1],
        &serde_json::from_str::<Vec<Value>>(&args[2]).unwrap(),
        args[3].parse().unwrap(),
    );
    println!("draft after: {:?}", cap.draft);
    for node in cap.ordered {
        if let Some(key) = node["key"].as_str() {
            let short: String = node["text"]
                .as_str()
                .unwrap_or_default()
                .chars()
                .take(60)
                .collect();
            println!("{key:28} {short:?} rect={}", node["rect"]);
        }
    }
    for line in cap.log.lines().filter(|l| l.starts_with("tot-event ")) {
        println!("{line}");
    }
    println!("evidence: {}.*", out.display());
}
