use crate::{checks::contains, replay::*};
use serde_json::{Value, json};
use std::{collections::BTreeSet, fs};

fn marks(nodes: &Value) -> BTreeSet<(usize, usize)> {
    nodes
        .as_object()
        .unwrap()
        .keys()
        .filter_map(|k| {
            let mut ids = k.strip_prefix("grammar-mark-")?.split('-');
            Some((ids.next()?.parse().unwrap(), ids.next()?.parse().unwrap()))
        })
        .collect()
}

pub fn check() {
    let run = Run {
        fake: Some(""),
        ..Run::default()
    };
    let case = |name, initial, events: &[Value], at, expected, rendered| {
        run.drive(format!("grammar-{name}"), initial, events, at)
            .check(expected, rendered, None, false)
            .nodes
    };
    let errors = "This is an test. Their is a problem with the the car.";
    let original = format!("{errors}\n");
    let original = original.as_str();
    let fixed = original.replace("an test", "a test");
    let expected = BTreeSet::from([(8, 10), (17, 22), (41, 48)]);
    assert!(marks(&case("default-off", original, &[], 0.25, original, None)).is_empty());
    let checked = [cmd(0.1, "g"), mark(0.7)];
    let panel_on = [
        cmd(0.1, "i"),
        settings_end(0.15),
        press(0.25, "grammar-toggle"),
        press(0.4, "context-dot"),
        mark(1.),
    ];
    assert_eq!(
        marks(&case("switch-on", original, &panel_on, 1.1, original, None)),
        expected
    );
    assert!(
        marks(&case(
            "switch-off",
            original,
            &add(
                &panel_on,
                [
                    cmd(1.1, "i"),
                    settings_end(1.15),
                    press(1.2, "grammar-toggle"),
                    press(1.3, "context-dot")
                ]
            ),
            1.4,
            original,
            None
        ))
        .is_empty()
    );
    assert!(
        marks(&case(
            "shortcut-off",
            original,
            &add(&checked, [cmd(0.8, "g")]),
            1.,
            original,
            None
        ))
        .is_empty()
    );
    assert_eq!(
        marks(&case("caret-line", errors, &checked, 0.8, errors, None)),
        expected
    );
    let typo_s = format!("{errors} Teh");
    let typo = typo_s.as_str();
    assert_eq!(
        marks(&case("caret-word", typo, &checked, 0.8, typo, None)),
        expected
    );
    let away = add(&checked, (0..5).map(|i| key(0.8 + i as f64 * 0.02, "Left")));
    let mut with_typo = expected.clone();
    with_typo.insert((errors.len() + 1, typo.len()));
    assert_eq!(
        marks(&case("caret-leaves", typo, &away, 1., typo, None)),
        with_typo
    );
    assert_eq!(
        marks(&case(
            "caret-returns",
            typo,
            &add(&away, [key(1., "Right"), key(1.02, "Right")]),
            1.1,
            typo,
            None
        )),
        expected
    );
    assert_eq!(
        marks(&case(
            "typed",
            errors,
            &add(&checked, [typed(0.8, " Teh"), mark(1.6)]),
            1.7,
            typo,
            None
        )),
        expected
    );
    let click = point(1.5, "click", 272., 126.);
    let n = case(
        "open-caret-line",
        errors,
        &add(&checked, [click.clone()]),
        1.7,
        errors,
        None,
    );
    assert_eq!(
        n["grammar-message"]["text"],
        "incorrect indefinite article."
    );
    let home = tempfile::tempdir().unwrap();
    let prefs = home.path().join(".train-o-thought");
    fs::create_dir(&prefs).unwrap();
    fs::write(
        prefs.join("app.json"),
        json!({"grammar":true,"surprise":true}).to_string(),
    )
    .unwrap();
    let n = Run {
        home: Some(home.path()),
        fake: Some(""),
        ..Run::default()
    }
    .drive("grammar-restored", errors, &[mark(0.7)], 0.8)
    .check(errors, None, None, false)
    .nodes;
    assert_eq!(marks(&n), expected);
    assert!(contains(&n, "surprise-8"));
    let n = case(
        "spans",
        original,
        &[cmd(0.1, "g"), cmd(0.2, "p"), mark(1.)],
        1.1,
        original,
        None,
    );
    assert_eq!(marks(&n), expected);
    assert!(contains(&n, "surprise-8"));
    assert_eq!(n["grammar-mark-8-10-0"]["rect"][3].as_f64(), Some(1.));
    let prefix = "Über den Fluss geht sie zu Fuß, und es ist noch dunkel.\n\n";
    let multi = format!("{prefix}{errors}\n\n```\nThis is an test.\n```\n");
    assert_eq!(
        marks(&case(
            "language-and-markdown",
            &multi,
            &checked,
            0.8,
            &multi,
            None
        )),
        expected
            .iter()
            .map(|(a, b)| (a + prefix.len(), b + prefix.len()))
            .collect()
    );
    let open = add(&checked, [click]);
    let n = case("open", original, &open, 1.7, original, None);
    assert_eq!(
        n["grammar-message"]["text"],
        "incorrect indefinite article."
    );
    assert_eq!(n["label-0"]["text"], "a");
    assert_eq!(n["label-1"]["text"], "an");
    assert_eq!(n["label-1"]["color"], "#e6e6e6ff");
    assert!(!contains(
        &case(
            "dotted-hover",
            original,
            &add(&checked, [point(1.5, "move", 272., 126.)]),
            1.7,
            original,
            None
        ),
        "word-underline"
    ));
    let preview = add(&open, [key(1.8, "Down")]);
    case("preview", original, &preview, 2., original, Some(&fixed));
    case(
        "escape",
        original,
        &add(&preview, [key(2.1, "Escape")]),
        2.3,
        original,
        None,
    );
    case(
        "unchanged-enter",
        original,
        &add(&open, [key(1.8, "Enter")]),
        2.,
        original,
        None,
    );
    let keep = add(&preview, [key(2.1, "Enter")]);
    case("enter", original, &keep, 2.3, &fixed, None);
    case(
        "undo",
        original,
        &add(&keep, [cmd(2.4, "z")]),
        2.65,
        original,
        None,
    );
    case(
        "click",
        original,
        &add(&open, [press(1.8, "choice-0")]),
        2.,
        &fixed,
        None,
    );
    println!("Harper grammar headless checks passed");
}
