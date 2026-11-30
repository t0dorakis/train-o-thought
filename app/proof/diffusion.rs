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
    .drive(format!("diffuse-{name}"), initial, events, at)
    .check(expected, rendered, None, false);
    let cues = cap.cues();
    match name {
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

fn anchor(nodes: &Value) -> [f64; 4] {
    nodes
        .as_object()
        .unwrap()
        .iter()
        .filter(|(k, _)| k.starts_with("diffuse-hint-at-"))
        .map(|(_, n)| rect(n))
        .min_by(|a, b| a[1].total_cmp(&b[1]).then(b[0].total_cmp(&a[0])))
        .unwrap()
}

fn overlaps(a: [f64; 4], b: [f64; 4]) -> bool {
    a[0] < b[0] + b[2] && b[0] < a[0] + a[2] && a[1] < b[1] + b[3] && b[1] < a[1] + a[3]
}

pub fn check() {
    let select = json!({"t":0.2,"type":"drag","x":293,"y":126,"dx":296,"dur":0.3});
    let click = press(1.3, "diffuse-hint");
    let go = key(1.3, "Tab");
    let no_edit =
        |name, events: &[Value], at| run(name, events, at, STORY, STORY, None, Mode::States);
    let absent = |n: &Value| !contains(n, "diffuse-hint");
    let selection = |n: &Value, start, end| n["editor"]["selection"] == json!([start, end]);
    let (n, asked) = no_edit("pause", std::slice::from_ref(&select), 0.9);
    assert!(
        asked.is_empty() && absent(&n) && !contains(&n, "diffuse-list") && selection(&n, 11, 40)
    );
    let (n, asked) = no_edit("hint", std::slice::from_ref(&select), 2.6);
    assert!(asked.is_empty() && !contains(&n, "diffuse-list") && selection(&n, 11, 40));
    let end = anchor(&n);
    let glyph = &n["diffuse-hint-glyph"];
    let g = rect(glyph);
    assert_eq!(glyph["text"], "▒");
    assert_eq!(glyph["color"], "#5c5c5cff");
    assert!((end[0] + end[2] - 2. ..=end[0] + end[2] + 4.).contains(&g[0]));
    assert!(g[1] + g[3] <= end[1] + end[3] / 2.);
    for field in ["label", "text"] {
        assert!(
            n["diffuse-hint"][field]
                .as_str()
                .unwrap_or_default()
                .is_empty()
        );
    }
    let para = "Rain fell hard on the platform. We were walking at the river with our coats open and nobody said a word for a long time. Then night came.";
    let (n, asked) = run(
        "hint-wrap",
        &[json!({"t":0.2,"type":"drag","x":283,"y":126,"dx":10,"dy":56,"dur":0.3})],
        1.6,
        para,
        para,
        None,
        Mode::States,
    );
    let end = anchor(&n);
    let g = rect(&n["diffuse-hint-glyph"]);
    assert!(
        asked.is_empty()
            && n["editor"]["selection"][1].as_i64().unwrap()
                - n["editor"]["selection"][0].as_i64().unwrap()
                > 64
    );
    assert!(
        n.as_object()
            .unwrap()
            .iter()
            .filter(|(k, _)| k.starts_with("diffuse-hint-at-"))
            .all(|(_, v)| rect(v)[1] >= end[1])
    );
    assert!(end[0] + end[2] - 2. <= g[0] && g[1] + g[3] <= end[1] + end[3] / 2.);
    let (n, asked) = no_edit(
        "hint-hover",
        &[
            select.clone(),
            json!({"t":1.4,"type":"move","key":"diffuse-hint"}),
        ],
        1.6,
    );
    assert_eq!(n["diffuse-hint-glyph"]["color"], "#e6e6e6ff");
    assert!(asked.is_empty());
    let first = STORY.replace(SPAN, ALTS[0]);
    for (name, start, list) in [
        ("hint-click", click.clone(), true),
        ("hint-tab", go.clone(), true),
        ("hint-early-tab", key(0.8, "Tab"), false),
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
        assert!(asked.len() == 1 && absent(&n) && (!list || contains(&n, "diffuse-list")));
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
    let (n, asked) = no_edit("hint-shift", &[select.clone(), shift(1.4)], 1.6);
    assert!(absent(&n) && asked.is_empty() && (selection(&n, 11, 41) || selection(&n, 41, 11)));
    for (name, actions, at) in [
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
        if name == "hint-escape" {
            assert!(selection(&n, 11, 40));
        }
    }
    let (n, asked) = no_edit("hint-copy", &[select.clone(), cmd(1.4, "c")], 1.6);
    assert!(!absent(&n) && asked.is_empty() && selection(&n, 11, 40));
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
                .all(|r| !overlaps(r, rect(&n["diffuse-hint-glyph"])))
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
        assert!(cues.starts_with(&["RewriteMark", "Dissolve"]), "{cues:?}");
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
        &[select.clone(), go.clone(), key(2.1, "Escape")],
        3.3,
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
    let (n, asked) = no_edit("short", &[short], 2.);
    assert!(asked.is_empty() && !contains(&n, "diffuse-list") && absent(&n));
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
        "Diffusion replay passed (pause, mark, selection, dissolve, rewrite and cancellation)"
    );
}
