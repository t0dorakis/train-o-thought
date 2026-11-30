use crate::{
    checks::rect,
    fixture::{Mode, Server},
    replay::*,
};
use serde_json::{Value, json};

fn wheel(t: f64, dy: f64) -> Value {
    json!({"t":t,"type":"wheel","x":300,"y":215,"dy":dy})
}

fn attempts(t: f64) -> [Value; 5] {
    [
        key(t, "PageDown"),
        key(t + 0.05, "End"),
        json!({"t":t+0.1,"type":"wheel","x":300,"y":215,"dy":-120,"precise":false,"notch":true}),
        json!({"t":t+0.35,"type":"scroll","x":300,"y":215,"dy":-950,"dur":0.2}),
        wheel(t + 0.6, 3000.),
    ]
}

pub fn check() {
    let run = Run {
        fake: Some(""),
        ..Run::default()
    };
    let edit = |name, draft, events: &[Value], at| {
        run.drive(format!("scroll/{name}"), draft, events, at)
            .check(draft, None, None, false)
            .nodes
    };
    // At 720 points, 21 lines fit below the 112-point top margin. Go past the
    // typewriter's follow line without creating any scroll range.
    let short = format!("{}Last line.", "The ferry left.\n".repeat(20));
    let tries = attempts(0.2);
    for (name, at) in [
        ("keys", 0.27),
        ("wheel", 0.5),
        ("swipe", 0.7),
        ("reverse", 0.95),
    ] {
        let n = edit(name, &short, &tries, at);
        assert_eq!(rect(&n["editor"])[1], 112., "{name}");
    }

    // The same text becomes scrollable when the viewport shrinks. At the end,
    // all that's below the field is the existing typewriter bottom margin.
    let shrink = json!({"t":0.2,"type":"resize","dw":0,"dh":-240,"dur":0.3});
    let end = [shrink, wheel(0.65, -4000.), wheel(0.8, -4000.)];
    let n = edit("shrink-end", &short, &end, 0.95);
    let [_, y, _, height] = rect(&n["editor"]);
    assert_eq!(height, 21. * 28.);
    assert!(y < 0.);
    assert_eq!(y + height, 480. - (480. * 2. / 3. - 28.));
    let grow = add(
        &end,
        [json!({"t":1.,"type":"resize","dw":0,"dh":240,"dur":0.3})],
    );
    let n = edit("grow-reset", &short, &grow, 1.4);
    assert_eq!(rect(&n["viewport"])[3], 720.);
    assert_eq!(rect(&n["editor"])[1], 112.);
    let n = edit("grow-pinned", &short, &add(&grow, attempts(1.45)), 2.15);
    assert_eq!(rect(&n["editor"])[1], 112.);

    // Resizing width alone can also make the same text overflow by wrapping.
    let wrapped = "The ferry left before the lights came on.\n".repeat(14);
    let narrow = [
        json!({"t":0.2,"type":"resize","dw":-660,"dh":0,"dur":0.3}),
        wheel(0.65, -4000.),
    ];
    let n = edit("wrap-end", &wrapped, &narrow, 0.85);
    let [_, y, _, height] = rect(&n["editor"]);
    assert_eq!(y + height, 720. - (720. * 2. / 3. - 28.));
    let widen = add(
        &narrow,
        [json!({"t":0.9,"type":"resize","dw":660,"dh":0,"dur":0.3})],
    );
    let n = edit("unwrap-reset", &wrapped, &widen, 1.3);
    assert_eq!(rect(&n["editor"])[1], 112.);

    let long = format!("{}Last line.", "The ferry left.\n".repeat(47));
    let far = [wheel(0.2, -4000.), wheel(0.5, -4000.)];
    let n = edit("long-end", &long, &far, 0.7);
    let [_, y, _, height] = rect(&n["editor"]);
    assert_eq!(y + height, 720. - (720. * 2. / 3. - 28.));
    let n = edit("long-start", &long, &add(&far, [wheel(0.8, 4000.)]), 1.);
    assert_eq!(rect(&n["editor"])[1], 112.);

    let home = tempfile::tempdir().unwrap();
    let server = Server::new(home.path(), Mode::Models, 0);
    let run = Run {
        url: Some(&server.url),
        home: Some(home.path()),
        realtime: true,
        fake: None,
        ..run
    };
    for (menu, path) in [
        ("open-prompt", "prompt.md"),
        ("open-text-0", "samples/ferry.md"),
    ] {
        let text = std::fs::read_to_string(home.path().join(path)).unwrap();
        let open = [
            cmd(0.2, "i"),
            json!({"t":0.55,"type":"wheel","x":180,"y":540,"dy":-400}),
            press(0.95, menu),
        ];
        let n = run
            .drive(
                format!("scroll/{menu}"),
                "Draft.",
                &add(&open, attempts(1.2)),
                1.75,
            )
            .check("Draft.", Some(&text), None, false)
            .nodes;
        assert_eq!(rect(&n["editor"])[1], 112., "{menu}");
    }
    println!("editor scroll limits, resize and settings documents passed");
}
