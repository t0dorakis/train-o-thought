//! Offsets for the pinned Gemma 4 tokenizer: its normalizer replaces just
//! ASCII space with U+2581. Work in normalized bytes, not detokenized text:
//! a literal U+2581 and a space have the same token but different source widths.

use llama_cpp_2::{token::LlamaToken, token_type::LlamaTokenAttr, vocab::LlamaVocab};

type Spans = Vec<Option<(usize, usize)>>;

pub(super) fn tokenize(
    vocab: &LlamaVocab<'_>,
    text: &str,
) -> super::Result<(Vec<LlamaToken>, Spans)> {
    let tokens = vocab.tokenize(text.as_bytes(), true, false);
    let Some(body) = tokens.strip_prefix(&[vocab.bos()]) else {
        return Err("words tokenizer did not add BOS".into());
    };
    let mut bytes = Vec::new();
    let ends = body
        .iter()
        .map(|&id| {
            // Use the raw ▁ spelling, except for byte fallback tokens,
            // whose bytes may split a code point.
            if vocab.attr(id).0.contains(LlamaTokenAttr::Byte) {
                vocab.token_to_piece_into(id, &mut bytes, false, None);
            } else if let Some(piece) = vocab.text(id) {
                bytes.extend_from_slice(piece.to_bytes());
            }
            bytes.len()
        })
        .collect::<Vec<_>>();
    let spans = align(text, &bytes, &ends).ok_or("words normalization mismatch")?;
    Ok((tokens, spans))
}

fn align(source: &str, pieces: &[u8], ends: &[usize]) -> Option<Spans> {
    let mut normalized = Vec::with_capacity(source.len());
    let mut origins = Vec::with_capacity(source.len());
    for (start, ch) in source.char_indices() {
        let end = start + ch.len_utf8();
        let normalized_ch = if ch == ' ' { '▁' } else { ch };
        let mut buffer = [0; 4];
        let bytes = normalized_ch.encode_utf8(&mut buffer).as_bytes();
        origins.extend(std::iter::repeat_n((start, end), bytes.len()));
        normalized.extend_from_slice(bytes);
    }
    // Fail closed if the model's tokenizer does anything we cannot map.
    if normalized != pieces || ends.last().copied().unwrap_or(0) != pieces.len() {
        return None;
    }
    let mut start = 0;
    ends.iter()
        .map(|&end| {
            let bytes = origins.get(start..end)?;
            start = end;
            Some(bytes.first().zip(bytes.last()).map(|(a, b)| (a.0, b.1)))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn original_byte_spans_include_spaces_literal_markers_and_byte_fallback() {
        let text = " Café ▁ groß \u{10ffff} e\u{301}";
        let normalized = "▁Café▁▁▁groß▁\u{10ffff}▁e\u{301}";
        let pieces: &[&[u8]] = &[
            b"",
            "▁Caf".as_bytes(),
            &[0xc3],
            &[0xa9],
            "▁▁".as_bytes(),
            "▁groß".as_bytes(),
            "▁".as_bytes(),
            &[0xf4],
            &[0x8f],
            &[0xbf],
            &[0xbf],
            "▁e\u{301}".as_bytes(),
        ];
        assert_eq!(pieces.concat(), normalized.as_bytes());
        let ends: Vec<_> = pieces
            .iter()
            .scan(0, |i, p| {
                *i += p.len();
                Some(*i)
            })
            .collect();
        let actual = align(text, normalized.as_bytes(), &ends).unwrap();
        assert_eq!(
            actual,
            [
                None,
                Some((0, 4)),
                Some((4, 6)),
                Some((4, 6)),
                Some((6, 10)),
                Some((10, 16)),
                Some((16, 17)),
                Some((17, 21)),
                Some((17, 21)),
                Some((17, 21)),
                Some((17, 21)),
                Some((21, 25))
            ]
        );
        assert_eq!(
            actual
                .iter()
                .flatten()
                .map(|&(s, e)| &text[s..e])
                .collect::<Vec<_>>(),
            [
                " Caf",
                "é",
                "é",
                " ▁",
                " groß",
                " ",
                "\u{10ffff}",
                "\u{10ffff}",
                "\u{10ffff}",
                "\u{10ffff}",
                " e\u{301}"
            ]
        );
    }

    // Run with the registry's pinned GGUF; vocabulary only, no model weights
    // uploaded. Expected IDs/spans are from the Gemma HF tokenizer used by MLX.
    #[test]
    #[ignore = "requires TOT_WORDS_TEST_GGUF pointing at the pinned checkpoint"]
    fn gemma_tokenizer_matches_hf_fixture() {
        use crate::inference::BACKEND;
        use llama_cpp_2::model::{LlamaModel, params::LlamaModelParams};
        let model = LlamaModel::load_from_file(
            BACKEND.as_ref().unwrap(),
            std::env::var_os("TOT_WORDS_TEST_GGUF").unwrap(),
            &LlamaModelParams::default().with_vocab_only(true),
        )
        .unwrap();
        let (tokens, spans) = tokenize(
            &model.vocab(),
            "Café\t déjà  ▁ groß \u{10ffff} e\u{301} – Straße\nüber",
        )
        .unwrap();
        assert_eq!(
            tokens.into_iter().map(|id| id.0).collect::<Vec<_>>(),
            [
                2, 160319, 236859, 255968, 29234, 140, 43850, 237435, 236743, 482, 381, 429, 429,
                545, 238288, 1271, 80176, 107, 28223,
            ]
        );
        assert_eq!(
            spans,
            [
                (0, 3),
                (3, 5),
                (5, 6),
                (6, 13),
                (13, 19),
                (19, 22),
                (22, 24),
                (24, 25),
                (25, 29),
                (25, 29),
                (25, 29),
                (25, 29),
                (29, 31),
                (31, 33),
                (33, 37),
                (37, 45),
                (45, 46),
                (46, 51),
            ]
            .map(Some)
        );
    }

    #[test]
    fn refuses_unexpected_normalization_instead_of_guessing() {
        assert_eq!(align("e\u{301}", "é".as_bytes(), &[2]), None);
        assert_eq!(align("\t", "▁".as_bytes(), &[3]), None);
        assert_eq!(align("ab", b"ab", &[2, 1, 2]), None);
    }
}
