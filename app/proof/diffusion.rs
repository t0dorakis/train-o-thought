use crate::{
    checks::{contains, prefixed, rect, strings},
    fixture::{ALTS, Mode, Server},
    replay::*,
};
use serde_json::{Value, json};

const STORY: &str = "Rain fell. We were walking at the river. Then night came.";
const SPAN: &str = "We were walking at the river.";
const NOISE: &str = "░▒▓█";

fn run(
    name: &str,
    events: &[Value],
    at: f64,
    initial: &str,
    expected: &str,
    rendered: Option<&str>,
    mode: Mode,
) -> (Value, Vec<Value>) {
    let home = tempfile::tempdir().unwrap();
    let server = Server::new(home.path(), mode, 0);
    let cap = Run {
        url: Some(&server.url),
        fake: None,
        realtime: true,
        env: &[
            ("TOT_PROOF_DIFFUSE_TIMING", "1"),
            ("TOT_PROOF_SOUND", "trace"),
        ],
        ..Run::default()
    }
    .drive(format!("diffuse-{name}"), initial, events, at);
    let cap = if name == "auto" {
        assert_eq!(cap.draft, expected);
        assert!(!contains(&cap.nodes, "ghost"));
        cap
    } else {
        cap.check(expected, rendered, None, false)
    };
    assert!(!prefixed(&cap.nodes, "seal-"));
    let cues = cap.cues();
    match name {
        "cancel-copy" | "cancel-key" | "cancel-outside" => {
            assert!(cues.contains(&"Fuse") && !cues.contains(&"Dissolve"));
        }
        "keep" | "text-only" => {
            assert!(cues.contains(&"RewriteDown") && cues.last() == Some(&"RewriteKeep"));
            if name == "text-only" {
                assert!(!cues.iter().any(|c| c.starts_with("Texture(")));
            }
        }
        "escape" => {
            assert!(cues.contains(&"Dissolve") && cues.iter().any(|c| c.starts_with("Texture(")));
            assert!(cues.ends_with(&["Restore"]) && !cues.contains(&"Land"));
        }
        _ => {}
    }
    (cap.nodes, requests(&server))
}

fn requests(server: &Server) -> Vec<Value> {
    server
        .requests()
        .into_iter()
        .filter_map(|(p, v)| (p == "/diffuse").then_some(v))
        .collect()
}

fn overlaps(a: [f64; 4], b: [f64; 4]) -> bool {
    a[0] < b[0] + b[2] && b[0] < a[0] + a[2] && a[1] < b[1] + b[3] && b[1] < a[1] + a[3]
}

pub fn check() {
    let select = json!({"t":0.2,"type":"drag","x":293,"y":126,"dx":296,"dur":0.3});
    let click = point(1.3, "click", 540., 126.); // Ahead of the burned part.
    let go = key(1.3, "Tab");
    let no_edit =
        |name, events: &[Value], at| run(name, events, at, STORY, STORY, None, Mode::States);
    let absent = |n: &Value| !prefixed(n, "diffuse-fuse-");
    let selection = |n: &Value, start, end| n["editor"]["selection"] == json!([start, end]);
    let (n, asked) = no_edit("settle", std::slice::from_ref(&select), 0.72);
    assert!(asked.is_empty() && absent(&n) && selection(&n, 11, 40));
    let (n, asked) = no_edit(
        "held",
        &[
            point(0.2, "down", 293., 126.),
            point(0.45, "move", 589., 126.),
        ],
        1.8,
    );
    assert!(asked.is_empty() && absent(&n) && selection(&n, 11, 40));
    let mut previous_width = 0.;
    for (name, at) in [("burn-start", 0.95), ("burn-late", 1.44)] {
        let (n, asked) = no_edit(name, std::slice::from_ref(&select), at);
        assert!(asked.is_empty() && selection(&n, 11, 40));
        let [x, y, w, h] = rect(&n["diffuse-fuse-0"]);
        let [left, top, width, height] = rect(&n["diffuse-hit-0"]);
        assert_eq!((x, y + h, h), (left, top + height, 2.));
        assert!(w > previous_width && w < width);
        previous_width = w;
    }
    let para = "Rain fell hard on the platform. We were walking at the river with our coats open and nobody said a word for a long time. Then night came.";
    let drag = json!({"t":0.2,"type":"drag","x":283,"y":126,"dx":10,"dy":56,"dur":0.3});
    for (name, at) in [("wrap-first", 1.1), ("wrap-second", 1.51)] {
        let (n, asked) = run(
            name,
            std::slice::from_ref(&drag),
            at,
            para,
            para,
            None,
            Mode::States,
        );
        assert!(asked.is_empty() && contains(&n, "diffuse-hit-1"));
        let first = rect(&n["diffuse-fuse-0"]);
        let first_width = rect(&n["diffuse-hit-0"])[2];
        if name == "wrap-first" {
            assert!(first[2] < first_width && !contains(&n, "diffuse-fuse-1"));
        } else {
            let second = rect(&n["diffuse-fuse-1"]);
            let hit = rect(&n["diffuse-hit-1"]);
            assert_eq!(first[2], first_width);
            assert_eq!(second[0], hit[0]);
            assert!(second[1] > first[1] && second[2] > 0. && second[2] < hit[2]);
        }
    }
    let (n, asked) = no_edit("auto", std::slice::from_ref(&select), 2.0);
    assert_eq!(asked.len(), 1);
    assert!(absent(&n) && contains(&n, "diffuse-list"));
    let first = STORY.replace(SPAN, ALTS[0]);
    for (name, start) in [
        ("burn-click", click.clone()),
        ("early-click", point(0.7, "click", 350., 126.)),
        ("burn-tab", go.clone()),
        ("early-tab", key(0.7, "Tab")),
    ] {
        let (n, asked) = run(
            name,
            &[select.clone(), start],
            3.6,
            STORY,
            STORY,
            Some(&first),
            Mode::States,
        );
        assert!(asked.len() == 1 && absent(&n) && contains(&n, "diffuse-list"));
    }
    for (name, action, expected) in [
        (
            "hint-delete",
            key(1.4, "Backspace"),
            STORY.replace(SPAN, ""),
        ),
        ("hint-type", typed(1.4, "x"), STORY.replace(SPAN, "x")),
    ] {
        let (n, asked) = run(
            name,
            &[select.clone(), action],
            1.6,
            STORY,
            &expected,
            None,
            Mode::States,
        );
        assert!(absent(&n) && asked.is_empty());
    }
    let shift = |t| json!({"t":t,"type":"key","name":"Right","shift":true});
    let (n, asked) = no_edit("new-selection-settles", &[select.clone(), shift(1.4)], 1.6);
    assert!(absent(&n) && asked.is_empty() && (selection(&n, 11, 41) || selection(&n, 41, 11)));
    let (n, asked) = no_edit(
        "drag-from-selection",
        &[
            select.clone(),
            json!({"t":1.0,"type":"drag","x":365,"y":126,"dx":61,"dur":0.3}),
        ],
        2.2,
    );
    assert!(absent(&n) && asked.is_empty() && selection(&n, 18, 24));
    for (name, actions, at) in [
        ("cancel-outside", vec![point(1.4, "down", 800., 200.)], 2.2),
        ("cancel-key", vec![key(1.4, "F1")], 2.2),
        ("cancel-copy", vec![cmd(1.4, "c"), key(1.6, "Tab")], 2.2),
        ("hint-collapse", vec![key(1.4, "Left")], 1.6),
        (
            "hint-escape",
            vec![key(1.4, "Escape"), key(1.6, "Tab")],
            2.6,
        ),
        (
            "hint-white",
            vec![press(1.4, "context-dot"), press(1.7, "context-dot")],
            2.,
        ),
    ] {
        let (n, asked) = no_edit(name, &add(std::slice::from_ref(&select), actions), at);
        assert!(absent(&n) && asked.is_empty());
        if matches!(name, "hint-escape" | "cancel-copy" | "cancel-key") {
            assert!(selection(&n, 11, 40));
        }
    }
    let lint = format!("{STORY} This is an test.");
    let (n, _) = run(
        "hint-quiet",
        &[cmd(0.05, "g"), cmd(0.1, "p"), select.clone(), mark(1.)],
        1.6,
        &lint,
        &lint,
        None,
        Mode::States,
    );
    assert!(!absent(&n) && prefixed(&n, "grammar-mark-"));
    let scores: Vec<_> = n
        .as_object()
        .unwrap()
        .iter()
        .filter(|(k, _)| {
            k.strip_prefix("surprise-")
                .is_some_and(|v| v.parse::<u64>().is_ok())
        })
        .map(|(_, v)| rect(v))
        .collect();
    assert!(
        !scores.is_empty()
            && scores
                .into_iter()
                .all(|r| !overlaps(r, rect(&n["diffuse-fuse-0"])))
    );
    let n = Run {
        fake: Some(""),
        ..Run::default()
    }
    .drive(
        "diffuse-tab-plain",
        STORY,
        &[select.clone(), go.clone()],
        1.5,
    )
    .check(STORY, None, None, false)
    .nodes;
    assert!(selection(&n, 11, 40) && absent(&n));
    let home = tempfile::tempdir().unwrap();
    let server = Server::new(home.path(), Mode::States, 0);
    for (name, at) in [("dissolve", 1.6), ("crystal", 2.35), ("settled", 3.6)] {
        let cap = Run {
            url: Some(&server.url),
            fake: None,
            realtime: true,
            snap: Some(work().join(format!("diffuse-{name}.png"))),
            env: &[("TOT_PROOF_SOUND", "trace")],
            ..Run::default()
        }
        .drive(
            format!("diffuse-{name}"),
            STORY,
            &[select.clone(), click.clone()],
            at,
        );
        assert_eq!(cap.draft, STORY);
        assert!(!contains(&cap.nodes, "ghost"));
        let shown = cap.nodes["editor"]["text"].as_str().unwrap();
        let middle = shown
            .strip_prefix("Rain fell. ")
            .and_then(|s| s.strip_suffix(" Then night came."))
            .unwrap();
        let mut rows: Vec<_> = cap
            .ordered
            .iter()
            .filter(|v| {
                v["key"]
                    .as_str()
                    .is_some_and(|k| k.starts_with("diffuse-alt-"))
            })
            .cloned()
            .collect();
        rows.sort_by(|a, b| a["key"].as_str().cmp(&b["key"].as_str()));
        let rows = strings(&rows, "diffuse-alt-");
        let cues = cap.cues();
        assert!(cues.starts_with(&["Fuse", "Dissolve"]), "{cues:?}");
        match name {
            "dissolve" => {
                assert!(middle.chars().all(|c| c == ' ' || NOISE.contains(c)));
                assert_eq!(rows.len(), 3);
            }
            "crystal" => {
                assert_eq!(middle, ALTS[0]);
                assert!(rows.iter().any(|s| s.chars().any(|c| NOISE.contains(c))));
            }
            _ => {
                assert_eq!(rows, ALTS);
                assert_eq!(cap.nodes["diffuse-alt-0"]["color"], "#e6e6e6ff");
                assert_eq!(cues.last(), Some(&"Land"));
                let masks: Vec<usize> = cues
                    .iter()
                    .filter_map(|cue| {
                        let (remaining, total) = cue
                            .strip_prefix("Texture(")?
                            .strip_suffix(')')?
                            .split_once('/')?;
                        assert_eq!(total, "18");
                        remaining.parse().ok()
                    })
                    .collect();
                assert!(
                    masks.first().is_some_and(|&n| (12..18).contains(&n)),
                    "{cues:?}"
                );
                assert!(
                    masks.last().is_some_and(|&n| n <= 3) && masks.windows(2).all(|p| p[0] > p[1]),
                    "{cues:?}"
                );
            }
        }
    }
    assert_eq!(
        requests(&server)[0],
        json!({"before":"Rain fell. ","span":SPAN,"after":" Then night came."})
    );
    let settled = [select.clone(), go.clone(), key(3.5, "Down")];
    let second = STORY.replace(SPAN, ALTS[1]);
    let (n, _) = run(
        "pick",
        &settled,
        3.7,
        STORY,
        STORY,
        Some(&second),
        Mode::States,
    );
    assert_eq!(n["diffuse-alt-1"]["color"], "#e6e6e6ff");
    for (name, mode) in [("keep", Mode::States), ("text-only", Mode::Text)] {
        run(
            name,
            &add(&settled, [key(3.8, "Enter")]),
            4.,
            STORY,
            &second,
            None,
            mode,
        );
    }
    no_edit(
        "keep-undo",
        &add(&settled, [key(3.8, "Enter"), cmd(4., "z")]),
        4.2,
    );
    no_edit(
        "early-enter",
        &[
            select.clone(),
            go.clone(),
            key(1.6, "Enter"),
            key(1.7, "Escape"),
        ],
        1.85,
    );
    let (n, asked) = no_edit(
        "escape",
        &[
            select.clone(),
            go.clone(),
            key(2.1, "Escape"),
            key(2.3, "Tab"),
        ],
        3.6,
    );
    assert!(
        !contains(&n, "diffuse-list") && absent(&n) && selection(&n, 11, 40) && asked.len() == 1
    );
    run(
        "type",
        &[select.clone(), go.clone(), typed(2.1, "x")],
        2.4,
        STORY,
        &STORY.replace(SPAN, "x"),
        None,
        Mode::States,
    );
    let (n, _) = no_edit("shift", &[select.clone(), go.clone(), shift(2.1)], 2.3);
    assert!(!contains(&n, "diffuse-list") && (selection(&n, 11, 41) || selection(&n, 41, 11)));
    let mut short = select.clone();
    short["dx"] = json!(72);
    let (n, asked) = no_edit("two-words", &[short.clone()], 2.);
    assert!(selection(&n, 11, 18) && asked.is_empty() && absent(&n));
    let (n, asked) = no_edit(
        "two-word-menu",
        &[short, point(1.8, "click", 307., 126.)],
        2.2,
    );
    assert!(asked.is_empty() && contains(&n, "word-list") && absent(&n));
    assert_eq!(n["index-1"]["text"], "<1%");
    let mut last = vec![];
    for at in [1.31, 1.35, 1.5, 1.9] {
        let (n, asked) = run(
            &format!("unavailable-{at}"),
            &[select.clone(), go.clone()],
            at,
            STORY,
            STORY,
            None,
            Mode::Off,
        );
        assert!(!contains(&n, "diffuse-list") && absent(&n) && selection(&n, 11, 40));
        last = asked;
    }
    assert_eq!(last.len(), 1);
    let (n, _) = no_edit(
        "white-view",
        &[
            select,
            go,
            press(1.9, "context-dot"),
            press(2.2, "context-dot"),
        ],
        2.7,
    );
    assert!(!contains(&n, "diffuse-list"));
    println!(
        "Diffusion replay passed (settle, held drag, wrapped fuse, click/Tab/auto, restore and cancellation)"
    );
}
