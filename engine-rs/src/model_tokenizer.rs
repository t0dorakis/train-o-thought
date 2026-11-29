//! Read the GGUF vocabulary without loading tensors or a generation context.
use crate::inference::BACKEND;
use llama_cpp_2::model::{LlamaModel, params::LlamaModelParams};
use std::path::Path;

pub(crate) enum Tokenizer {
    Native(LlamaModel),
    External(Box<tokenizers::Tokenizer>),
}

impl Tokenizer {
    pub(crate) fn open(path: &Path) -> Option<Self> {
        if let Ok(model) = LlamaModel::load_from_file(
            BACKEND.as_ref().ok()?,
            path,
            &LlamaModelParams::default().with_vocab_only(true),
        ) {
            return Some(Self::Native(model));
        }
        tokenizers::Tokenizer::from_file(path.parent()?.join("tokenizer.json"))
            .ok()
            .map(Box::new)
            .map(Self::External)
    }

    pub(crate) fn count(&self, text: &str) -> Option<usize> {
        if text.is_empty() {
            return Some(0);
        }
        match self {
            Self::Native(model) => {
                Some(model.vocab().tokenize(text.as_bytes(), false, false).len())
            }
            Self::External(t) => t.encode(text, false).ok().map(|e| e.len()),
        }
    }

    pub(crate) fn context_window(&self) -> Option<usize> {
        match self {
            Self::Native(model) => {
                // Vocabulary-only loads retain GGUF metadata but skip model hyperparameters.
                let arch = model.meta_val_str("general.architecture").ok()?;
                let context: u32 = model
                    .meta_val_str(&format!("{arch}.context_length"))
                    .ok()?
                    .parse()
                    .ok()?;
                (context > 0).then_some(context.min(crate::inference::COMPLETION_CONTEXT) as usize)
            }
            Self::External(_) => None,
        }
    }

    pub(crate) fn prompt_counts(
        &self,
        text: &str,
        sizes: impl IntoIterator<Item = usize>,
    ) -> Option<(Vec<usize>, usize)> {
        match self {
            Self::External(t) => crate::context::token_counts(t, text, sizes),
            Self::Native(model) => {
                let vocab = model.vocab();
                let tokens = vocab.tokenize(text.as_bytes(), true, false);
                let bare = vocab.tokenize(text.as_bytes(), false, false);
                let special = tokens.len().checked_sub(bare.len())?;
                let mut counts: Vec<_> = sizes.into_iter().map(|n| (n, 0)).collect();
                if counts.len() == 1 {
                    counts[0].1 = bare.len();
                } else {
                    // Count a token in the piece its first byte falls in. If a
                    // tokenizer's normalization is not reversible, report null.
                    let mut at = 0;
                    let mut piece = 0;
                    let mut end = counts.first()?.0;
                    let mut bytes = Vec::new();
                    for token in bare {
                        bytes.clear();
                        vocab.token_to_piece_into(token, &mut bytes, false, None);
                        let next = at + bytes.len();
                        if text.as_bytes().get(at..next)? != bytes {
                            return None;
                        }
                        while at >= end {
                            piece += 1;
                            end += counts.get(piece)?.0;
                        }
                        counts[piece].1 += 1;
                        at = next;
                    }
                    if at != text.len() {
                        return None;
                    }
                }
                Some((counts.into_iter().map(|(_, n)| n).collect(), special))
            }
        }
    }
}
