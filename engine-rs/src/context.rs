use crate::{
    State,
    fast::{LOGPROBS, STREAM, TOP_LOGPROBS},
    prompt::{MAX_SENTENCES, Piece, is_space},
    suggest::{STOP, SuggestRequest},
};
use axum::{Json, extract::State as ExtractState, http::StatusCode};
use serde::Serialize;

#[derive(Serialize)]
pub(crate) struct Context {
    model: String,
    settings: Settings,
    parts: Vec<Piece>,
    chars: usize,
    tokens: Option<usize>,
    special_tokens: Option<usize>,
    context_window: Option<usize>,
    will_generate: bool,
}

#[derive(Serialize)]
struct Settings {
    max_tokens: u32,
    max_sentences: usize,
    stop: &'static [&'static str],
    temperature: f64,
    stream: bool,
    logprobs: bool,
    top_logprobs: u32,
}

pub(crate) async fn context(
    ExtractState(state): ExtractState<State>,
    Json(body): Json<SuggestRequest>,
) -> Result<Json<Context>, StatusCode> {
    tokio::task::spawn_blocking(move || {
        let models = &state.0.models;
        Json(render(models, models.snapshot(), &body.text).0)
    })
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}

pub(crate) fn render(
    models: &crate::models::Models,
    selection: crate::models::Selection,
    text: &str,
) -> (Context, String) {
    let mut rendered = selection.render(text);
    let will_generate = !rendered.prompt.trim_matches(is_space).is_empty();
    let tokenizer = models.tokenizer(selection.path.as_deref());
    let counts = if will_generate {
        tokenizer.as_ref().and_then(|t| {
            let sizes = rendered.parts.iter().map(|p| p.text.len());
            t.prompt_counts(&rendered.prompt, sizes)
        })
    } else {
        Some((vec![0; rendered.parts.len()], 0))
    };
    let (tokens, special_tokens) = if let Some((counts, special)) = counts {
        let total = counts.iter().sum::<usize>() + special;
        for (part, count) in rendered.parts.iter_mut().zip(counts) {
            part.tokens = Some(count);
        }
        (Some(total), Some(special))
    } else {
        (None, None)
    };
    let context_window = tokenizer
        .as_ref()
        .and_then(|t| t.context_window())
        .or_else(|| crate::models::context_window(selection.path.as_deref()));
    let choices = selection.choices;
    (
        Context {
            model: choices.model,
            settings: Settings {
                max_tokens: choices.tokens,
                max_sentences: MAX_SENTENCES,
                stop: STOP,
                temperature: choices.temperature,
                stream: STREAM,
                logprobs: LOGPROBS,
                top_logprobs: TOP_LOGPROBS,
            },
            parts: rendered.parts,
            chars: rendered.prompt.chars().count(),
            tokens,
            special_tokens,
            context_window,
            will_generate,
        },
        rendered.prompt,
    )
}

// Encode the external server's optional companion tokenizer once. A token spanning parts belongs to the
// piece where its first byte falls; added specials belong to no piece.
pub(crate) fn token_counts(
    tokenizer: &tokenizers::Tokenizer,
    prompt: &str,
    sizes: impl IntoIterator<Item = usize>,
) -> Option<(Vec<usize>, usize)> {
    let encoding = tokenizer.encode(prompt, true).ok()?;
    let ends: Vec<_> = sizes
        .into_iter()
        .scan(0, |end, size| {
            *end += size;
            Some(*end)
        })
        .collect();
    let mut counts = vec![0; ends.len()];
    let mut specials = 0;
    for (&(start, _), &special) in encoding
        .get_offsets()
        .iter()
        .zip(encoding.get_special_tokens_mask())
    {
        if special != 0 {
            specials += 1;
        } else {
            *counts.get_mut(ends.partition_point(|&end| end <= start))? += 1;
        }
    }
    Some((counts, specials))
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
            token_counts(&tokenizer, "é!b", [2, 1, 1]),
            Some((vec![1, 0, 1], 1))
        );
    }
}
