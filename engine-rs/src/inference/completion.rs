use crate::fast::{GenerationError, GenerationResult, TokenLogprob, TopLogprob};
use llama_cpp_2::{
    context::{LlamaContext, params::LlamaContextParams},
    llama_backend::LlamaBackend,
    llama_batch::LlamaBatch,
    model::LlamaModel,
    sampling::LlamaSampler,
    token::LlamaToken,
    vocab::LlamaVocab,
};
use self_cell::self_cell;
use std::{
    num::NonZeroU32,
    path::Path,
    sync::{Arc, atomic::AtomicBool},
};

const BATCH: usize = 512;
pub(crate) const CONTEXT: u32 = 8192;
const MAX_GENERATION: u32 = 24;

self_cell! {
    struct Session {
        owner: Arc<LlamaModel>,
        #[covariant]
        dependent: LlamaContext,
    }
}

pub(super) struct Completion {
    session: Session,
    revision: u64,
    previous_prompt: Vec<LlamaToken>,
    // Tiny proposal history for revisiting a caret after edits. Never reuse
    // a probability or emit a remembered token without target verification.
    recent: std::collections::VecDeque<(Vec<LlamaToken>, Vec<LlamaToken>)>,
}

impl Completion {
    pub(super) fn load(
        backend: &LlamaBackend,
        path: &Path,
        cancelled: Arc<AtomicBool>,
    ) -> Result<Self, String> {
        let model = super::causal_model(backend, path, cancelled)?;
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
            recent: Default::default(),
        })
    }

    /// Teacher force the real continuation on the same checkpoint as Tab.
    /// A token straddling the cut is excluded. Fail closed if detokenization
    /// cannot recover the input bytes (rather than guessing token offsets).
    pub(super) fn score(
        &mut self,
        prompt: &str,
        target: &str,
        check: impl Fn() -> Result<(), GenerationError>,
    ) -> Result<f64, GenerationError> {
        let text = format!("{prompt}{target}");
        self.previous_prompt.clear();
        self.session.with_dependent_mut(|model, ctx| {
            ctx.clear_kv_cache();
            let result = (|| {
                let vocab = model.vocab();
                let tokens = vocab.tokenize(text.as_bytes(), true, false);
                let bare = vocab.tokenize(text.as_bytes(), false, false);
                let leading = tokens
                    .len()
                    .checked_sub(bare.len())
                    .ok_or(GenerationError::Malformed)?;
                if tokens.get(leading..) != Some(bare.as_slice())
                    || tokens.len() > ctx.n_ctx() as usize
                {
                    return Err(GenerationError::Malformed);
                }
                let mut bytes = Vec::new();
                let mut outputs = Vec::new();
                for (i, id) in bare.into_iter().enumerate() {
                    let start = bytes.len();
                    vocab.token_to_piece_into(id, &mut bytes, false, None);
                    if start >= prompt.len() && bytes.len() > start && i + leading > 0 {
                        outputs.push(i + leading - 1);
                    }
                }
                if bytes != text.as_bytes() || outputs.is_empty() {
                    return Err(GenerationError::Malformed);
                }
                let mut batch = LlamaBatch::new(BATCH, 1);
                let mut scratch = Vec::new();
                let mut sum = 0.;
                for (chunk, ids) in tokens[..tokens.len() - 1].chunks(BATCH).enumerate() {
                    check()?;
                    batch.clear();
                    let offset = chunk * BATCH;
                    for (i, &id) in ids.iter().enumerate() {
                        let pos = offset + i;
                        batch
                            .add(id, pos as i32, &[0], outputs.binary_search(&pos).is_ok())
                            .map_err(native_error)?;
                    }
                    ctx.decode(&mut batch).map_err(native_error)?;
                    for &pos in outputs
                        .iter()
                        .filter(|&&pos| (offset..offset + ids.len()).contains(&pos))
                    {
                        let logits = ctx.get_logits_ith((pos - offset) as i32);
                        let max = logits
                            [super::logits::argmax(logits).ok_or(GenerationError::Malformed)?];
                        sum += f64::from(logits[tokens[pos + 1].0 as usize] - max)
                            - shifted_log_sum(logits, max, &mut scratch);
                    }
                }
                let mean = sum / outputs.len() as f64;
                if mean.is_finite() {
                    Ok(mean)
                } else {
                    Err(GenerationError::Malformed)
                }
            })();
            ctx.synchronize();
            ctx.clear_kv_cache();
            result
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
            self.recent.clear();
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
            let mut generated = Vec::new();
            let key = &tokens[tokens.len().saturating_sub(8)..];
            let run = || {
                let mut batch = LlamaBatch::new(BATCH, 1);
                let mut guesses = &tokens[..0];
                let mut first_row = 0;
                for offset in (prefix..tokens.len()).step_by(BATCH) {
                    check()?;
                    batch.clear();
                    for (i, &id) in tokens.iter().enumerate().skip(offset).take(BATCH) {
                        batch
                            .add(id, i as i32, &[0], i + 1 == tokens.len())
                            .map_err(native_error)?;
                    }
                    if temperature == 0.
                        && !model.is_recurrent()
                        && !model.is_hybrid()
                        && tokens.len() - offset < BATCH
                    {
                        first_row = tokens.len() - offset - 1;
                        let budget = (limit as usize - 1).min(BATCH - first_row - 1);
                        guesses = self
                            .recent
                            .iter()
                            .rev()
                            .find(|(k, _)| k == key)
                            .map(|(_, v)| &v[..v.len().min(budget)])
                            .unwrap_or_else(|| prompt_guesses(&tokens, budget));
                        for (i, &id) in guesses.iter().enumerate() {
                            batch
                                .add(id, (tokens.len() + i) as i32, &[0], true)
                                .map_err(native_error)?;
                        }
                    }
                    ctx.decode(&mut batch).map_err(native_error)?;
                }
                sample(
                    ctx,
                    &mut batch,
                    &vocab,
                    tokens.len(),
                    guesses,
                    first_row,
                    &mut generated,
                    limit,
                    temperature,
                    stops,
                    check,
                )
            };
            let result = run();
            ctx.synchronize();
            if result.is_ok() {
                if temperature == 0. && !generated.is_empty() {
                    if self.recent.len() == 8 {
                        self.recent.pop_front();
                    }
                    self.recent.push_back((key.to_vec(), generated));
                }
                self.previous_prompt = tokens;
            } else {
                ctx.clear_kv_cache();
                self.previous_prompt.clear();
            }
            result
        })
    }
}

// Only propose continuations actually seen after a matching token suffix.
// Causal decode verifies each proposal; a miss never becomes output.
fn prompt_guesses<T: Eq>(tokens: &[T], limit: usize) -> &[T] {
    const MATCH: usize = 4;
    if limit == 0 || tokens.len() <= MATCH {
        return &tokens[..0];
    }
    let suffix = &tokens[tokens.len() - MATCH..];
    tokens[..tokens.len() - 1]
        .windows(MATCH)
        .rposition(|w| w == suffix)
        .map(|i| &tokens[i + MATCH..(i + MATCH + limit).min(tokens.len())])
        .unwrap_or(&[])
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
    guesses: &[LlamaToken],
    first_row: usize,
    generated: &mut Vec<LlamaToken>,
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
    let mut scratch = Vec::new();
    let mut bytes = Vec::new();
    let mut logprobs = Vec::new();
    let mut finish = "length";
    let mut verifying = !guesses.is_empty();
    for i in 0..limit {
        check()?;
        let logits = if verifying {
            ctx.get_logits_ith((first_row + i as usize) as i32)
        } else {
            ctx.get_logits()
        };
        let (best, second) = top_two(logits).ok_or(GenerationError::Malformed)?;
        let id = sampler
            .as_mut()
            .map_or(LlamaToken(best as i32), |s| s.sample(ctx, -1));
        if vocab.is_eog(id) {
            finish = "stop";
            break;
        }
        generated.push(id);
        // Like MLX, report probabilities before sampling temperature.
        let max = logits[best];
        let norm = shifted_log_sum(logits, max, &mut scratch);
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
            if verifying {
                // Each guessed input row predicts the following token. Switch
                // back to one-row decode at the first mismatch or exhaustion.
                if guesses.get(i as usize) == Some(&id) {
                    continue;
                }
                if (i as usize) < guesses.len()
                    && !ctx
                        .clear_kv_cache_seq(Some(0), Some((start + i as usize) as u32), None)
                        .map_err(native_error)?
                {
                    return Err(GenerationError::Native(
                        "cannot rewind speculative KV".into(),
                    ));
                }
                verifying = false;
            }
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

#[cfg(target_os = "macos")]
fn shifted_log_sum(logits: &[f32], max: f32, scratch: &mut Vec<f32>) -> f64 {
    #[link(name = "Accelerate", kind = "framework")]
    unsafe extern "C" {
        fn vvexpf(out: *mut f32, input: *const f32, n: *const i32);
        fn vDSP_sve(input: *const f32, stride: isize, out: *mut f32, n: usize);
    }
    scratch.clear();
    scratch.extend(logits.iter().map(|&x| x - max));
    let mut sum = 0.;
    // SAFETY: vForce supports in-place unary operations; both routines access
    // exactly the initialized scratch slice. Vocabulary sizes fit in i32.
    unsafe {
        vvexpf(
            scratch.as_mut_ptr(),
            scratch.as_ptr(),
            &(logits.len() as i32),
        );
        vDSP_sve(scratch.as_ptr(), 1, &mut sum, scratch.len());
    }
    f64::from(sum).ln()
}

#[cfg(not(target_os = "macos"))]
fn shifted_log_sum(logits: &[f32], max: f32, _: &mut Vec<f32>) -> f64 {
    logits
        .iter()
        .map(|&x| f64::from((x - max).exp()))
        .sum::<f64>()
        .ln()
}

fn top_two(logits: &[f32]) -> Option<(usize, usize)> {
    use super::logits::argmax;
    let best = argmax(logits)?;
    let left = argmax(&logits[..best]);
    let right = argmax(&logits[best + 1..]).map(|i| i + best + 1);
    let second = match (left, right) {
        (Some(l), Some(r)) if logits[l] >= logits[r] => l,
        (_, Some(r)) => r,
        (l, _) => l?,
    };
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
    fn proposals_follow_last_prior_suffix_and_respect_budget() {
        assert_eq!(prompt_guesses(&[1, 2, 3, 4, 5, 6, 1, 2, 3, 4], 1), &[5]);
        assert!(prompt_guesses(&[1, 2, 3, 4], 8).is_empty());
        assert!(prompt_guesses(&[1, 2, 3, 4, 5], 8).is_empty());
    }

    #[test]
    fn top_two_is_ranked_and_ties_prefer_first_token() {
        assert_eq!(top_two(&[0., 1., 3., 3., 2.]), Some((2, 3)));
        assert_eq!(top_two(&[f32::NEG_INFINITY; 2]), None);
    }
}
