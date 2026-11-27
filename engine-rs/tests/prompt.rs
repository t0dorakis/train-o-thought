use serde::Deserialize;
use tot_engine::prompt::{base_prompt, doc_tail, shape};

#[derive(Deserialize)]
struct Prompt {
    samples: String,
    document: String,
    prompt: String,
    no_samples: String,
}

#[test]
fn base_prompt_golden() {
    let fixture: Prompt = serde_json::from_str(include_str!("fixtures/prompt.json")).unwrap();
    assert_eq!(
        base_prompt(&fixture.samples, &fixture.document),
        fixture.prompt
    );
    assert_eq!(base_prompt("", &fixture.document), fixture.no_samples);
}

#[test]
fn document_window_counts_unicode_scalars_and_drops_partial_word() {
    let chars = "é🍏".repeat(2998);
    let tail = format!("ab {chars}!"); // Exactly 6,000 scalars, no dropped prefix.
    assert_eq!(doc_tail(&tail), tail);
    assert_eq!(doc_tail(&format!("長{tail} \t")), format!("{chars}!"));
    assert_eq!(doc_tail(&"🍏".repeat(6001)), "🍏".repeat(6000));
    assert_eq!(doc_tail("word \n \t"), "word \n");
}

#[test]
fn shape_golden() {
    type Case = (String, String, usize, bool, String);
    let cases: Vec<Case> = serde_json::from_str(include_str!("fixtures/shape.json")).unwrap();
    for (raw, doc, sentences, hit_limit, expected) in cases {
        assert_eq!(shape(&raw, &doc, sentences, hit_limit), expected, "{raw:?}");
    }
}
