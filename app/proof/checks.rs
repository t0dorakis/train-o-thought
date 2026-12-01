use crate::{
    fixture::{BASE, LFM, Mode, Server},
    replay::*,
};
use serde_json::{Value, json};
use std::fs;

pub fn all() {
    context();
    crate::installs::check();
    crate::settings::check();
    crate::navigation::check();
    completion();
    crate::scroll::check();
    crate::diffusion::check();
    crate::grammar::check();
    crate::choices::check();
    crate::seals::check();
}

fn basic(name: &str, initial: &str, events: &[Value], at: f64, expected: &str) -> Capture {
    Run::default()
        .drive(name, initial, events, at)
        .check(expected, None, None, false)
}

pub fn contains(nodes: &Value, key: &str) -> bool {
    nodes.get(key).is_some()
}
pub fn prefixed(nodes: &Value, prefix: &str) -> bool {
    nodes
        .as_object()
        .unwrap()
        .keys()
        .any(|k| k.starts_with(prefix))
}
pub fn strings<'a>(rows: &'a [Value], prefix: &str) -> Vec<&'a str> {
    rows.iter()
        .filter(|n| n["key"].as_str().is_some_and(|k| k.starts_with(prefix)))
        .map(|n| n["text"].as_str().unwrap())
        .collect()
}
fn drag(t: f64, node: &Value, dx: f64, dy: f64) -> Value {
    let [x, y, w, h] = rect(node);
    json!({"t":t,"type":"drag","x":x+(w/2.).min(20.),"y":y+h/2.,"dx":dx,"dy":dy,"dur":0.25})
}
pub fn rect(node: &Value) -> [f64; 4] {
    std::array::from_fn(|i| node["rect"][i].as_f64().unwrap())
}

fn prefer_graph(home: &std::path::Path) {
    fs::create_dir_all(home.join(".train-o-thought")).unwrap();
    fs::write(
        home.join(".train-o-thought/app.json"),
        r#"{"show_graph":true}"#,
    )
    .unwrap();
}

fn context() {
    let defaults = Run::default();
    let opened = defaults
        .drive(
            "context-hide-ghost",
            "",
            &[typed(0.1, "A"), press(0.5, "context-dot"), typed(0.55, "X")],
            0.65,
        )
        .check("A", None, None, true)
        .measured(&["displayed fake-1", "feedback fake-1 superseded 183"]);
    assert_eq!(
        opened.nodes["context-status"]["text"],
        "context unavailable"
    );
    assert_eq!(
        basic(
            "context-resume",
            "AB",
            &[
                key(0.1, "Left"),
                cmd(0.3, "i"),
                typed(0.4, "X"),
                press(0.7, "context-dot"),
                typed(0.8, "z")
            ],
            0.9,
            "AzB"
        )
        .nodes["editor"]["selection"],
        json!([2, 2])
    );
    let draft = "Rain falls across the tracks.";
    let before_punctuation = draft.strip_suffix('.').unwrap();
    for size in ["1080x720", "390x720"] {
        let name = |phase| format!("context-{size}-{phase}");
        let home = tempfile::tempdir().unwrap();
        prefer_graph(home.path());
        let port = std::env::var("TOT_CONTEXT_PROOF_PORT").map_or(0, |p| p.parse().unwrap());
        let server = Server::new(home.path(), Mode::Context, port);
        let live = Run {
            url: Some(&server.url),
            home: Some(home.path()),
            fake: None,
            realtime: true,
            size,
            env: &[("TOT_PROOF_SOUND", "no-device")],
            ..Run::default()
        };
        let capture = |phase, events: &[Value], at, expected: &str, white| {
            Run {
                snap: Some(work().join(format!("{}.png", name(phase)))),
                video: phase == "journey" && std::env::var_os("TOT_PROOF_VIDEO").is_some(),
                ..live
            }
            .drive(name(phase), draft, events, at)
            .check(expected, None, None, white)
            .nodes
        };
        let dark = Run {
            fake: Some(" river"),
            realtime: false,
            snap: Some(work().join(format!("{}.png", name("dark")))),
            ..live
        }
        .drive(name("dark"), draft, &[cmd(0.15, "d")], 0.2)
        .check(draft, None, None, false)
        .nodes;
        assert_eq!(rect(&dark["context-mark"])[2..], [8., 8.]);
        assert_eq!(dark["context-mark"]["fill"], "#e6e6e6ff");
        assert_eq!(dark["ground"]["fill"], "#000000ff");
        assert!(!contains(&dark, "debug") && !contains(&dark, "grammar-0"));
        let inspect = [key(0.15, "Left"), press(0.28, "context-dot")];
        let n = capture("white", &inspect, 0.65, draft, true);
        assert_eq!(n["context-mark"]["fill"], "#000000ff");
        assert_eq!(n["ground"]["fill"], "#ffffffff");
        assert_eq!(n["trial-text"]["text"], "stayed just above the water.");
        assert_eq!(n["trial-seed"]["text"], "I hate Terrance Malick.");
        assert_eq!(n["budget-total"]["text"], "18 / 131,072 tokens");
        assert!(contains(&n, "budget-note"));
        assert_eq!(n["budget-fill"]["rect"][2].as_f64(), Some(2.));
        assert_eq!(n["text-tokens-1"]["text"], "8 tokens");
        let [x, y, _, _] = rect(&n["node-text:ferry.md"]);
        let req = server.requests();
        assert!((4..=5).contains(&req.len()), "{req:?}");
        for (path, body) in [
            ("/settings", Value::Null),
            ("/models", Value::Null),
            ("/context", json!({"text":before_punctuation})),
            (
                "/suggest",
                json!({"text":"I hate Terrance Malick.","tier":"fast"}),
            ),
        ] {
            assert!(req.contains(&(path.into(), body)), "{req:?}");
        }
        assert!(
            !req.iter()
                .any(|(p, _)| matches!(p.as_str(), "/displayed" | "/feedback"))
        );
        let mut settings = vec![
            drag(0.7, &n["move-text:ferry.md"], 10., 4.),
            press(1.02, "text-on-1"),
            drag(1.12, &n["text-share-1"], 83., 0.),
            press(1.55, "model-1"),
            press(1.7, "temperature-3"),
            press(1.85, "tokens-12"),
        ];
        if size == "390x720" {
            settings.insert(
                3,
                json!({"t":1.44,"type":"wheel","x":230,"y":450,"dy":-180}),
            );
        } else {
            settings.extend([
                press(2., "grammar-1"),
                press(2.15, "sound-0"),
                press(2.3, "surprise-1"),
            ]);
        }
        let mut files = vec![
            press(2.5, "open-prompt"),
            typed(2.7, "\nEnd."),
            press(3., "context-dot"),
            press(3.4, "add-text"),
            typed(3.6, "The lights stayed on."),
            press(4.2, "context-dot"),
        ];
        if size == "390x720" {
            files.insert(3, json!({"t":3.25,"type":"wheel","x":230,"y":450,"dy":180}));
        }
        let events = add(
            &inspect,
            settings.into_iter().chain(files).chain([
                press(4.65, "context-dot"),
                typed(4.85, "!"),
                key(5., "Left"),
            ]),
        );
        server.clear();
        let n = capture(
            "journey",
            &events,
            5.85,
            &format!("{before_punctuation}!."),
            false,
        );
        assert_eq!(
            n["editor"]["selection"],
            json!([draft.len() - 1, draft.len() - 1])
        );
        if size == "1080x720" {
            assert!(contains(&n, "surprise-5"));
        }
        let file = |p| fs::read_to_string(home.path().join(p)).unwrap();
        assert!(file("prompt.md").ends_with("{{draft}}\nEnd."));
        assert_eq!(file("samples/text-1.md"), "The lights stayed on.");
        assert!(
            server
                .requests()
                .iter()
                .filter(|(p, _)| p == "/rescan")
                .count()
                >= 3
        );
        let state = server.state();
        assert_eq!(state["model"], LFM);
        assert_eq!(state["tokens"], 12);
        assert_eq!(state["temperature"], 0.6);
        let text = |path| {
            state["texts"]
                .as_array()
                .unwrap()
                .iter()
                .find(|t| t["path"] == path)
                .unwrap()
        };
        assert_eq!(text("text-1.md")["on"], true);
        let winter = text("winter.txt");
        assert_eq!(winter["on"], true);
        assert!((0.30..0.72).contains(&winter["share"].as_f64().unwrap()));
        let prefs = read(home.path().join(".train-o-thought/app.json"));
        assert_eq!(prefs["positions"]["text:ferry.md"], json!([10.0, 4.0]));
        let n = capture("restored", &inspect, 0.65, draft, true);
        let label = n["model-1"]["text"].as_str().unwrap();
        assert!(label.starts_with('●') && label.ends_with(" · new"));
        assert_eq!(rect(&n["node-text:ferry.md"])[..2], [x + 10., y + 4.]);
        for key in ["temperature-3", "tokens-12"] {
            assert_eq!(n[key]["color"], "#000000ff");
        }
        if size == "1080x720" {
            assert_eq!(prefs["grammar"], true);
            assert_eq!(prefs["surprise"], true);
            assert_eq!(prefs["sound"], false);
            for key in ["grammar-1", "sound-0", "surprise-1"] {
                assert_eq!(n[key]["color"], "#000000ff");
            }
            for folder in ["fable-250", "thesis"] {
                let path = home.path().join("samples").join(folder);
                fs::create_dir(&path).unwrap();
                fs::write(path.join("voice.md"), format!("Sample from {folder}.")).unwrap();
            }
            server.clear();
            let n = live
                .drive(
                    name("duplicate-names"),
                    draft,
                    &add(
                        &inspect,
                        [
                            press(0.7, "open-text-0"),
                            typed(0.9, " Again."),
                            press(1.25, "context-dot"),
                        ],
                    ),
                    1.7,
                )
                .check(draft, None, None, true)
                .nodes;
            assert_eq!(n["move-text:fable-250/voice.md"]["text"], "fable-250");
            assert_eq!(n["move-text:thesis/voice.md"]["text"], "thesis");
            assert!(file("samples/ferry.md").ends_with(" Again."));
        }
        println!("{size}: context journey passed");
    }
    for size in ["1080x720", "390x720"] {
        let home = tempfile::tempdir().unwrap();
        prefer_graph(home.path());
        let server = Server::new(home.path(), Mode::Models, 0);
        let view = |phase, events: &[Value], end| {
            let name = format!("models-{size}-{phase}");
            Run {
                url: Some(&server.url),
                home: Some(home.path()),
                fake: None,
                realtime: true,
                size,
                snap: Some(work().join(format!("{name}.png"))),
                env: &[("TOT_PROOF_SOUND", "no-device")],
                ..Run::default()
            }
            .drive(
                name,
                draft,
                &add(&[cmd(0.2, "i")], events.iter().cloned()),
                end,
            )
            .check(draft, None, None, true)
            .nodes
        };
        let starts = |n: &Value, i, mark| {
            n[format!("model-{i}")]["text"]
                .as_str()
                .unwrap()
                .starts_with(mark)
        };
        let n = view("available", &[], 0.65);
        assert!(starts(&n, 0, '●') && starts(&n, 2, '↓'));
        assert!(
            n["model-4"]["text"]
                .as_str()
                .unwrap()
                .contains("diffusion · Dream 7B")
        );
        assert!(
            n["model-3"]["text"]
                .as_str()
                .unwrap()
                .contains("words · Gemma E2B")
        );
        let get = [press(0.65, "model-2")];
        let n = view("downloading", &get, 0.97);
        assert!(starts(&n, 2, '…') && rect(&n["model-progress-2"])[2] > 20.);
        assert!(
            server
                .requests()
                .contains(&("/models/download".into(), json!({"id":LFM})))
        );
        assert_eq!(server.state()["model"], BASE);
        server.wait_installed(LFM);
        let n = view("installed", &get, 1.02);
        assert!(starts(&n, 2, '●') && contains(&n, "model-delete-2"));
        assert_eq!(server.state()["model"], LFM);
        let n = view("confirm", &[press(0.65, "model-delete-2")], 0.9);
        assert_eq!(n["model-delete-2"]["text"], "×?");
        assert!(starts(&n, 2, '●'));
        assert!(!server.requests().iter().any(|(p, _)| p == "/models/delete"));
        let n = view(
            "removed",
            &[press(0.65, "model-delete-2"), press(0.85, "model-delete-2")],
            1.15,
        );
        assert!(starts(&n, 2, '↓') && !contains(&n, "model-delete-2"));
        assert!(
            server
                .requests()
                .contains(&("/models/delete".into(), json!({"id":LFM})))
        );
        let n = view("retry", &[press(0.65, "model-3")], 1.6);
        assert!(
            starts(&n, 3, '↓')
                && n["model-error"]["text"]
                    .as_str()
                    .unwrap()
                    .contains("interrupted")
        );
        let n = view("words-installed", &[press(0.65, "model-3")], 1.6);
        assert!(starts(&n, 3, '○') && contains(&n, "model-delete-3"));
        println!("{size}: model download, selection, deletion and retry passed");
    }
}

fn completion() {
    let defaults = Run::default();
    defaults
        .drive("partial", "", &[typed(0.1, "A"), typed(0.49, " r")], 0.65)
        .check("A r", None, Some("iver"), false);
    basic(
        "undo",
        "",
        &[typed(0.1, "A"), key(0.5, "Tab"), cmd(0.6, "z")],
        0.69,
        "A",
    );
    // Escape dismisses the ghost without blurring the editor or turning into navigation.
    basic(
        "dismiss",
        "",
        &[typed(0.1, "A"), key(0.5, "Escape"), typed(0.8, "B")],
        0.85,
        "AB",
    );
    basic(
        "midline",
        "AB",
        &[key(0.1, "Left"), typed(0.2, "x")],
        0.8,
        "AxB",
    );
    basic(
        "move",
        "",
        &[typed(0.1, "AB"), key(0.5, "Left")],
        0.65,
        "AB",
    );
    basic(
        "eol",
        "A\nB",
        &[
            key(0.1, "Left"),
            key(0.15, "Left"),
            typed(0.2, "x"),
            key(0.6, "Tab"),
        ],
        0.67,
        "Ax river\nB",
    );
    let lines = "A\n".repeat(48);
    let n = defaults
        .drive("scroll", &lines, &[typed(0.4, "B")], 0.9)
        .check(&format!("{lines}B"), None, Some(" river"), false)
        .nodes;
    assert!((0. ..=240.).contains(&rect(&n["caret"])[1]) && !contains(&n, "debug"));
    for (mode, switch) in [
        ("default", vec![]),
        ("off", vec![press(0.55, "sound-toggle")]),
        (
            "on-again",
            vec![press(0.55, "sound-toggle"), press(0.95, "sound-toggle")],
        ),
        (
            "no-device",
            vec![press(0.55, "sound-toggle"), press(0.95, "sound-toggle")],
        ),
        (
            "palette",
            vec![
                press(0.36, "sound-rough"),
                press(0.5, "sound-toggle"),
                press(0.66, "sound-warm"),
                press(0.95, "sound-toggle"),
            ],
        ),
    ] {
        let no_device = mode == "no-device";
        let events = add(
            &[cmd(0.1, "i"), settings_end(0.15)],
            switch.into_iter().chain([
                press(1.2, "context-dot"),
                typed(1.37, "A trainx"),
                key(1.63, "Backspace"),
                key(1.73, "Enter"),
                typed(1.85, "Again."),
                key(2.27, "Tab"),
            ]),
        );
        let expected = "A train\nAgain. The lights went out.";
        let cap = Run {
            fake: Some(" The lights went out."),
            realtime: no_device,
            env: if no_device {
                &[("TOT_PROOF_SOUND", "no-device")]
            } else {
                &[("TOT_PROOF_SOUND", "trace")]
            },
            ..Run::default()
        }
        .drive(format!("sound-{mode}"), "", &events, 2.4)
        .check(expected, None, None, false);
        assert!(!prefixed(&cap.nodes, "seal-"));
        assert_eq!(
            cap.nodes["editor"]["selection"],
            json!([expected.len(), expected.len()])
        );
        match mode {
            "no-device" => assert!(cap.log.contains("tot-sound no output device")),
            "off" => assert_eq!(cap.cues(), ["SettingsIn"]),
            "on-again" => assert_eq!(cap.cues(), ["SettingsIn", "ToggleOn", "SettingsOut"]),
            "palette" => {
                let cues: Vec<_> = cap
                    .log
                    .lines()
                    .filter_map(|line| line.strip_prefix("tot-palette "))
                    .collect();
                assert_eq!(
                    cues,
                    [
                        "warm SettingsIn",
                        "rough ToggleOff",
                        "warm ToggleOn",
                        "warm SettingsOut"
                    ]
                );
            }
            _ => assert_eq!(cap.cues(), ["SettingsIn", "SettingsOut"]),
        }
    }
    if std::env::var("TOT_PROOF_TAB_LATENCY").as_deref() == Ok("1") {
        let events = [
            typed(0.4, "A"),
            key(0.82, "Tab"),
            cmd(1., "i"),
            settings_end(1.05),
            press(1.1, "sound-toggle"),
            press(1.2, "context-dot"),
            typed(1.3, "."),
            key(1.72, "Tab"),
            cmd(1.85, "i"),
            settings_end(1.9),
            press(2., "sound-toggle"),
            press(2.1, "context-dot"),
            typed(2.6, "."),
            key(3.03, "Tab"),
        ];
        let cap = Run {
            realtime: true,
            env: &[("TOT_PROOF_SOUND", "live")],
            ..Run::default()
        }
        .drive("sound-live", "", &events, 3.5)
        .check("A river. river. river", None, None, false);
        let times: Vec<_> = cap
            .log
            .lines()
            .filter_map(|l| l.strip_prefix("tot-sound tab-to-buffer "))
            .collect();
        assert_eq!(times.len(), 2);
        assert!(
            times
                .iter()
                .all(|l| l.split_whitespace().next().unwrap().parse::<f64>().unwrap() < 15.)
        );
        println!("{times:?}");
    }
    let sentence = "We were walking at the river.";
    let hover = point(0.2, "move", 282., 126.);
    let click = point(0.4, "click", 282., 126.);
    let n = basic(
        "hover",
        sentence,
        std::slice::from_ref(&hover),
        0.3,
        sentence,
    )
    .nodes;
    let [x, _, w, h] = rect(&n["word-underline"]);
    assert!((x - 261.6).abs() < 1. && (w - 71.4).abs() < 1. && h == 1.);
    let opened = [hover.clone(), click.clone()];
    let cap = Run {
        snap: Some(work().join("words.png")),
        ..Run::default()
    }
    .drive("words", sentence, &opened, 1.6)
    .check(sentence, None, None, false);
    assert_eq!(
        strings(&cap.ordered, "label-"),
        ["walking", "waiting", "standing", "sitting"]
    );
    assert_eq!(strings(&cap.ordered, "index-"), ["2%", "16%", "3%", "<1%"]);
    let down = add(&opened, [key(0.6, "Down")]);
    let cap = Run {
        env: &[("TOT_PROOF_SOUND", "trace")],
        ..Run::default()
    }
    .drive("keep", sentence, &add(&down, [key(0.8, "Enter")]), 1.1)
    .check(&sentence.replace("walking", "waiting"), None, None, false);
    assert_eq!(cap.cues(), ["Word", "WordPick", "WordKeep"]);
    let restored = basic(
        "restore",
        sentence,
        &add(&down, [key(0.8, "Escape")]),
        1.1,
        sentence,
    );
    assert!(!contains(&restored.nodes, "word-list"));
    let cap = Run {
        snap: Some(work().join("surprise.png")),
        ..Run::default()
    }
    .drive("surprise", sentence, &[cmd(0.3, "p")], 1.)
    .check(sentence, None, None, false);
    assert_eq!(cap.nodes["surprise-19"]["text"], "50%");
    basic(
        "word-undo",
        sentence,
        &add(&down, [key(0.8, "Enter"), cmd(0.95, "z")]),
        1.1,
        sentence,
    );
    basic(
        "word-type",
        sentence,
        &add(&down, [typed(0.8, "x")]),
        1.,
        "We were waxlking at the river.",
    );
    basic(
        "choice-click",
        sentence,
        &add(&opened, [press(0.8, "choice-2")]),
        1.,
        &sentence.replace("walking", "standing"),
    );
    assert!(contains(
        &basic(
            "direct-click",
            sentence,
            std::slice::from_ref(&click),
            0.6,
            sentence
        )
        .nodes,
        "word-list"
    ));
    let n = basic(
        "drag-word",
        sentence,
        &[json!({"t":0.2,"type":"drag","x":282,"y":126,"dx":50,"dur":0.3})],
        0.7,
        sentence,
    )
    .nodes;
    assert!(!contains(&n, "word-list"));
    assert_eq!(n["editor"]["selection"], json!([10, 15]));
    assert!(!contains(
        &basic(
            "outside",
            sentence,
            &add(&down, [point(0.8, "click", 590., 150.)]),
            1.,
            sentence
        )
        .nodes,
        "word-list"
    ));
    assert_eq!(
        basic(
            "unicode",
            "Über déjà-vu",
            &[point(0.3, "click", 263., 126.)],
            0.6,
            "Über déjà-vu"
        )
        .nodes["label-0"]["text"],
        "déjà-vu"
    );
    let display = "displayed fake-1";
    for (name, action, expected, feedback) in [
        ("tab", key(0.5, "Tab"), "A river", "tab 183"),
        ("typed", typed(0.5, " river"), "A river", "typed 283"),
        ("escape", key(0.5, "Escape"), "A", "escape 183"),
        ("deviated", typed(0.5, "X"), "AX", "deviated 183"),
        ("caret", key(0.5, "Left"), "A", "deviated 183"),
    ] {
        basic(
            &format!("measure-{name}"),
            "",
            &[typed(0.1, "A"), action],
            0.65,
            expected,
        )
        .measured(&[display, &format!("feedback fake-1 {feedback}")]);
    }
    basic(
        "measure-word",
        sentence.strip_suffix('.').unwrap(),
        &[typed(0.1, "."), hover, click],
        0.65,
        sentence,
    )
    .measured(&[display, "feedback fake-1 superseded 83"]);
    basic(
        "measure-blur",
        "",
        &[typed(0.1, "A"), json!({"t":0.5,"focus":false})],
        0.7,
        "A",
    )
    .measured(&[display, "feedback fake-1 superseded 183"]);
    basic(
        "measure-quit",
        "",
        &[typed(0.1, "A"), json!({"t":0.5,"quit_request":true})],
        0.7,
        "A",
    )
    .measured(&[display, "feedback fake-1 superseded 167"]);
    let home = tempfile::tempdir().unwrap();
    let server = Server::new(home.path(), Mode::Late, 0);
    let cap = Run {
        fake: None,
        url: Some(&server.url),
        realtime: true,
        ..Run::default()
    }
    .drive(
        "measure-stale",
        "A",
        &[typed(0.1, "B"), key(0.5, "Left")],
        1.,
    )
    .check("AB", None, None, false);
    assert_eq!(
        server
            .requests()
            .into_iter()
            .filter(|(p, _)| !matches!(p.as_str(), "/surprise" | "/models"))
            .collect::<Vec<_>>(),
        [("/suggest".into(), json!({"text":"AB","tier":"fast"}))]
    );
    assert_eq!(cap.nodes["editor"]["selection"], json!([1, 1]));
    println!(
        "Headless editor checks passed (completion, lifecycle, word choice, surprise and sound)"
    );
}
