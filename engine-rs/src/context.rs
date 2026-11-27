use crate::{
    State,
    fast::{LOGPROBS, STREAM, TEMPERATURE, TOP_LOGPROBS},
    prompt::{is_space, parts},
    suggest::{MAX_SENTENCES, MAX_TOKENS, STOP, SuggestRequest},
};
use axum::{Json, extract::State as ExtractState, http::StatusCode};
use serde::Serialize;
use std::path::Path;

#[derive(Serialize)]
pub(crate) struct Context {
    voice: String,
    voice_text: String,
    model: String,
    settings: Settings,
    parts: [Piece; 3],
    chars: usize,
    tokens: Option<usize>,
    special_tokens: Option<usize>,
    will_generate: bool,
}

#[derive(Serialize)]
struct Piece {
    text: String,
    chars: usize,
    tokens: Option<usize>,
}

#[derive(Serialize)]
struct Settings {
    max_tokens: u32,
    max_sentences: usize,
    stop: &'static [&'static str],
    temperature: f32,
    stream: bool,
    logprobs: bool,
    top_logprobs: u32,
}

pub(crate) async fn context(
    ExtractState(state): ExtractState<State>,
    Json(body): Json<SuggestRequest>,
) -> Result<Json<Context>, StatusCode> {
    let selection = state.0.models.snapshot();
    let samples = state.0.models.samples.clone();
    tokio::task::spawn_blocking(move || {
        let (voice_prompt, voice_text) = samples.inspect(&selection.voice);
        let parts = parts(&voice_prompt, &body.text);
        let prompt = parts.concat();
        let will_generate = !prompt.trim_matches(is_space).is_empty();
        let counts = if will_generate {
            selection.path.as_deref().and_then(|path| {
                let tokenizer =
                    tokenizers::Tokenizer::from_file(Path::new(path).join("tokenizer.json"))
                        .ok()?;
                token_counts(&tokenizer, &prompt, parts)
            })
        } else {
            Some([0; 4])
        };
        Json(Context {
            voice: selection.voice,
            voice_text,
            model: selection.model,
            settings: Settings {
                max_tokens: MAX_TOKENS,
                max_sentences: MAX_SENTENCES,
                stop: STOP,
                temperature: TEMPERATURE,
                stream: STREAM,
                logprobs: LOGPROBS,
                top_logprobs: TOP_LOGPROBS,
            },
            parts: std::array::from_fn(|i| Piece {
                text: parts[i].into(),
                chars: parts[i].chars().count(),
                tokens: counts.map(|counts| counts[i]),
            }),
            chars: prompt.chars().count(),
            tokens: counts.map(|counts| counts.into_iter().sum()),
            special_tokens: counts.map(|counts| counts[3]),
            will_generate,
        })
    })
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}

// Match MLX's raw completion encode, including added specials. Encode the
// joined prompt once so tokens crossing a seam are counted only once, in the
// piece where their first byte falls. Added specials belong to no piece.
fn token_counts(
    tokenizer: &tokenizers::Tokenizer,
    prompt: &str,
    [voice, separator, _]: [&str; 3],
) -> Option<[usize; 4]> {
    let encoding = tokenizer.encode(prompt, true).ok()?;
    let mut counts = [0; 4];
    for (&(start, _), &special) in encoding
        .get_offsets()
        .iter()
        .zip(encoding.get_special_tokens_mask())
    {
        let i = if special != 0 {
            3
        } else if start < voice.len() {
            0
        } else if start < voice.len() + separator.len() {
            1
        } else {
            2
        };
        counts[i] += 1;
    }
    Some(counts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokenizers::{Tokenizer, models::bpe::BPE, processors::template::TemplateProcessing};

    #[test]
    fn counts_a_cross_boundary_token_once_and_includes_bos() {
        let model = BPE::builder()
            .vocab_and_merges(
                [("é", 0), ("!", 1), ("é!", 2), ("b", 3), ("<bos>", 4)]
                    .map(|(text, id)| (text.to_owned(), id))
                    .into_iter()
                    .collect::<tokenizers::models::bpe::Vocab>(),
                vec![("é".into(), "!".into())],
            )
            .build()
            .unwrap();
        let mut tokenizer = Tokenizer::new(model);
        tokenizer.with_post_processor(Some(
            TemplateProcessing::builder()
                .try_single("<bos> $A")
                .unwrap()
                .special_tokens(vec![("<bos>", 4)])
                .build()
                .unwrap(),
        ));
        assert_eq!(
            token_counts(&tokenizer, "é!b", ["é", "!", "b"]),
            Some([1, 0, 1, 1]),
        );
    }
}
