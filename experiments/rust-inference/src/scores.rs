//! Word probes: model probabilities, not the engine's word policy or byte spans.
use super::{BATCH, Result, encode, ms, prefill, rss_kib, shared_prefix};
use llama_cpp_2::{
    context::LlamaContext, llama_batch::LlamaBatch, token::LlamaToken, vocab::LlamaVocab,
};
use serde::Serialize;
use serde_json::{Value, json};
use std::{io, time::Instant};

pub const POOL: usize = 24;
const HEAD: &str = include_str!("../../../engine-rs/src/words/en.txt");
const WORD: &str = "careful:";
const PASSAGE: &str = include_str!("../../../engine/fixtures/en-ferry.txt");

#[derive(Debug, Serialize)]
pub struct TokenScore {
    pub id: usize,
    pub logprob: f64,
}

// Normalize over the whole vocabulary, even when ranking a filtered subset.
fn log_z(logits: &[f32], max: f32) -> f64 {
    f64::from(max)
        + logits
            .iter()
            .map(|&x| f64::from(x - max).exp())
            .sum::<f64>()
            .ln()
}

pub fn top(logits: &[f32], ids: impl IntoIterator<Item = usize>, k: usize) -> Vec<TokenScore> {
    let mut best = Vec::<(usize, f32)>::with_capacity(k + 1);
    for id in ids {
        let logit = logits[id];
        if best.len() == k && logit <= best[k - 1].1 {
            continue;
        }
        let pos = best.partition_point(|&(_, x)| x >= logit);
        best.insert(pos, (id, logit));
        best.truncate(k);
    }
    let z = log_z(
        logits,
        logits.iter().copied().fold(f32::NEG_INFINITY, f32::max),
    );
    best.into_iter()
        .map(|(id, x)| TokenScore {
            id,
            logprob: f64::from(x) - z,
        })
        .collect()
}

// Match the MLX word-start filter on the raw Gemma vocabulary (▁ is a space).
fn piece<'a>(vocab: &'a LlamaVocab<'_>, token: LlamaToken) -> &'a str {
    vocab
        .text(token)
        .and_then(|s| s.to_str().ok())
        .unwrap_or("")
}

pub fn probe(ctx: &mut LlamaContext<'_>, vocab: &LlamaVocab<'_>) -> Result<Value> {
    let starts = vocab
        .tokens()
        .filter(|&id| {
            let piece = piece(vocab, id);
            piece.starts_with('▁') && piece.chars().any(char::is_alphabetic)
        })
        .map(|id| usize::try_from(id.0))
        .collect::<std::result::Result<Vec<_>, _>>()?;
    if starts.len() < POOL {
        return Err(io::Error::other("expected a Gemma vocabulary with word starts").into());
    }
    let mut batch = LlamaBatch::new(BATCH, 1);
    let head = encode(vocab, HEAD);
    let full = encode(vocab, &format!("{HEAD}{WORD}"));
    let prefix = shared_prefix(&head, &full).min(full.len() - 1);
    prefill(ctx, &mut batch, &head[..prefix], 0)?;
    ctx.synchronize();

    let (first_ms, _, _) = thesaurus(ctx, vocab, &mut batch, &starts, &full, prefix)?;
    for seq in 1..=u32::try_from(POOL)? {
        ctx.clear_kv_cache_seq(Some(seq), None, None)?;
    }
    if !ctx.clear_kv_cache_seq(Some(0), Some(u32::try_from(prefix)?), None)? {
        return Err(io::Error::other("could not rewind to the thesaurus head").into());
    }
    let (thesaurus_ms, widths, candidates) =
        thesaurus(ctx, vocab, &mut batch, &starts, &full, prefix)?;
    let words_rss = rss_kib()?;
    ctx.clear_kv_cache();
    let start = Instant::now();
    let surprise = surprise(ctx, vocab, &mut batch)?;
    Ok(json!({
        "first_thesaurus_ms": first_ms, "thesaurus_ms": thesaurus_ms,
        "batch_widths": widths, "candidates": candidates,
        "rss_after_thesaurus_kib": words_rss, "surprise_ms": ms(start), "surprise": surprise,
    }))
}

fn thesaurus(
    ctx: &mut LlamaContext<'_>,
    vocab: &LlamaVocab<'_>,
    batch: &mut LlamaBatch<'_>,
    starts: &[usize],
    full: &[LlamaToken],
    prefix: usize,
) -> Result<(f64, Vec<i32>, Vec<Value>)> {
    let start = Instant::now();
    prefill(ctx, batch, full, prefix)?;
    let pool = top(ctx.get_logits(), starts.iter().copied(), POOL);
    let mut branches = Vec::with_capacity(POOL);
    for (i, score) in pool.into_iter().enumerate() {
        let seq = i32::try_from(i + 1)?;
        ctx.copy_kv_cache_seq(0, seq, None, None)?;
        branches.push((
            seq,
            vec![LlamaToken(i32::try_from(score.id)?)],
            score.logprob,
            false,
        ));
    }
    let mut widths = Vec::new();
    for depth in 0..3 {
        batch.clear();
        for (seq, ids, _, done) in &branches {
            if !done {
                batch.add(
                    *ids.last().unwrap(),
                    i32::try_from(full.len() + depth)?,
                    &[*seq],
                    true,
                )?;
            }
        }
        if batch.n_tokens() == 0 {
            break;
        }
        widths.push(batch.n_tokens());
        ctx.decode(batch)?;
        for (row, (_, ids, score, done)) in
            (0..).zip(branches.iter_mut().filter(|(_, _, _, done)| !done))
        {
            let logits = ctx.get_logits_ith(row);
            let best = &top(logits, 0..logits.len(), 1)[0];
            let id = LlamaToken(i32::try_from(best.id)?);
            let piece = piece(vocab, id);
            *done = vocab.is_eog(id)
                || piece.starts_with('▁')
                || !piece.chars().any(char::is_alphabetic);
            if !*done {
                ids.push(id);
                *score += best.logprob;
            }
        }
    }
    let candidates = branches.iter().map(|(_, ids, lp, _)| {
        json!({"word": String::from_utf8_lossy(&vocab.detokenize(ids, false, false)).trim(), "logprob": lp})
    }).collect::<Vec<_>>();
    Ok((ms(start), widths, candidates))
}

// Each predecessor predicts its next token. Keep the causal context across
// bounded logits batches; the final input token is a target only.
fn surprise(
    ctx: &mut LlamaContext<'_>,
    vocab: &LlamaVocab<'_>,
    batch: &mut LlamaBatch<'_>,
) -> Result<Vec<TokenScore>> {
    let tokens = encode(vocab, PASSAGE);
    let mut surprise = Vec::new();
    for (chunk, pairs) in tokens[1..].chunks(BATCH).enumerate() {
        let offset = chunk * BATCH;
        batch.clear();
        for (row, &predecessor) in tokens[offset..offset + pairs.len()].iter().enumerate() {
            batch.add(predecessor, i32::try_from(offset + row)?, &[0], true)?;
        }
        ctx.decode(batch)?;
        for (row, &target) in pairs.iter().enumerate() {
            let logits = ctx.get_logits_ith(i32::try_from(row)?);
            let z = log_z(
                logits,
                logits.iter().copied().fold(f32::NEG_INFINITY, f32::max),
            );
            let id = usize::try_from(target.0)?;
            surprise.push(TokenScore {
                id,
                logprob: f64::from(logits[id]) - z,
            });
        }
    }
    if !surprise.iter().all(|score| score.logprob.is_finite()) {
        return Err(io::Error::other("non-finite surprise scores").into());
    }
    Ok(surprise)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filtered_top_k_still_normalizes_against_every_token() {
        let scores = top(&[1001., 1000., 1000., 998.], [1, 2, 3], 2);
        assert_eq!(scores.iter().map(|s| s.id).collect::<Vec<_>>(), [1, 2]);
        let expected = 1. / (1_f64.exp() + 2. + (-2_f64).exp());
        assert!((scores[0].logprob.exp() - expected).abs() < 1e-12);
    }
}
