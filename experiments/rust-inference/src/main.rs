//! Offline, one-model probe; serving and scheduling are deliberately out of scope.
#[path = "../../../engine-rs/src/prompt.rs"]
mod prompt;
mod scores;

use llama_cpp_2::{
    context::{LlamaContext, params::LlamaContextParams},
    llama_backend::LlamaBackend,
    llama_batch::LlamaBatch,
    model::{LlamaModel, params::LlamaModelParams},
    token::LlamaToken,
    vocab::LlamaVocab,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    env, error::Error, fs, io, num::NonZeroU32, path::Path, process::Command, time::Instant,
};

type Result<T> = std::result::Result<T, Box<dyn Error>>;
const LIMIT: usize = 12;
const BATCH: usize = 256;
const CONTEXT: u32 = 8192;

#[derive(Deserialize)]
struct Input {
    voice: String,
    drafts: Vec<String>,
}

#[derive(Deserialize, Serialize)]
struct Case {
    draft: String,
    prompt: String,
}

#[derive(Deserialize)]
struct MlxRow {
    raw: String,
    tokens: usize,
}

#[derive(Serialize)]
struct Tab {
    suggestion: String,
    ms: f64,
    tokens: usize,
    prompt_tokens: usize,
    cached_tokens: usize,
    top2: Vec<Vec<scores::TokenScore>>,
}

fn main() -> Result<()> {
    let args = env::args().collect::<Vec<_>>();
    match args.get(1..).unwrap_or(&[]) {
        [mode, input] if mode == "prompts" => {
            let Input { voice, drafts } = read_json::<Input>(input)?;
            let cases = drafts
                .into_iter()
                .map(|draft| Case {
                    prompt: prompt::base_prompt(&voice, &draft),
                    draft,
                })
                .collect::<Vec<_>>();
            print_json(&cases)
        }
        [mode, cases, rows] if mode == "shape-mlx" => {
            let cases = read_json::<Vec<Case>>(cases)?;
            let rows = read_json::<Vec<MlxRow>>(rows)?;
            if rows.len() != cases.len() {
                return Err(io::Error::other("MLX row count does not match prompts").into());
            }
            let suggestions = cases
                .iter()
                .zip(rows)
                .map(|(case, row)| prompt::shape(&row.raw, &case.draft, 1, row.tokens >= LIMIT))
                .collect::<Vec<_>>();
            print_json(&suggestions)
        }
        [mode, weights, input, cases] if mode == "run" => {
            let input = read_json::<Input>(input)?;
            run(Path::new(weights), &input.voice, &read_json::<Vec<Case>>(cases)?)
        }
        _ => Err(io::Error::other(
            "usage: tot-rust-inference prompts INPUT.json | shape-mlx CASES.json MLX.json | run MODEL.gguf INPUT.json CASES.json",
        )
        .into()),
    }
}

fn read_json<T: serde::de::DeserializeOwned>(path: &str) -> Result<T> {
    Ok(serde_json::from_slice(&fs::read(path)?)?)
}

fn print_json(value: &impl Serialize) -> Result<()> {
    serde_json::to_writer_pretty(io::stdout().lock(), value)?;
    println!();
    Ok(())
}

fn run(weights: &Path, voice: &str, cases: &[Case]) -> Result<()> {
    if cases.is_empty() || !weights.is_file() || voice.trim().is_empty() {
        return Err(
            io::Error::other("need an existing GGUF, prompts and a non-empty voice").into(),
        );
    }
    let init = Instant::now();
    let backend = LlamaBackend::init()?;
    if !backend.supports_gpu_offload() {
        return Err(io::Error::other("GPU offload unavailable; not a Metal result").into());
    }
    let model = LlamaModel::load_from_file(
        &backend,
        weights,
        &LlamaModelParams::default().with_n_gpu_layers(u32::MAX),
    )?;
    let load_ms = ms(init);
    let (context_ms, prime_ms, cold, uncached, cached, warm, edits, warm_rss_kib) = {
        let start = Instant::now();
        let mut context = model.new_context(&backend, params(1))?;
        let context_ms = ms(start);
        let vocab = model.vocab();
        let head = encode(&vocab, &prompt::base_prompt(voice, ""));
        let prefix_len = cases.iter().fold(head.len(), |len, case| {
            shared_prefix(&head[..len], &encode(&vocab, &case.prompt))
        });
        if prefix_len <= 1 {
            return Err(io::Error::other("no common voice tokens to cache").into());
        }
        let mut batch = LlamaBatch::new(BATCH, 1);
        // First decode includes first-use Metal work, after model/context creation.
        let cold = tab(&mut context, &mut batch, &vocab, &cases[0], 0)?;
        let uncached = tab(&mut context, &mut batch, &vocab, &cases[0], 0)?;
        context.clear_kv_cache();
        let start = Instant::now();
        prefill(&mut context, &mut batch, &head[..prefix_len], 0)?;
        context.synchronize();
        let prime_ms = ms(start);
        let cached = tab(&mut context, &mut batch, &vocab, &cases[0], prefix_len)?;
        let token_ids = |tab: &Tab| tab.top2.iter().map(|row| row[0].id).collect::<Vec<_>>();
        if uncached.suggestion != cached.suggestion || token_ids(&uncached) != token_ids(&cached) {
            return Err(io::Error::other("KV replay changed the first completion").into());
        }
        let warm = cases
            .iter()
            .map(|case| tab(&mut context, &mut batch, &vocab, case, prefix_len))
            .collect::<Result<Vec<_>>>()?;
        // Retain the common draft prefix too, for a closer match to MLX's
        // nearest-cache path. Start from the same voice-only prefix.
        let mut edits = Vec::with_capacity(cases.len());
        let mut previous = head[..prefix_len].to_vec();
        for case in cases {
            let tokens = encode(&vocab, &case.prompt);
            let prefix = shared_prefix(&previous, &tokens);
            edits.push(tab(&mut context, &mut batch, &vocab, case, prefix)?);
            previous = tokens;
        }
        (
            context_ms,
            prime_ms,
            cold,
            uncached,
            cached,
            warm,
            edits,
            rss_kib()?,
        )
    };
    let mut context = model.new_context(&backend, params(scores::POOL as u32 + 1))?;
    let words = scores::probe(&mut context, &model.vocab())?;
    print_json(&json!({
        "load_ms": load_ms, "context_ms": context_ms, "prime_ms": prime_ms,
        "first_uncached": cold, "warm_uncached": uncached, "first_cached": cached, "warm": warm,
        "edits": edits, "tab_rss_kib": warm_rss_kib, "words": words,
    }))
}

fn params(sequences: u32) -> LlamaContextParams {
    LlamaContextParams::default()
        .with_n_ctx(NonZeroU32::new(CONTEXT))
        .with_n_batch(BATCH as u32)
        .with_n_ubatch(BATCH as u32)
        .with_n_seq_max(sequences)
        .with_n_threads(4)
        .with_n_threads_batch(4)
        .with_kv_unified(true)
        // Keep the cached voice intact across suffix rollbacks, including SWA layers.
        .with_swa_full(true)
}

fn encode(vocab: &LlamaVocab<'_>, text: &str) -> Vec<LlamaToken> {
    vocab.tokenize(text.as_bytes(), true, true)
}

fn shared_prefix(a: &[LlamaToken], b: &[LlamaToken]) -> usize {
    a.iter().zip(b).take_while(|(a, b)| a == b).count()
}

fn prefill(
    context: &mut LlamaContext<'_>,
    batch: &mut LlamaBatch<'_>,
    tokens: &[LlamaToken],
    start: usize,
) -> Result<()> {
    for offset in (start..tokens.len()).step_by(BATCH) {
        batch.clear();
        for (i, &id) in tokens.iter().enumerate().skip(offset).take(BATCH) {
            batch.add(id, i32::try_from(i)?, &[0], i + 1 == tokens.len())?;
        }
        context.decode(batch)?;
    }
    Ok(())
}

fn tab(
    context: &mut LlamaContext<'_>,
    batch: &mut LlamaBatch<'_>,
    vocab: &LlamaVocab<'_>,
    case: &Case,
    prefix: usize,
) -> Result<Tab> {
    let start = Instant::now();
    let tokens = encode(vocab, &case.prompt);
    if tokens.is_empty() || tokens.len() + LIMIT > context.n_ctx() as usize {
        return Err(io::Error::other("Tab prompt is empty or exceeds context").into());
    }
    // The final prompt token must run again to produce the next-token logits.
    let cached_tokens = prefix.min(tokens.len() - 1);
    if !context.clear_kv_cache_seq(Some(0), Some(u32::try_from(cached_tokens)?), None)? {
        return Err(io::Error::other("KV suffix removal failed").into());
    }
    prefill(context, batch, &tokens, cached_tokens)?;
    let mut bytes = Vec::new();
    let mut top2 = Vec::new();
    for i in 0..LIMIT {
        let logits = context.get_logits();
        let ranked = scores::top(logits, 0..logits.len(), 2);
        let id = LlamaToken(i32::try_from(ranked[0].id)?);
        top2.push(ranked);
        if vocab.is_eog(id) {
            break;
        }
        vocab.token_to_piece_into(id, &mut bytes, false, None);
        if bytes.contains(&b'\n') || i + 1 == LIMIT {
            break;
        }
        batch.clear();
        batch.add(id, i32::try_from(tokens.len() + i)?, &[0], true)?;
        context.decode(batch)?;
    }
    let suggestion = prompt::shape(
        &String::from_utf8_lossy(&bytes),
        &case.draft,
        1,
        top2.len() == LIMIT,
    );
    Ok(Tab {
        suggestion,
        ms: ms(start),
        tokens: top2.len(),
        prompt_tokens: tokens.len(),
        cached_tokens,
        top2,
    })
}

fn ms(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.0
}

fn rss_kib() -> Result<u64> {
    let output = Command::new("ps")
        .args(["-o", "rss=", "-p", &std::process::id().to_string()])
        .output()?;
    Ok(std::str::from_utf8(&output.stdout)?.trim().parse()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_uses_only_identical_leading_token_ids() {
        let ids = |items: &[i32]| items.iter().copied().map(LlamaToken).collect::<Vec<_>>();
        assert_eq!(shared_prefix(&ids(&[1, 2, 3]), &ids(&[1, 4, 3])), 1);
        assert_eq!(shared_prefix(&ids(&[1, 2, 3]), &ids(&[1, 2])), 2);
        assert_eq!(shared_prefix(&ids(&[1]), &[]), 0);
    }
}
