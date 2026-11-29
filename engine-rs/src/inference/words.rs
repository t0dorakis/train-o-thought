//! A separate causal context for word tools. The shared backend does not imply
//! shared KV: Tab, the two language heads, candidate forks and scores are isolated.
mod spans;

use super::{BACKEND, CancelOnDrop};
use llama_cpp_2::{
    context::{LlamaContext, params::LlamaContextParams},
    llama_batch::LlamaBatch,
    model::{LlamaModel, params::LlamaModelParams},
    token::LlamaToken,
    token_type::LlamaTokenAttr,
};
use self_cell::self_cell;
use std::{
    num::NonZeroU32,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::sync::{OwnedRwLockReadGuard, OwnedSemaphorePermit};

const BATCH: usize = 256;
const CONTEXT: u32 = 32_768; // 6,000 scalars can each use up to four byte tokens.
pub(crate) const POOL: usize = 24;
const EN: i32 = 1;
const DE: i32 = 2;
const FIRST_FORK: i32 = 3;
const LOGIT_SOFTCAP: f32 = 30.; // Only the pinned Gemma 4 E2B words model uses this lane.

pub(crate) type SpanScore = (usize, usize, f64);
pub(crate) type Candidate = (String, f64);
type Result<T> = std::result::Result<T, String>;

#[derive(Default)]
pub(crate) struct WordsLane {
    model: Arc<Mutex<Option<(PathBuf, Words)>>>,
    ready: Arc<AtomicBool>,
}

impl WordsLane {
    pub(crate) fn ready(&self) -> bool {
        self.ready.load(Ordering::Acquire)
    }

    pub(crate) async fn unload(&self, path: Option<&Path>) -> std::io::Result<()> {
        if !self.ready() && path.is_some() {
            return Ok(());
        }
        let slot = self.model.clone();
        let ready = self.ready.clone();
        let path = path.map(Path::to_owned);
        tokio::task::spawn_blocking(move || {
            let mut slot = slot.lock().unwrap();
            if path.is_none() || slot.as_ref().is_some_and(|(p, _)| Some(p) == path.as_ref()) {
                *slot = None;
                ready.store(false, Ordering::Release);
            }
        })
        .await
        .map_err(std::io::Error::other)
    }

    pub(crate) async fn run<T: Send + 'static>(
        &self,
        path: PathBuf,
        admission: OwnedSemaphorePermit,
        models: OwnedRwLockReadGuard<()>,
        deadline: Duration,
        work: impl FnOnce(&mut Words, &AtomicBool) -> Result<T> + Send + 'static,
    ) -> Option<T> {
        let slot = self.model.clone();
        let ready = self.ready.clone();
        let cancel = CancelOnDrop(Arc::default());
        let cancelled = cancel.0.clone();
        let job = tokio::task::spawn_blocking(move || {
            let (_admission, _models) = (admission, models);
            let mut slot = slot.lock().unwrap();
            check(&cancelled)?;
            if slot.as_ref().is_none_or(|(p, _)| *p != path) {
                *slot = None;
                ready.store(false, Ordering::Release);
                let model = Words::load(&path, cancelled.clone())?;
                check(&cancelled)?;
                *slot = Some((path, model));
                ready.store(true, Ordering::Release);
            }
            let (_, model) = slot.as_mut().unwrap();
            work(model, &cancelled)
        });
        match tokio::time::timeout(deadline, job).await {
            Ok(Ok(Ok(value))) => Some(value),
            Ok(Ok(Err(reason))) => {
                eprintln!("native words request failed: {reason}");
                None
            }
            _ => None,
        }
    }
}

self_cell! {
    struct Session {
        owner: LlamaModel,
        #[covariant]
        dependent: LlamaContext,
    }
}

pub(crate) struct Words {
    session: Session,
    heads: [Vec<LlamaToken>; 2],
    starts: Vec<usize>,
    continuation: Vec<bool>,
    exponentials: Vec<f32>,
}

impl Words {
    fn load(path: &Path, cancelled: Arc<AtomicBool>) -> Result<Self> {
        let backend = BACKEND.as_ref().map_err(Clone::clone)?;
        let model = LlamaModel::load_from_file(
            backend,
            path,
            &LlamaModelParams::default()
                .with_n_gpu_layers(u32::MAX)
                .with_progress_callback(move |_| !cancelled.load(Ordering::Relaxed)),
        )
        .map_err(message)?;
        let softcap = model
            .meta_val_str("gemma4.final_logit_softcapping")
            .ok()
            .and_then(|value| value.parse::<f32>().ok());
        if softcap != Some(LOGIT_SOFTCAP) {
            return Err("unexpected words logit softcap".into());
        }
        let vocab = model.vocab();
        let mut starts = Vec::new();
        let mut continuation = Vec::new();
        for id in vocab.tokens() {
            let piece = vocab.text(id).and_then(|s| s.to_str().ok()).unwrap_or("");
            let letter = vocab.attr(id).0.contains(LlamaTokenAttr::Normal)
                && piece.chars().any(char::is_alphabetic);
            if letter && piece.starts_with('▁') {
                starts.push(id.0 as usize);
            }
            continuation.push(letter && !piece.starts_with('▁'));
        }
        let params = LlamaContextParams::default()
            .with_n_ctx(NonZeroU32::new(CONTEXT.min(model.n_ctx_train())))
            .with_n_batch(BATCH as u32)
            .with_n_ubatch(BATCH as u32)
            .with_n_threads(4)
            .with_n_threads_batch(4)
            .with_n_seq_max(FIRST_FORK as u32 + POOL as u32)
            .with_kv_unified(true)
            .with_swa_full(true);
        let session =
            Session::try_new(model, |model| model.new_context(backend, params)).map_err(message)?;
        Ok(Self {
            session,
            heads: Default::default(),
            starts,
            continuation,
            exponentials: Vec::new(),
        })
    }

    pub(crate) fn candidates(
        &mut self,
        head: &str,
        suffix: &str,
        german: bool,
        cancel: &AtomicBool,
    ) -> Result<Vec<Candidate>> {
        let (idx, seq) = if german { (1, DE) } else { (0, EN) };
        self.session.with_dependent_mut(|model, ctx| {
            let cache = &mut self.heads[idx];
            let mut batch = LlamaBatch::new(BATCH, 1);
            let vocab = model.vocab();
            let run = (|| {
                let full = vocab.tokenize(format!("{head}{suffix}").as_bytes(), true, false);
                if cache.is_empty() {
                    let ids = vocab.tokenize(head.as_bytes(), true, false);
                    decode(ctx, &mut batch, &ids, 0, seq, false, cancel)?;
                    *cache = ids;
                }
                // The colon/space boundary can resegment. Fork only an exact head.
                let prefix = if full.len() > cache.len() && full.starts_with(cache) {
                    ctx.copy_cache(seq, 0, cache.len() as i32);
                    cache.len()
                } else {
                    0
                };
                decode(ctx, &mut batch, &full[prefix..], prefix, 0, true, cancel)?;
                let logits = ctx.get_logits();
                let mut top = self.starts.clone();
                let order = |a: &usize, b: &usize| logits[*b].total_cmp(&logits[*a]).then(a.cmp(b));
                if top.len() > POOL {
                    top.select_nth_unstable_by(POOL, order);
                    top.truncate(POOL);
                }
                top.sort_unstable_by(order);
                let norm = normalizer(logits, &mut self.exponentials);
                let mut forks: Vec<_> = top
                    .into_iter()
                    .enumerate()
                    .map(|(i, id)| {
                        let seq = FIRST_FORK + i as i32;
                        Fork {
                            seq,
                            tokens: vec![LlamaToken(id as i32)],
                            lp: f64::from(logits[id]) - norm,
                            live: true,
                        }
                    })
                    .collect();
                for fork in &forks {
                    ctx.copy_cache(0, fork.seq, full.len() as i32);
                }
                for step in 0..3 {
                    check(cancel)?;
                    batch.clear();
                    for fork in forks.iter().filter(|f| f.live) {
                        batch
                            .add(
                                *fork.tokens.last().unwrap(),
                                (full.len() + step) as i32,
                                &[fork.seq],
                                true,
                            )
                            .map_err(message)?;
                    }
                    if batch.n_tokens() == 0 {
                        break;
                    }
                    ctx.decode(&mut batch).map_err(message)?;
                    for (row, fork) in forks.iter_mut().filter(|f| f.live).enumerate() {
                        let logits = ctx.get_logits_ith(row as i32);
                        let Some(id) = logits
                            .iter()
                            .enumerate()
                            .max_by(|(a, x), (b, y)| x.total_cmp(y).then(b.cmp(a)))
                            .map(|(id, _)| id)
                        else {
                            return Err("missing word logits".into());
                        };
                        fork.live = self.continuation[id];
                        if fork.live {
                            fork.tokens.push(LlamaToken(id as i32));
                            fork.lp += logprob(logits, id, &mut self.exponentials);
                        }
                    }
                }
                Ok(forks
                    .into_iter()
                    .filter_map(|fork| {
                        let mut bytes = Vec::new();
                        for id in fork.tokens {
                            vocab.token_to_piece_into(id, &mut bytes, false, None);
                        }
                        String::from_utf8(bytes).ok().map(|s| (s, fork.lp))
                    })
                    .collect())
            })();
            ctx.synchronize();
            if run.is_err() {
                let _ = ctx.clear_kv_cache_seq(None, None, None);
                self.heads = Default::default();
            } else {
                for seq in std::iter::once(0).chain(FIRST_FORK..FIRST_FORK + POOL as i32) {
                    let _ = ctx.clear_kv_cache_seq(Some(seq as u32), None, None);
                }
            }
            run
        })
    }

    pub(crate) fn score(&mut self, text: &str, cancel: &AtomicBool) -> Result<Vec<SpanScore>> {
        self.session.with_dependent_mut(|model, ctx| {
            let (tokens, spans) = spans::tokenize(&model.vocab(), text)?;
            if tokens.len() > ctx.n_ctx() as usize {
                return Err("text exceeds words context".into());
            }
            let result = (|| {
                let mut batch = LlamaBatch::new(BATCH, 1);
                let mut scored = Vec::with_capacity(spans.len());
                for (chunk, rows) in spans.chunks(BATCH).enumerate() {
                    check(cancel)?;
                    // Row i predicts token i+1. Retain KV across batches but
                    // request logits only where the target has a source span.
                    let offset = chunk * BATCH;
                    batch.clear();
                    for (row, &id) in tokens[offset..offset + rows.len()].iter().enumerate() {
                        batch
                            .add(id, (offset + row) as i32, &[0], rows[row].is_some())
                            .map_err(message)?;
                    }
                    ctx.decode(&mut batch).map_err(message)?;
                    for (row, span) in rows.iter().enumerate() {
                        if let Some((s, e)) = span {
                            let logits = ctx.get_logits_ith(row as i32);
                            let target = tokens[offset + row + 1].0 as usize;
                            scored.push((*s, *e, logprob(logits, target, &mut self.exponentials)));
                        }
                    }
                }
                Ok(scored)
            })();
            ctx.synchronize();
            let _ = ctx.clear_kv_cache_seq(Some(0), None, None);
            result
        })
    }
}

struct Fork {
    seq: i32,
    tokens: Vec<LlamaToken>,
    lp: f64,
    live: bool,
}

fn decode(
    ctx: &mut LlamaContext<'_>,
    batch: &mut LlamaBatch<'_>,
    tokens: &[LlamaToken],
    pos: usize,
    seq: i32,
    logits: bool,
    cancel: &AtomicBool,
) -> Result<()> {
    for (chunk, ids) in tokens.chunks(BATCH).enumerate() {
        check(cancel)?;
        batch.clear();
        for (row, &id) in ids.iter().enumerate() {
            let i = chunk * BATCH + row;
            batch
                .add(
                    id,
                    (pos + i) as i32,
                    &[seq],
                    logits && i + 1 == tokens.len(),
                )
                .map_err(message)?;
        }
        ctx.decode(batch).map_err(message)?;
    }
    Ok(())
}

fn logprob(logits: &[f32], id: usize, scratch: &mut Vec<f32>) -> f64 {
    f64::from(logits[id]) - normalizer(logits, scratch)
}

fn normalizer(logits: &[f32], scratch: &mut Vec<f32>) -> f64 {
    // Gemma 4 softcaps logits to ±30: exp(logit) and its vocabulary-wide
    // sum are comfortably in range for f32, so no max scan or shift needed.
    debug_assert!(logits.first().is_some_and(|v| v.abs() <= LOGIT_SOFTCAP));
    scratch.resize(logits.len(), 0.);
    #[cfg(target_os = "macos")]
    let sum = {
        #[link(name = "Accelerate", kind = "framework")]
        unsafe extern "C" {
            fn vvexpf(out: *mut f32, input: *const f32, n: *const i32);
            fn vDSP_sve(input: *const f32, stride: isize, out: *mut f32, n: usize);
        }
        let mut sum = 0.;
        // SAFETY: the buffers are disjoint, contain len floats, and the
        // routines read/write only len elements at stride one.
        unsafe {
            vvexpf(
                scratch.as_mut_ptr(),
                logits.as_ptr(),
                &(logits.len() as i32),
            );
            vDSP_sve(scratch.as_ptr(), 1, &mut sum, scratch.len());
        }
        f64::from(sum)
    };
    #[cfg(not(target_os = "macos"))]
    let sum = logits.iter().map(|x| f64::from(x.exp())).sum::<f64>();
    sum.ln()
}

fn check(cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Ordering::Relaxed) {
        Err("cancelled".into())
    } else {
        Ok(())
    }
}

fn message(err: impl std::fmt::Display) -> String {
    err.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vectorized_target_logprob_matches_stable_f64_reference() {
        // Exercise the full Gemma vocabulary at the softcap extremes, plus
        // cases without high logits that could hide absolute sum error.
        for (lo, hi) in [(-30., 30.), (-30., -25.), (25., 30.), (-1., 1.)] {
            let logits: Vec<_> = (0..262_144)
                .map(|i| lo + (hi - lo) * ((i * 31 % 1003) as f32 / 1002.))
                .collect();
            let expected = f64::from(hi)
                + logits
                    .iter()
                    .map(|&x| (f64::from(x) - f64::from(hi)).exp())
                    .sum::<f64>()
                    .ln();
            let mut scratch = Vec::new();
            for target in [0, 33, logits.len() - 1] {
                let actual = logprob(&logits, target, &mut scratch);
                assert!((actual - (f64::from(logits[target]) - expected)).abs() < 0.000_01);
            }
        }
    }
}
