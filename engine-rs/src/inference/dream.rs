//! Dream's bidirectional masked-span sampler. A step predicts token i from
//! row i-1; the left and right context tokens never change.
use std::{collections::HashSet, num::NonZeroU32, path::Path, time::Instant};

use llama_cpp_2::{
    context::{
        LlamaContext,
        params::{LlamaAttentionType, LlamaContextParams},
    },
    llama_batch::LlamaBatch,
    model::{LlamaModel, params::LlamaModelParams},
    sampling::LlamaSampler,
    token::{LlamaToken, data::LlamaTokenData, data_array::LlamaTokenDataArray},
    vocab::LlamaVocab,
};
use self_cell::self_cell;
use serde_json::{Value, json};

use super::BACKEND;

const BEFORE: usize = 192;
const AFTER: usize = 96;
const MAX_SPAN: usize = 64;
const MAX_STEPS: usize = 11;
const BATCH: usize = 1 + BEFORE + MAX_SPAN + AFTER;
const MASK: LlamaToken = LlamaToken(151666);
const EOS: LlamaToken = LlamaToken(151643);
pub(crate) const ID: &str = "dream-v0-base-7b-Q4_K_M";

self_cell! {
    pub(crate) struct Dream {
        owner: LlamaModel,
        #[covariant]
        dependent: LlamaContext,
    }
}

impl Dream {
    pub(crate) fn load(path: &Path) -> Option<Self> {
        let backend = BACKEND.as_ref().ok()?;
        let model = LlamaModel::load_from_file(
            backend,
            path,
            &LlamaModelParams::default().with_n_gpu_layers(u32::MAX),
        )
        .ok()?;
        if model.meta_val_str("general.architecture").ok()?.as_str() != "dream"
            || model.vocab().tokenize(b"<|mask|>", false, true) != [MASK]
            || model
                .vocab()
                .tokenize(b"<|beginoftext|>", false, true)
                .len()
                != 1
        {
            return None;
        }
        let params = LlamaContextParams::default()
            .with_n_ctx(NonZeroU32::new(BATCH as u32))
            .with_n_batch(BATCH as u32)
            .with_n_ubatch(BATCH as u32)
            .with_attention_type(LlamaAttentionType::NonCausal)
            .with_n_threads(4)
            .with_n_threads_batch(4);
        Self::try_new(model, |model| model.new_context(backend, params)).ok()
    }

    pub(crate) fn rewrite(
        &mut self,
        before: &str,
        span: &str,
        after: &str,
        alternatives: usize,
        mut emit: impl FnMut(Value) -> bool,
        cancelled: impl Fn() -> bool,
    ) -> Option<()> {
        self.with_dependent_mut(|model, ctx| {
            let vocab = model.vocab();
            let core = span.trim();
            let lead = &span[..span.len() - span.trim_start().len()];
            let trail = &span[span.trim_end().len()..];
            let left = format!("{before}{lead}");
            let moved = left.ends_with(' ');
            let owned = if moved {
                format!(" {core}")
            } else {
                core.to_owned()
            };
            let n = vocab.tokenize(owned.as_bytes(), false, false).len();
            if core.is_empty() || !(1..=MAX_SPAN).contains(&n) {
                return None;
            }
            let mut ids = vocab.tokenize(b"<|beginoftext|>", false, true);
            let left = vocab.tokenize(
                left.strip_suffix(' ').unwrap_or(&left).as_bytes(),
                false,
                false,
            );
            ids.extend_from_slice(&left[left.len().saturating_sub(BEFORE)..]);
            let a = ids.len();
            let b = a + n;
            ids.resize(b, MASK);
            ids.extend(
                vocab
                    .tokenize(format!("{trail}{after}").as_bytes(), false, false)
                    .into_iter()
                    .take(AFTER),
            );
            let steps = n.min(MAX_STEPS);
            if !emit(json!({"alts": alternatives, "tokens": n, "steps": steps})) || cancelled() {
                return Some(());
            }
            let start = Instant::now();
            let mut batch = LlamaBatch::new(BATCH, 1);
            // All alternatives have the same first pass. Copy only the needed rows
            // before the context's output buffer is overwritten by another pass.
            let outputs: Vec<_> = (a - 1..b - 1).collect();
            // Commit the first greedy step from the nearest context, then run
            // every remaining step (and both sampled alternatives) with all 192/96.
            // For tiny spans the extra pass costs more than it saves.
            let local = a.saturating_sub(48)..ids.len().min(b + 24);
            let mut preview = None;
            if n > 2 && local.len() < ids.len() {
                let offset = local.start;
                ctx.clear_kv_cache();
                run(ctx, &mut batch, &ids, local, &outputs)?;
                let mut choices = Vec::new();
                for p in a..b {
                    let (confidence, t) =
                        sample(ctx.get_logits_ith((p - 1 - offset) as i32), None)?;
                    choices.push((confidence, p, t));
                }
                let mut x = ids.clone();
                commit_choices(&mut x, choices, commit_count(steps, 0, n));
                let state = segments(&x[a..b], moved, |ids| decode(&vocab, ids));
                if !emit(json!({"alt":0,"step":1,"state":state})) || cancelled() {
                    return Some(());
                }
                preview = Some(x);
            }
            ctx.clear_kv_cache();
            run(ctx, &mut batch, &ids, 0..ids.len(), &outputs)?;
            let initial: Vec<_> = (a..b)
                .map(|p| ctx.get_logits_ith((p - 1) as i32).to_vec())
                .collect();
            let mut seen = HashSet::from([core.to_owned()]);
            for alt in 0..alternatives {
                let mut picker = (alt > 0).then(|| {
                    LlamaSampler::chain_simple([
                        LlamaSampler::top_p(0.95, 1),
                        LlamaSampler::dist(alt as u32),
                    ])
                });
                let first = usize::from(preview.is_some());
                let mut x = preview.take().unwrap_or_else(|| ids.clone());
                for step in first..steps {
                    if cancelled() {
                        return Some(());
                    }
                    let masked: Vec<_> = (a..b).filter(|&p| x[p] == MASK).collect();
                    if masked.is_empty() {
                        break;
                    }
                    if step != 0 {
                        // The first full pass is identical for each alternative.
                        // Span rows are removed and regenerated; fixed left/right rows survive.
                        if !ctx
                            .clear_kv_cache_seq(Some(0), Some((a - 1) as u32), Some(b as u32))
                            .ok()?
                        {
                            return None;
                        }
                        let outputs: Vec<_> = masked.iter().map(|p| p - 1).collect();
                        run(ctx, &mut batch, &x, a - 1..b, &outputs)?;
                    }
                    if cancelled() {
                        return Some(());
                    }
                    let commit = commit_count(steps, step, masked.len());
                    let mut choices = Vec::with_capacity(masked.len());
                    for p in masked {
                        let row = if step == 0 {
                            &initial[p - a]
                        } else {
                            ctx.get_logits_ith((p - a) as i32)
                        };
                        let (confidence, token) = sample(row, picker.as_mut())?;
                        choices.push((confidence, p, token));
                    }
                    commit_choices(&mut x, choices, commit);
                    let state = segments(&x[a..b], moved, |ids| decode(&vocab, ids));
                    if !emit(json!({"alt": alt, "step": step + 1, "state": state})) {
                        return Some(());
                    }
                }
                let text = decode(&vocab, &x[a..b]);
                let text = text.trim();
                let keep = !text.is_empty() && seen.insert(text.to_owned());
                if !emit(json!({"alt": alt, "text": format!("{lead}{text}{trail}"), "keep": keep}))
                {
                    return Some(());
                }
            }
            emit(json!({"done": true, "model": ID, "ms": start.elapsed().as_millis()}));
            Some(())
        })
    }
}

fn run(
    ctx: &mut LlamaContext<'_>,
    batch: &mut LlamaBatch<'_>,
    x: &[LlamaToken],
    rows: std::ops::Range<usize>,
    outputs: &[usize],
) -> Option<()> {
    batch.clear();
    for p in rows {
        batch
            .add(x[p], p as i32, &[0], outputs.binary_search(&p).is_ok())
            .ok()?;
    }
    ctx.decode(batch).ok()
}

fn sample(row: &[f32], picker: Option<&mut LlamaSampler>) -> Option<(f32, LlamaToken)> {
    let allowed = row
        .iter()
        .copied()
        .enumerate()
        .filter(|&(id, l)| id != MASK.0 as usize && l.is_finite());
    if let Some(picker) = picker {
        let mut candidates = LlamaTokenDataArray::from_iter(
            allowed.map(|(i, l)| LlamaTokenData::new(LlamaToken(i as i32), l / 0.8, 0.)),
            false,
        );
        if candidates.data.is_empty() {
            return None;
        }
        // Restrict nucleus sampling to the most plausible tokens; partitioning is
        // linear in vocabulary size, unlike sorting all 152k candidates per mask.
        if candidates.data.len() > 64 {
            candidates
                .data
                .select_nth_unstable_by(64, |a, b| b.logit().total_cmp(&a.logit()));
            candidates.data.truncate(64);
        }
        picker.apply(&mut candidates);
        let max = candidates
            .data
            .iter()
            .map(LlamaTokenData::logit)
            .fold(f32::NEG_INFINITY, f32::max);
        Some((
            confidence(candidates.data.iter().map(|t| t.logit() - max)),
            candidates.selected_token()?,
        ))
    } else {
        // The gap to the runner-up ranks positions without a vocabulary-wide softmax.
        let (mut best, mut second, mut id) = (f32::NEG_INFINITY, f32::NEG_INFINITY, 0);
        for (i, l) in allowed {
            if l > best {
                second = best;
                best = l;
                id = i;
            } else if l > second {
                second = l;
            }
        }
        best.is_finite()
            .then_some((best - second, LlamaToken(id as i32)))
    }
}

fn confidence(shifted: impl Iterator<Item = f32>) -> f32 {
    // Sum p log p without materializing probabilities, using stable softmax.
    let (mut z, mut weighted) = (0., 0.);
    for l in shifted {
        let w = l.exp();
        z += w;
        if w > 0. {
            weighted += w * l;
        }
    }
    weighted / z - z.ln()
}

fn commit_choices(x: &mut [LlamaToken], mut choices: Vec<(f32, usize, LlamaToken)>, commit: usize) {
    choices.sort_unstable_by(|l, r| r.0.total_cmp(&l.0).then(l.1.cmp(&r.1)));
    for (_, p, t) in choices.into_iter().take(commit) {
        x[p] = t;
    }
}

fn commit_count(steps: usize, step: usize, remaining: usize) -> usize {
    if step + 1 == steps {
        return remaining;
    }
    let t = |i| 1. - (1. - 1e-3) * i as f64 / steps as f64;
    ((remaining as f64 * (1. - t(step + 1) / t(step)) + 1e-6) as usize).max(1)
}

fn decode(vocab: &LlamaVocab<'_>, ids: &[LlamaToken]) -> String {
    let ids: Vec<_> = ids.iter().copied().filter(|&t| t != EOS).collect();
    String::from_utf8_lossy(&vocab.detokenize(&ids, true, false)).into_owned()
}

fn segments(
    ids: &[LlamaToken],
    moved: bool,
    decode: impl Fn(&[LlamaToken]) -> String,
) -> Vec<Value> {
    let mut state = Vec::new();
    for run in ids.chunk_by(|a, b| (*a == MASK) == (*b == MASK)) {
        if run[0] == MASK {
            state.push(json!(run.len()));
        } else {
            let text = decode(run);
            let text = if moved && state.is_empty() {
                text.strip_prefix(' ').unwrap_or(&text)
            } else {
                &text
            };
            if !text.is_empty() {
                state.push(json!(text));
            }
        }
    }
    state
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schedule_finishes_every_span_with_bounded_passes() {
        for n in 1..=MAX_SPAN {
            let steps = n.min(MAX_STEPS);
            let mut remaining = n;
            for i in 0..steps {
                let k = commit_count(steps, i, remaining);
                assert!((1..=remaining).contains(&k));
                remaining -= k;
            }
            assert_eq!(remaining, 0);
        }
    }

    #[test]
    fn state_coalesces_masks_and_does_not_strip_the_inner_space() {
        let t = LlamaToken(1);
        let decode = |_: &[LlamaToken]| " café".to_owned();
        assert_eq!(
            segments(&[t, MASK, MASK, t], true, decode),
            [json!("café"), json!(2), json!(" café")]
        );
        assert_eq!(
            segments(&[MASK, t], true, decode),
            [json!(1), json!(" café")]
        );
    }

    #[test]
    #[ignore = "requires the installed pinned Dream GGUF and the model-slot lock"]
    fn known_answer_and_right_context() {
        let path = std::env::var_os("TOT_TEST_DREAM_GGUF").expect("set TOT_TEST_DREAM_GGUF");
        let mut model = Dream::load(Path::new(&path)).expect("load Dream");
        for (right, answer) in [(" is Paris.", " France"), (" is Berlin.", " Germany")] {
            let mut frames = Vec::new();
            model
                .rewrite(
                    "The capital of",
                    " France",
                    right,
                    3,
                    |v| {
                        frames.push(v);
                        true
                    },
                    || false,
                )
                .unwrap();
            assert_eq!(frames[0], json!({"alts":3,"tokens":1,"steps":1}));
            assert_eq!(
                frames[2],
                json!({"alt":0,"text":answer,"keep":answer != " France"})
            );
            assert_eq!(frames.last().unwrap()["done"], true);
        }
    }
}
