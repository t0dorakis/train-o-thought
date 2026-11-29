use super::*;
use serde_json::{Value, json};

#[test]
fn uses_the_word_and_only_recent_language_hints() {
    assert_eq!(language_head("I was going there", "über"), HEAD_DE);
    assert_eq!(language_head("und mit dem", "Haus"), HEAD_DE);
    assert_eq!(
        language_head(&format!("und mit dem{}", " ".repeat(400)), "house"),
        HEAD_EN
    );
    assert_eq!(language_head("der they", "house"), HEAD_EN);
}

#[test]
fn deduplicates_then_sorts_caps_and_normalizes() {
    let candidates = [
        ("Walking", 0.),
        ("walked", 0.),
        ("!striding", 0.),
        (" two words", 0.),
        (" gliding ", -3.),
        ("GLIDING", -0.1),
        ("moving", -1.),
        ("strolling", -2.),
        ("wandering", -3.),
        ("ambling", -3.),
        ("running", -3.),
        ("roaming", -3.),
        ("marching", -4.),
        ("going", -5.),
        ("ignored", f64::NAN),
    ]
    .into_iter()
    .map(|(w, lp)| (w.into(), lp))
    .collect();
    let rows = rank("Walking", candidates);
    assert_eq!(
        rows.iter().map(|r| r.word.as_str()).collect::<Vec<_>>(),
        [
            "Moving",
            "Strolling",
            "Gliding",
            "Wandering",
            "Ambling",
            "Running",
            "Roaming",
            "Marching"
        ]
    );
    assert!((rows.iter().map(|r| r.p).sum::<f64>() - 1.).abs() <= 0.0004);
    assert_eq!(
        rank("Haus", vec![("hütte".into(), -1000.)])[0].word,
        "Hütte"
    );
    assert!(rank("Haus", vec![("HAUS".into(), 0.)]).is_empty());
}

#[test]
fn groups_overlapping_tokens_and_ignores_special_tokens_and_leading_punctuation() {
    let fixture: Value =
        serde_json::from_str(include_str!("../../tests/fixtures/word-tokens.json")).unwrap();
    let text = fixture["text"].as_str().unwrap();
    let actual = group(
        text,
        0,
        serde_json::from_value(fixture["tokens"].clone()).unwrap(),
    );
    assert_eq!(json!(actual), fixture["words"]);
    assert_eq!(&text[actual[0].start..actual[0].end], "Café-au-lait");
    assert_eq!(&text[actual[1].start..actual[1].end], "groß");
}

#[test]
fn crop_preserves_byte_offsets_and_omits_partial_words() {
    for (visible, skipped) in [
        ("ber groß", "ber "),
        ("-vu groß", "-vu "),
        ("’au groß", "’au "),
    ] {
        let text = format!(
            "Le déjà{visible}{}",
            " ".repeat(WINDOW - visible.chars().count())
        );
        let offset = tail_offset(&text, WINDOW);
        assert_eq!(&text[offset..offset + visible.len()], visible);
        let words = group(
            &text,
            offset,
            vec![
                (0, skipped.len() - 1, -0.4),
                (skipped.len(), visible.len(), -1.),
            ],
        );
        assert_eq!(
            json!(words),
            json!([{"start":offset+skipped.len(),"end":offset+visible.len(),"p":0.36788}])
        );
    }
}

#[tokio::test]
async fn bad_frame_retires_the_child_and_next_call_starts_cleanly() {
    // POSIX fake stdio executable; no Python/MLX dependency in Cargo tests.
    let worker = WordsWorker::new(WordsConfig {
        mlx: Some((
            "/bin/sh".into(),
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/words-child.sh"),
        )),
        model: Some("fixture".into()),
    });
    let path = Path::new("unused");
    let request = || Request::Score { text: "A\nCafé" };
    assert_eq!(
        worker
            .request::<Tokens>(path, request())
            .await
            .unwrap()
            .tokens,
        [(2, 7, -1.)]
    );
    assert!(worker.request::<Tokens>(path, request()).await.is_none());
    assert!(worker.child.lock().await.is_none());
    assert!(worker.request::<Tokens>(path, request()).await.is_some());
    worker.shutdown().await;
    assert!(worker.child.lock().await.is_none());
}
