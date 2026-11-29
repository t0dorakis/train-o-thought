use crate::fast::{GenerationError, GenerationResult, TokenLogprob, TopLogprob};
use llama_cpp_2::{
    context::{LlamaContext, params::LlamaContextParams},
    llama_backend::LlamaBackend,
    llama_batch::LlamaBatch,
    model::{LlamaModel, params::LlamaModelParams},
    sampling::LlamaSampler,
    token::LlamaToken,
    vocab::LlamaVocab,
};
use self_cell::self_cell;
use std::{
    num::NonZeroU32,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

const BATCH: usize = 256;
pub(crate) const CONTEXT: u32 = 8192;
const MAX_GENERATION: u32 = 24;

self_cell! {
    struct Session {
        owner: LlamaModel,
        #[covariant]
        dependent: LlamaContext,
    }
}

pub(super) struct Completion {
    session: Session,
    revision: u64,
    previous_prompt: Vec<LlamaToken>,
}

impl Completion {
    pub(super) fn load(
        backend: &LlamaBackend,
        path: &Path,
        cancelled: Arc<AtomicBool>,
    ) -> Result<Self, String> {
        let model = LlamaModel::load_from_file(
            backend,
            path,
            &LlamaModelParams::default()
                .with_n_gpu_layers(u32::MAX)
                .with_progress_callback(move |_| !cancelled.load(Ordering::Relaxed)),
        )
        .map_err(|e| e.to_string())?;
        let params = LlamaContextParams::default()
            .with_n_ctx(NonZeroU32::new(CONTEXT.min(model.n_ctx_train())))
            .with_n_batch(BATCH as u32)
            .with_n_ubatch(BATCH as u32)
            .with_n_threads(4)
            .with_n_threads_batch(4)
            .with_kv_unified(true)
            // Keep the sliding-window layers rewindable too (Gemma 4).
            .with_swa_full(true);
        let session = Session::try_new(model, |model| model.new_context(backend, params))
            .map_err(|e| e.to_string())?;
        Ok(Self {
            session,
            revision: 0,
            previous_prompt: Vec::new(),
        })
    }

    pub(super) fn generate(
        &mut self,
        revision: u64,
        prompt: &str,
        limit: u32,
        temperature: f64,
        stops: &[String],
        check: impl Fn() -> Result<(), GenerationError>,
    ) -> Result<GenerationResult, GenerationError> {
        if !(1..=MAX_GENERATION).contains(&limit) || !(0. ..=1.2).contains(&temperature) {
            return Err(GenerationError::Malformed);
        }
        if self.revision != revision {
            self.previous_prompt.clear();
            self.revision = revision;
        }
        self.session.with_dependent_mut(|model, ctx| {
            let vocab = model.vocab();
            // Use the model's BOS policy but treat user text as literal text.
            let tokens = vocab.tokenize(prompt.as_bytes(), true, false);
            let mut prefix = reusable_prefix(&self.previous_prompt, &tokens);
            if tokens.is_empty() || tokens.len() + limit as usize > ctx.n_ctx() as usize {
                return Err(GenerationError::Native(
                    "prompt exceeds native context or is empty".into(),
                ));
            }
            if prefix == 0
                || !ctx
                    .clear_kv_cache_seq(Some(0), Some(prefix as u32), None)
                    .map_err(native_error)?
            {
                ctx.clear_kv_cache();
                prefix = 0;
            }
            let run = || {
                let mut batch = LlamaBatch::new(BATCH, 1);
                for offset in (prefix..tokens.len()).step_by(BATCH) {
                    check()?;
                    batch.clear();
                    for (i, &id) in tokens.iter().enumerate().skip(offset).take(BATCH) {
                        batch
                            .add(id, i as i32, &[0], i + 1 == tokens.len())
                            .map_err(native_error)?;
                    }
                    ctx.decode(&mut batch).map_err(native_error)?;
                }
                sample(
                    ctx,
                    &mut batch,
                    &vocab,
                    tokens.len(),
                    limit,
                    temperature,
                    stops,
                    check,
                )
            };
            let result = run();
            ctx.synchronize();
            if result.is_ok() {
                self.previous_prompt = tokens;
            } else {
                ctx.clear_kv_cache();
                self.previous_prompt.clear();
            }
            result
        })
    }
}

fn reusable_prefix<T: Eq>(previous: &[T], next: &[T]) -> usize {
    // Exact token equality also handles resegmented tokens at the caret. The
    // last token must run again even for an exact repeat, for fresh logits.
    previous
        .iter()
        .zip(next)
        .take_while(|(a, b)| a == b)
        .count()
        .min(next.len().saturating_sub(1))
}

#[allow(clippy::too_many_arguments)]
fn sample(
    ctx: &mut LlamaContext<'_>,
    batch: &mut LlamaBatch<'_>,
    vocab: &LlamaVocab<'_>,
    start: usize,
    limit: u32,
    temperature: f64,
    stops: &[String],
    check: impl Fn() -> Result<(), GenerationError>,
) -> Result<GenerationResult, GenerationError> {
    let mut sampler = (temperature > 0.).then(|| {
        LlamaSampler::chain_simple([
            LlamaSampler::temp(temperature as f32),
            LlamaSampler::dist(u32::MAX),
        ])
    });
    let mut bytes = Vec::new();
    let mut logprobs = Vec::new();
    let mut finish = "length";
    for i in 0..limit {
        check()?;
        let logits = ctx.get_logits();
        let (best, second) = top_two(logits).ok_or(GenerationError::Malformed)?;
        let id = sampler
            .as_mut()
            .map_or(LlamaToken(best as i32), |s| s.sample(ctx, -1));
        if vocab.is_eog(id) {
            finish = "stop";
            break;
        }
        // Like MLX, report probabilities before sampling temperature.
        let max = logits[best];
        let norm = logits
            .iter()
            .map(|&x| f64::from((x - max).exp()))
            .sum::<f64>()
            .ln();
        let logprob = |idx: usize| f64::from(logits[idx] - max) - norm;
        logprobs.push(TokenLogprob {
            logprob: Some(logprob(id.0 as usize)),
            top_logprobs: [best, second]
                .map(|idx| TopLogprob {
                    logprob: logprob(idx),
                })
                .into(),
        });
        vocab.token_to_piece_into(id, &mut bytes, false, None);
        if let Some(at) = stops
            .iter()
            .filter(|s| !s.is_empty())
            .filter_map(|s| bytes.windows(s.len()).position(|part| part == s.as_bytes()))
            .min()
        {
            bytes.truncate(at);
            finish = "stop";
            break;
        }
        if i + 1 < limit {
            batch.clear();
            batch
                .add(id, (start + i as usize) as i32, &[0], true)
                .map_err(native_error)?;
            ctx.decode(batch).map_err(native_error)?;
        }
    }
    Ok(GenerationResult {
        // Decode jointly: a code point can span multiple model tokens. Do not
        // insert a replacement character for a partial final code point.
        text: match std::str::from_utf8(&bytes) {
            Err(e) if e.error_len().is_none() => {
                String::from_utf8_lossy(&bytes[..e.valid_up_to()]).into_owned()
            }
            _ => String::from_utf8_lossy(&bytes).into_owned(),
        },
        finish_reason: finish.into(),
        completion_tokens: logprobs.len() as u32,
        logprobs: Some(logprobs),
    })
}

fn top_two(logits: &[f32]) -> Option<(usize, usize)> {
    let (mut best, mut second) = if logits.first()? >= logits.get(1)? {
        (0, 1)
    } else {
        (1, 0)
    };
    for (i, &value) in logits.iter().enumerate().skip(2) {
        if value > logits[best] {
            (best, second) = (i, best);
        } else if value > logits[second] {
            second = i;
        }
    }
    (logits[best].is_finite() && !logits[second].is_nan()).then_some((best, second))
}

fn native_error(error: impl std::fmt::Display) -> GenerationError {
    GenerationError::Native(error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_rewinds_on_resegmentation_middle_edit_and_exact_repeat() {
        let previous = [1, 2, 3, 4];
        assert_eq!(reusable_prefix(&previous, &[1, 2, 3, 4, 5]), 4);
        assert_eq!(reusable_prefix(&previous, &[1, 2, 3, 45]), 3);
        assert_eq!(reusable_prefix(&previous, &[1, 2, 9, 4]), 2);
        assert_eq!(reusable_prefix(&previous, &previous), 3);
        assert_eq!(reusable_prefix(&previous, &[1, 2]), 1);
        assert_eq!(reusable_prefix(&previous, &[9, 2]), 0);
        assert_eq!(reusable_prefix(&previous, &[]), 0);
    }

    #[test]
    fn top_two_is_ranked_and_ties_prefer_first_token() {
        assert_eq!(top_two(&[0., 1., 3., 3., 2.]), Some((2, 3)));
        assert_eq!(top_two(&[f32::NEG_INFINITY; 2]), None);
    }
}
