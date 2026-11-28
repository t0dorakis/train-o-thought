//! Use the production prompt and shaper for the #22 replay; PMetal runs separately.
#[allow(dead_code)]
#[path = "../../../engine-rs/src/prompt.rs"]
mod prompt;

use serde::{Deserialize, Serialize};
use std::{env, error::Error, io};

#[derive(Deserialize)]
struct Input {
    voice: String,
    drafts: Vec<String>,
}

#[derive(Serialize)]
struct Case {
    draft: String,
    prompt: String,
}

#[derive(Deserialize)]
struct Row {
    draft: String,
    raw: String,
    tokens: usize,
}

fn main() -> Result<(), Box<dyn Error>> {
    let output = io::stdout().lock();
    match env::args().nth(1).as_deref() {
        Some("prompts") => {
            let input: Input = serde_json::from_reader(io::stdin().lock())?;
            let cases = input
                .drafts
                .into_iter()
                .map(|draft| Case {
                    prompt: prompt::base_prompt(&input.voice, &draft),
                    draft,
                })
                .collect::<Vec<_>>();
            serde_json::to_writer(output, &cases)?;
        }
        Some("shape") => {
            let rows: Vec<Row> = serde_json::from_reader(io::stdin().lock())?;
            serde_json::to_writer(output, &rows.into_iter().map(shape).collect::<Vec<_>>())?;
        }
        _ => return Err(io::Error::other("usage: tot-pmetal prompts|shape < input.json").into()),
    }
    Ok(())
}

fn shape(row: Row) -> String {
    prompt::shape(&row.raw, &row.draft, 1, row.tokens >= 12)
}

#[cfg(test)]
mod tests {
    use super::{Row, shape};

    #[test]
    fn replay_preserves_suffix_space_and_caps_sentences() {
        assert_eq!(
            shape(Row {
                draft: "The ferry".into(),
                raw: " left. It returned.".into(),
                tokens: 6
            }),
            " left."
        );
    }
}
