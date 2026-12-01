use crate::{
    checks::{contains, rect},
    fixture::{BASE, DREAM, LFM, Mode, Server},
    replay::*,
};
use serde_json::{Value, json};

fn wheel(t: f64, dy: f64) -> Value {
    json!({"t":t,"type":"wheel","x":180,"y":540,"dy":dy})
}

const DRAFT: &str = "Rain falls across the tracks.";

fn sheet(
    server: &Server,
    home: &std::path::Path,
    size: &str,
    phase: &str,
    events: &[Value],
    at: f64,
) -> Value {
    let name = format!("settings-{size}-{phase}");
    Run {
        url: Some(&server.url),
        home: Some(home),
        fake: None,
        realtime: true,
        size,
        snap: Some(work().join(format!("{name}.png"))),
        env: &[("TOT_PROOF_SOUND", "no-device")],
        ..Run::default()
    }
    .drive(
        name,
        DRAFT,
        &add(&[cmd(0.2, "i")], events.iter().cloned()),
        at,
    )
    .check(DRAFT, None, None, true)
    .nodes
}

pub fn check() {
    for size in ["1080x720", "390x720"] {
        let narrow = size.starts_with("390");
        let home = tempfile::tempdir().unwrap();
        let server = Server::new(home.path(), Mode::Models, 0);
        let capture =
            |phase, events: &[Value], at| sheet(&server, home.path(), size, phase, events, at);
        let opening = capture("ready", &[], 0.7);
        for key in [
            "download-queue",
            "feature-tab",
            "feature-words",
            "feature-rewrite",
            "your-voice",
            "fine-tune",
            "sound-warm",
            "sound-rough",
            "agent-draft-read-toggle",
            "budget-total",
            "show-graph",
            "get-rewrite",
            "get-surprise",
        ] {
            assert!(contains(&opening, key), "{size}: {key}");
        }
        assert_eq!(opening["sound-warm"]["fill"], "#000000ff");
        assert_ne!(opening["sound-rough"]["fill"], "#000000ff");
        let [x, y, w, _] = rect(&opening["feature-tab"]);
        let [wx, wy, ..] = rect(&opening["feature-words"]);
        if narrow {
            assert_eq!(wx, x);
            assert!(wy > y);
        } else {
            assert!(wx >= x + w);
            assert_eq!(wy, y);
        }

        let get = format!("get-{LFM}");
        let n = capture("progress", &[press(0.65, &get)], 0.95);
        assert!(rect(&n[format!("progress-{LFM}")])[2] > 20.);
        assert!(
            server
                .requests()
                .contains(&("/models/download".into(), json!({"id":LFM})))
        );
        server.wait_installed(LFM);
        server.clear();
        let n = capture("use", &[press(0.65, &format!("use-{LFM}"))], 0.95);
        assert!(!contains(&n, &format!("use-{LFM}")));
        assert_eq!(server.state()["model"], LFM);
        assert!(
            server
                .requests()
                .contains(&("/settings".into(), json!({"model":LFM})))
        );
        server.clear();
        let arm = format!("remove-{LFM}");
        let n = capture("confirm", &[press(0.65, &arm)], 0.95);
        assert!(contains(&n, &format!("remove-yes-{LFM}")));
        assert!(
            !server
                .requests()
                .iter()
                .any(|(path, _)| path == "/models/delete")
        );
        let n = capture(
            "keep",
            &[
                press(0.65, &arm),
                press(0.85, &format!("remove-keep-{LFM}")),
            ],
            1.15,
        );
        assert!(!contains(&n, &format!("remove-yes-{LFM}")));
        assert!(
            !server
                .requests()
                .iter()
                .any(|(path, _)| path == "/models/delete")
        );
        let n = capture(
            "removed",
            &[press(0.65, &arm), press(0.85, &format!("remove-yes-{LFM}"))],
            1.15,
        );
        assert!(contains(&n, &get));
        assert!(
            server
                .requests()
                .contains(&("/models/delete".into(), json!({"id":LFM})))
        );

        let voice_scroll = if narrow { -1000. } else { -400. };
        let n = capture(
            "voice",
            &[
                wheel(0.55, voice_scroll),
                press(0.85, "text-on-1"),
                press(1.1, "open-prompt"),
                typed(1.35, "\nEnd."),
                press(1.65, "context-dot"),
            ],
            2.05,
        );
        assert!(contains(&n, "settings-sheet"));
        assert!(server.state()["texts"][1]["on"] == true);
        assert!(
            std::fs::read_to_string(home.path().join("prompt.md"))
                .unwrap()
                .ends_with("{{draft}}\nEnd.")
        );

        let n = capture(
            "tuned",
            &[
                wheel(0.6, -3000.),
                wheel(0.8, if narrow { 100. } else { 0. }),
                press(0.95, "grammar-toggle"),
                press(1.1, "sound-toggle"),
                press(1.25, "temperature-4"),
                press(1.45, "tokens-12"),
                press(1.65, "sound-rough"),
                wheel(1.8, -3000.),
                press(2.05, "agent-draft-read-toggle"),
            ],
            2.25,
        );
        let prefs = read(home.path().join(".train-o-thought/app.json"));
        assert_eq!(prefs["grammar"], true);
        assert_eq!(prefs["sound"], false);
        assert_eq!(prefs["sound_palette"], "rough");
        assert_eq!(prefs["agent_draft_read"], true);
        assert_eq!(n["sound-rough"]["fill"], "#000000ff");
        let restored = capture("palette-restored", &[wheel(0.6, -3000.)], 0.95);
        assert_eq!(restored["sound-rough"]["fill"], "#000000ff");
        assert_ne!(restored["sound-warm"]["fill"], "#000000ff");
        assert_ne!(restored["sound-toggle"]["fill"], "#000000ff");
        assert_eq!(restored["agent-draft-read-toggle"]["fill"], "#000000ff");
        assert_eq!(server.state()["temperature"], 0.8);
        assert_eq!(server.state()["tokens"], 12);
        assert!(contains(&n, "show-graph"));
        let n = capture(
            "graph",
            &[wheel(0.6, -3000.), press(0.95, "show-graph")],
            1.25,
        );
        assert!(contains(&n, "context-graph") && !contains(&n, "settings-sheet"));
        let n = capture("sheet-again", &[press(0.65, "show-graph")], 0.95);
        assert!(contains(&n, "settings-sheet") && !contains(&n, "context-graph"));

        let home = tempfile::tempdir().unwrap();
        let server = Server::new(home.path(), Mode::Installs, 0);
        let n = sheet(&server, home.path(), size, "first-launch", &[], 0.7);
        assert!(contains(&n, &format!("progress-{BASE}")));
        assert!(
            !contains(&n, "get-words"),
            "Words share the active transfer"
        );
        drop(server);
        let home = tempfile::tempdir().unwrap();
        let server = Server::new(home.path(), Mode::Installs, 0);
        let mut get_rewrite = if narrow {
            vec![
                wheel(0.57, -500.),
                press(0.87, "get-rewrite"),
                wheel(1.02, 1800.),
            ]
        } else {
            vec![press(0.76, "get-rewrite")]
        };
        let cancel = format!("cancel-{DREAM}");
        get_rewrite.extend([press(1.42, &cancel), press(1.66, &format!("cancel-{BASE}"))]);
        let n = sheet(&server, home.path(), size, "cancelled", &get_rewrite, 2.);
        assert!(!contains(&n, &cancel) && !contains(&n, &format!("cancel-{BASE}")));
        for id in [DREAM, BASE] {
            assert!(
                server
                    .requests()
                    .contains(&("/models/cancel".into(), json!({"id":id})))
            );
        }
        println!(
            "{size}: feature sheet, choices, confirmations, automatic transfer, queue and cancel passed"
        );
    }
}
