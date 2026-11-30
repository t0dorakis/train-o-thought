use crate::{
    checks::{contains, rect},
    fixture::{Mode, Server},
    replay::*,
};
use serde_json::{Value, json};
use std::fs;

fn arrow(nodes: &Value, dark: bool) {
    assert_eq!(rect(&nodes["back"]), [8., 28., 32., 28.]);
    assert_eq!(nodes["back-glyph"]["text"], "←");
    assert_eq!(
        nodes["back-glyph"]["color"],
        if dark { "#e6e6e6ff" } else { "#000000ff" }
    );
}

pub fn check() {
    const DRAFT: &str = "Rain falls across the tracks.";
    for size in ["1080x720", "390x720"] {
        let home = tempfile::tempdir().unwrap();
        let server = Server::new(home.path(), Mode::Models, 0);
        let run = Run {
            url: Some(&server.url),
            home: Some(home.path()),
            fake: None,
            realtime: true,
            size,
            env: &[("TOT_PROOF_SOUND", "trace")],
            ..Run::default()
        };
        let capture = |name: &str, events: &[Value], at| {
            let _ = fs::remove_file(home.path().join(".train-o-thought/app.json"));
            let name = format!("navigation/{size}-{name}");
            Run {
                snap: Some(work().join(format!("{name}.png"))),
                video: name.ends_with("-journey") && std::env::var_os("TOT_PROOF_VIDEO").is_some(),
                ..run
            }
            .drive(name, DRAFT, events, at)
        };
        let open = [cmd(0.2, "i")];
        let sheet = capture("sheet", &open, 0.6)
            .check(DRAFT, None, None, true)
            .nodes;
        arrow(&sheet, false);
        let voice_scroll = if size.starts_with("390") {
            -1000.
        } else {
            -400.
        };
        let voice = add(
            &open,
            [json!({"t":0.55,"type":"wheel","x":180,"y":540,"dy":voice_scroll})],
        );
        let before = capture("scrolled-sheet", &voice, 0.88)
            .check(DRAFT, None, None, true)
            .nodes;
        assert!(rect(&before["open-prompt"])[1] < rect(&sheet["open-prompt"])[1]);
        arrow(&before, false);

        let menus = [
            ("prompt", "open-prompt", "prompt.md"),
            ("sample", "open-text-0", "samples/ferry.md"),
            ("new-text", "add-text", "samples/text-1.md"),
        ];
        for (name, target, path) in menus {
            let events = add(&voice, [press(0.95, target)]);
            let path = home.path().join(path);
            if name == "prompt" {
                let n = capture(name, &events, 1.2)
                    .check(
                        DRAFT,
                        Some(&fs::read_to_string(&path).unwrap()),
                        None,
                        false,
                    )
                    .nodes;
                arrow(&n, true);
            }
            for (method, back) in [
                ("arrow", press(1.6, "back")),
                ("esc", key(1.6, "Escape")),
                ("cmd-bracket", cmd(1.6, "[")),
            ] {
                let original = fs::read_to_string(&path).unwrap_or_default();
                let returned = capture(
                    &format!("{name}-{method}"),
                    &add(&events, [typed(1.2, " End."), back]),
                    2.0,
                )
                .check(DRAFT, None, None, true);
                assert_eq!(returned.cues().last(), Some(&"Back"));
                let expected = format!("{original} End.");
                assert_eq!(fs::read_to_string(&path).unwrap(), expected);
                // Adding a sample grows the rows below the voice heading.
                assert_eq!(
                    rect(&returned.nodes["your-voice"])[1],
                    rect(&before["your-voice"])[1]
                );
                if original.is_empty() {
                    fs::remove_file(&path).unwrap();
                } else {
                    fs::write(&path, original).unwrap();
                }
            }
        }

        let bottom = add(&open, [settings_end(0.55)]);
        let n = capture("sheet-bottom", &bottom, 0.85)
            .check(DRAFT, None, None, true)
            .nodes;
        let graph = add(&bottom, [press(0.95, "show-graph")]);
        let g = capture("graph", &graph, 1.25)
            .check(DRAFT, None, None, true)
            .nodes;
        assert!(contains(&g, "context-graph"));
        arrow(&g, false);
        // The graph has its own document routes and remembers its scroll, too.
        let scrolled_graph = add(
            &graph,
            [json!({"t":1.28,"type":"wheel","x":180,"y":540,"dy":-96})],
        );
        let scrolled = capture("graph-scrolled", &scrolled_graph, 1.65)
            .check(DRAFT, None, None, true)
            .nodes;
        if size.starts_with("390") {
            assert!(rect(&scrolled["context-graph"])[1] < rect(&g["context-graph"])[1]);
        }
        let graph_file = add(
            &scrolled_graph,
            [press(1.72, "open-prompt"), press(2.05, "back")],
        );
        let returned = capture("graph-document-arrow", &graph_file, 2.45)
            .check(DRAFT, None, None, true)
            .nodes;
        assert!(contains(&returned, "context-graph"));
        assert_eq!(
            rect(&returned["context-graph"])[1],
            rect(&scrolled["context-graph"])[1]
        );
        let journey = add(&graph_file, [cmd(2.55, "["), key(2.95, "Escape")]);
        let returned = capture("journey", &journey, 3.25)
            .check(DRAFT, None, None, false)
            .nodes;
        assert!(!contains(&returned, "back"));
        for (method, back) in [
            ("arrow", press(1.35, "back")),
            ("esc", key(1.35, "Escape")),
            ("cmd-bracket", cmd(1.35, "[")),
        ] {
            let returned = capture(&format!("graph-{method}"), &add(&graph, [back]), 1.65)
                .check(DRAFT, None, None, true)
                .nodes;
            assert!(contains(&returned, "settings-sheet"));
            assert!(!contains(&returned, "context-graph"));
            assert_eq!(rect(&returned["show-graph"]), rect(&n["show-graph"]));
            let returned = capture(
                &format!("writing-{method}"),
                &[
                    typed(0.05, "!"),
                    key(0.12, "Left"),
                    cmd(0.25, "i"),
                    match method {
                        "arrow" => press(0.65, "back"),
                        "esc" => key(0.65, "Escape"),
                        _ => cmd(0.65, "["),
                    },
                    cmd(0.95, "z"),
                ],
                1.1,
            )
            .check(DRAFT, None, None, false);
            assert_eq!(returned.cues(), ["SettingsIn", "Back"]);
            assert!(!contains(&returned.nodes, "back"));
        }
        println!("{size}: back arrow, Esc and Cmd+[ navigation passed");
    }
}
