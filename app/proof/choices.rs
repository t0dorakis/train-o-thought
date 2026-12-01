use crate::{
    checks::{contains, prefixed, rect},
    fixture::{ALTS, Mode, Server},
    replay::*,
};
use serde_json::json;

const WORD: &str = "Rain fell. We were walking at the river. Then we went walking again the next day.\n\nThis is an test.";
const REWRITE: &str = "Rain fell.\nWe walked by water.\nThen night came.\n\nThe ferry left.";
const SPAN: &str = "We walked by water.";

pub fn check() {
    for size in ["1080x720", "390x720"] {
        word(size);
        rewrite(size);
        println!("{size}: word interlinear and rewrite choices passed");
    }
}

fn snapshot(name: &str) -> Option<std::path::PathBuf> {
    Some(work().join(format!("{name}.png")))
}

fn word(size: &str) {
    let run = Run {
        fake: Some(""),
        size,
        ..Run::default()
    };
    let name = format!("choices-word-{size}");
    let before = [cmd(0.1, "g"), cmd(0.2, "p"), mark(0.95)];
    let open = add(&before, [press(1.1, "19:26")]);
    let preview = add(&open, [key(1.5, "Down"), key(1.6, "Down")]);
    let rendered = WORD.replacen("walking", "standing", 1);
    let base = run
        .drive(format!("{name}-before"), WORD, &before, 1.)
        .check(WORD, None, None, false)
        .nodes;
    let cap = Run {
        snap: snapshot(&name),
        ..run
    }
    .drive(&name, WORD, &preview, 1.8)
    .check(WORD, Some(&rendered), None, false);
    let n = cap.nodes;
    let [x, y, w, h] = rect(&n["choice-space"]);
    let [_, ay, _, ah] = rect(&n["word-anchor"]);
    assert!((y - (ay + ah)).abs() < 1.);
    let [cx, cy, cw, ch] = rect(&n["choice-3"]);
    assert!(cx >= x && cx + cw <= x + w && cy >= y && cy + ch <= y + h);
    assert_eq!(cy == rect(&n["choice-0"])[1], size == "1080x720");
    assert_eq!(n["label-2"]["color"], "#e6e6e6ff");
    assert_eq!(n["index-3"]["text"], "<1%");
    assert_eq!(rect(&n["score-83"])[1], rect(&base["score-83"])[1] + h);
    assert!(rect(&n["surprise-83"])[1] > y + h && prefixed(&n, "grammar-mark-91-93-"));
    let early = run
        .drive(format!("{name}-opening"), WORD, &open, 1.24)
        .nodes;
    assert!(rect(&early["choice-gap"])[3] > 0. && rect(&early["choice-gap"])[3] < h);
    let restored = add(&preview, [key(2., "Escape")]);
    let closing = run
        .drive(format!("{name}-closing"), WORD, &restored, 2.14)
        .nodes;
    assert!(rect(&closing["choice-gap"])[3] > 0. && rect(&closing["choice-gap"])[3] < h);
    let back = run
        .drive(format!("{name}-restore"), WORD, &restored, 2.3)
        .check(WORD, None, None, false)
        .nodes;
    assert!(!contains(&back, "word-list"));
    assert_eq!(rect(&back["score-83"]), rect(&base["score-83"]));
    let [x, y, _, h] = rect(&n["score-83"]);
    let away = add(&preview, [point(2., "click", x + 1., y + h / 2.)]);
    let closed = run
        .drive(format!("{name}-away"), WORD, &away, 2.3)
        .check(WORD, None, None, false)
        .nodes;
    assert_eq!(closed["editor"]["selection"], json!([83, 83]));
    for (by, events, expected) in [
        (
            "key",
            add(&preview, [key(1.85, "Up"), key(2., "Enter")]),
            WORD.replacen("walking", "waiting", 1),
        ),
        (
            "click",
            add(&preview, [press(2., "choice-3")]),
            WORD.replacen("walking", "sitting", 1),
        ),
    ] {
        run.drive(format!("{name}-{by}"), WORD, &events, 2.3)
            .check(&expected, None, None, false);
    }
    if std::env::var_os("TOT_CHOICE_VIDEO").is_some() {
        Run { video: true, ..run }
            .drive(format!("{name}-video"), WORD, &restored, 2.4)
            .check(WORD, None, None, false);
    }
}

fn rewrite(size: &str) {
    let narrow = size == "390x720";
    let name = format!("choices-rewrite-{size}");
    let home = tempfile::tempdir().unwrap();
    let server = Server::new(home.path(), Mode::States, 0);
    let run = Run {
        url: Some(&server.url),
        fake: None,
        realtime: true,
        size,
        ..Run::default()
    };
    let x = if narrow { 65. } else { 180. };
    let select = json!({"t":0.2,"type":"drag","x":x+0.5,"y":154,"dx":194.,"dur":0.3});
    // Let the fuse burn through in both layouts.
    let open = [select];
    let preview = add(&open, [key(3.9, "Down")]);
    let rendered = REWRITE.replace(SPAN, ALTS[1]);
    let n = Run {
        snap: snapshot(&name),
        ..run
    }
    .drive(&name, REWRITE, &preview, 4.)
    .check(REWRITE, Some(&rendered), None, false)
    .nodes;
    assert_eq!(n["diffuse-alt-1"]["color"], "#e6e6e6ff");
    assert!(contains(&n, "diffuse-score-0") && contains(&n, "diffuse-score-2"));
    let [ex, ey, ew, _] = rect(&n["editor"]);
    let [lx, ly, lw, lh] = rect(&n["diffuse-list"]);
    let [_, sy, _, sh] = rect(&n["diffuse-end"]);
    if narrow {
        assert!(!contains(&n, "diffuse-connector") && lx == ex && lw == ew);
        // The list follows the *paragraph*, not the selected sentence: the
        // unselected "Then night came" still has its full line above the list.
        assert!((ly - (sy + sh + 28.)).abs() < 1.);
        let [_, gy, _, gh] = rect(&n["choice-gap"]);
        assert!((ly - gy).abs() < 1. && lh <= gh + 1. && gy > ey);
    } else {
        assert!(contains(&n, "diffuse-connector") && !contains(&n, "choice-gap"));
        assert!(lx > ex + ew && (ly - sy).abs() < 1.);
    }
    let keep = add(&preview, [key(4., "Up"), key(4.2, "Enter")]);
    run.drive(format!("{name}-key"), REWRITE, &keep, 4.35)
        .check(&REWRITE.replace(SPAN, ALTS[0]), None, None, false);
    let click = add(&preview, [press(4., "diffuse-alt-2")]);
    run.drive(format!("{name}-click"), REWRITE, &click, 4.2)
        .check(&REWRITE.replace(SPAN, ALTS[2]), None, None, false);
    let restore = add(&preview, [key(4., "Escape")]);
    let n = run
        .drive(format!("{name}-restore"), REWRITE, &restore, 4.2)
        .check(REWRITE, None, None, false)
        .nodes;
    assert!(!contains(&n, "diffuse-list") && !contains(&n, "choice-gap"));
    assert_eq!(n["editor"]["selection"], json!([11, 30]));
    if std::env::var_os("TOT_CHOICE_VIDEO").is_some() {
        Run { video: true, ..run }
            .drive(format!("{name}-video"), REWRITE, &restore, 4.35)
            .check(REWRITE, None, None, false);
    }
}
