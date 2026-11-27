---
title: "Local inference runtimes on Apple silicon for ultra-low-latency inline completion (late 2026)"
created: 2026-11-27
updated: 2026-11-27
status: draft
mode: deep
source-count: @@COUNT@@
---

# Local inference runtimes on Apple silicon for ultra-low-latency inline completion (late 2026)

## Executive Summary

The owner's suspicion is half right. On Apple silicon in late 2026, MLX is the engine that vendors optimise first: Ollama moved its Mac backend to MLX [1], Exo and LM Studio build on it [22][26], and the fastest Inkling 2 Mini numbers all come from MLX-based stacks [10][28]. But llama.cpp is not obsolete. It shipped v1.1.0 on 2026-11-26 with Inkling 2 Mini and a DSpark draft method [16], it is what the baseline competitor Cotypist ships [38], and I found no independent, same-quant, same-prompt measurement that shows an MLX win on small models for a cache-hit completion workload.

For a tab-completion product the runtime matters less than four things: a token-granular prefix cache, a raw continuation path with no reasoning preamble, a warm resident model, and a short output cap. Inkling 2 Mini is a chat model whose template can still think at the lowest effort setting [10][12], so the preamble is the largest unmeasured risk to the 300 ms goal. Speculative decoding (DSpark, MTP) raises throughput on repeated text but does not shorten time to first token, and sources disagree on whether it helps prose [10][12][29].

Recommendation: run a local sidecar, not an embedded runtime. Stand up stock mlx-lm with a Gemma 4 E2B base checkpoint first, because mlx-lm has `/v1/completions`, an LRU prompt cache and Gemma 4 support [2][4][40]. In parallel, run Inkling 2 Mini through mlx-vlm and, as an A/B control, llama-server on the same prompts [16][17]. Skip TokenSpeed (no Apple silicon support) [19][20], Exo (cluster tool) [22], and Rust MLX bindings (unofficial, no Inkling) [31] for today.

## Introduction

**Question.** Which runtime should Handschrift use to run a local model for inline, ghost-text completion of 3 to 15 words on an M4 Max with 36 GB, with the first word visible in about 300 ms, given that the owner doubts llama.cpp is still the best choice?

**Scope.** The report covers MLX and its servers (mlx-lm, mlx-vlm, vllm-mlx, oMLX, MTPLX, LM Studio's engine), Ollama, llama.cpp, TokenSpeed, Exo, Apple's Foundation Models framework, MLX Swift, and Rust-callable options (mistral.rs, mlx-rs, candle). For each it asks six things: release recency, Apple-silicon performance evidence, prefix caching, raw continuation or fill-in-the-middle support, how to run it next to a Rust app, and maturity. It then ranks the latency tricks that matter for tab completion.

**Method.** I ran the deep-research workflow. I read primary sources first (GitHub release feeds through the GitHub API, README and server files from the repositories, Hugging Face model cards, the DSpark paper) and used web search to find them. I did not download weights or run any model, because another agent is benchmarking on the same machine. Every number below is therefore a third-party figure. I mark which ones are vendor or self-reported.

**Assumptions.** Today is 2026-11-27. Candidate models are Inkling 2 Mini (released 2026-11-20 per the project docs; the Hugging Face repo was created 2026-11-17 [41]) and Gemma 4 E2B or E4B. The prompt is a fixed style block plus the current document, so the prefix is large and the new part per request is small. Suggestions are short.

**A note on ranking.** I rank runtimes by four constraints in this order: it can load the model, it offers raw continuation without a reasoning preamble, its prefix cache works at token granularity including rewind, and it yields the first visible word quickly. Raw tokens per second comes last, because a completion is 20 to 30 tokens long.

## Finding 1: MLX is the fast path on Apple silicon, but "MLX" is several different things

**Release recency.** MLX core is in active weekly-to-monthly release: v0.32.5 was published 2026-11-25, v0.32.4 on 2026-10-14 [5]. mlx-lm v0.32.2 landed 2026-10-16, after a long gap since v0.31.3 on 2026-04-22 [6]. mlx-vlm is on a roughly weekly cadence: v0.8.1 on 2026-11-23, v0.8.0 on 2026-11-16 [9]. mlx-swift 0.33.0 came out 2026-10-27 [33].

**The Inkling gap in mlx-lm.** The Hugging Face launch post says Thinking Machines "upstreamed MLX support to the mlx-lm project" and gives an `mlx_lm generate --model thinkingmachines/Inkling-2-Mini` example [15]. At the time of writing, the mlx-lm main branch has no Inkling model file, and two Inkling pull requests are open: #2061 (opened 2026-11-13) and #2086 (opened 2026-11-20, draft) [7]. The latest mlx-lm release (v0.32.2, October) predates the model [6]. So the official example works only from a source branch, not from a release. mlx-vlm is further along: its repository has `inkling` and `inkling2` model directories [46], and v0.8.0 and v0.8.1 release notes mention Inkling [9]. A downstream package states that Inkling support merged into the Neywa-Labs fork of mlx-vlm on 2026-11-20 via PR #2778 and was not yet in a PyPI release at that time [10]. Treat "which package version loads Inkling cleanly" as something to verify by installing it, not as settled.

**Prompt and KV cache in mlx-lm.** `mlx_lm.server` keeps an LRU prompt cache (`LRUPromptCache`) keyed by token sequences. For each request it calls `fetch_nearest_cache`, prefills only the uncached remainder, and reports the hit as `cached_tokens` in the usage block [4]. Cache size is bounded by `--prompt-cache-size` and `--prompt-cache-bytes` [4]. The README notes KV-cache quantisation (`--kv-bits`) but also that a quantised cache disables batching [2]. Trimming a cache back to an earlier prefix works only for trimmable cache types. Hybrid models with recurrent state fail this check: issue #1446 reports "ArraysCache is not trimmable" when speculative decoding is combined with a Qwen target [8]. LM Studio's engine post makes the same point for Gemma 4 and Qwen 3.5/3.6, whose sliding-window and hybrid attention make rewinding to an earlier prefix harder [26].

**Raw completion endpoint.** The server routes `/v1/completions` as well as `/v1/chat/completions` [4]. The documented request fields include `max_tokens` (default 512), `stream`, `stop`, `temperature` (default 0.0), `logit_bias`, `draft_model` and `num_draft_tokens` (default 3) [2]. The README states the server is "not recommended for production" because it has only basic security checks [2], which is acceptable for a loopback sidecar. There is also an experimental `mlx_lm.server_v2` with continuous batching, `/health` and OpenAI-format errors, but it does not yet support speculative decoding, KV-cache quantisation or models without a chat template [3].

**Speculative decoding in mlx-lm.** The classic draft-model path exists in the server through `--draft-model` [2][4]. Using a draft model makes the generator non-batchable in the code (`is_batchable = draft_model is None`) [4], and it needs a trimmable cache [8]. Neither mlx-lm releases nor the server page mention DSpark or MTP drafters natively. The DSpark and MTP paths live in mlx-vlm and in third-party servers (Finding 2) [10][27][28].

**Performance evidence.** Apple's own research post says the M5 GPU's neural accelerators speed up prompt processing and need macOS 26.2 or later [34]. An M4 Max has no such units, and MTPLX states that M3 and M4 Macs "take a code path without the M5's tensor units" [28]. The evidence for ~3B-active models on M4-class chips is thin and mostly community-reported (Finding 2).

**Maturity.** MLX is MIT-licensed, 29k stars, with commits on the day of writing [5]. mlx-lm has 7.8k stars [6]. The Python servers are explicitly non-production. The core is solid; the serving layer is the weak part.

## Finding 2: The Inkling 2 Mini evidence on Apple silicon is real but mostly M5-class, and every number comes from a different stack

Inkling 2 Mini is a 26.4B parameter mixture-of-experts model with 3.4B active parameters. Its middle 12 of 24 layers run three times, which gives 48 layer applications per token. Thinking Machines puts the effective active size at 5.4B because each extra pass adds about 1.0B [14]. The checkpoint is about 20 GB in mixed NVFP4 and MXFP8, and the stated Apple target is 32 GB or more [14]. The card names Ollama and Exo Labs as the supported Apple-silicon runtimes [14].

**Stock MLX speeds.** On a Mac mini M4 Pro with 48 GB, greedy decoding of the as-shipped weights ran at 25.9 tok/s, and an affine 4-bit requantisation ran at 31.1 tok/s (about 20% faster), with peak memory of 20.3 GiB versus 15.5 GiB [12]. That is the only M4-class table with a controlled quant comparison that I found. A single Hugging Face card for an 8-bit build reports 84 tok/s decode and about 1,010 tok/s prompt processing on an M4 Max through `mlx-serve` (single source, seen through a search summary only) [50]. An independent repository measured the official weights on an M4 Max Mac Studio with 64 GB: about 60 tok/s writing at a 4k prompt without a draft and 78 to 82 tok/s with the draft, after its own patches; 32k-token prompts were read at about 900 tok/s [29]. The same repository also reports 44.0 tok/s for the baseline server at 4k before its fixes [29]. The M4 Max has roughly twice the memory bandwidth of the M4 Pro (my background knowledge; not verified in a source here), which fits the jump from 31 to 60 or more tok/s.

**M5-class figures (do not transfer to the owner's M4 Max).** On an M5 Max, a custom Inkling build reaches 84.1 tok/s plain decode at a 1K prompt, against 40.7 for the original MLX-VLM code path [10]. MTPLX reports 128.8 tok/s peak decode with its own Metal kernels, and a first token after 1.69 s for a new 4,142-token prompt (mean of three runs) [28]. Exo reports 125 tok/s decode and 1,750 tok/s prefill on a 48 GB M5 Max, and 210 tok/s on a 96 GB M5 Ultra, using an engine it describes as upcoming [23]. These are vendor claims. They do show that the same model on the same chip class varies by a factor of two to three depending on the runtime.

**DSpark and MTP drafts.** DSpark is the draft design from the paper "DSpark: Confidence-Scheduled Speculative Decoding with Semi-Autoregressive Generation" (DeepSeek-AI and Peking University, submitted 2026-07-06): a parallel drafter with a lightweight sequential head, plus a verifier that picks the verify length from draft confidence [37]. For Inkling the draft is a 0.64 GB file (`mtp.safetensors`) bundled in the model repository [10][11]. The results disagree:

- inkling2-mlx on an M5 Max: DSpark gives 125 tok/s on text that repeats earlier text, but on ordinary chat it is slower than plain decode (64.3 tok/s with drafting versus about 86 plain), so the project added an auto-off policy [10][11]. Its README says drafting "pays mainly on text that repeats what came before (code edits, rewrites, structured output)" [10].
- VisualInference on an M4 Pro: the card says the speed section "shows it is not a dependable gain" [12], and a search summary of the card reports DSpark slower in three of three cases for the 4-bit build.
- netprojects on an M5 Max: speedups of x1.29 to x1.84 depending on quantisation and block size [11].
- tomascupr on an M4 Max: 78 to 82 tok/s with the draft against about 60 without, at a 4k prompt [29].
- Quorafind's server notes that DSpark "verifies only when it pays" on this looped model, because each extra verified token costs another loop pass [13].
- The default block size of 8 is slower than 3 or 4 [10][13].

My reading: for free-form prose continuation, DSpark is not a reliable win and may lose. It cannot help time to first token at all, because drafting begins after the first token. It could help if Handschrift later adds a "rewrite" mode.

**Reasoning preamble.** The Inkling chat template takes a `reasoning_effort` value. Two independent cards state that `none` does not fully disable reasoning, that reasoning counts against `max_tokens`, and that a small limit can produce an empty answer [10][12]. For Handschrift this is the main risk: a chat-tuned model that opens with hidden thinking cannot produce a first visible word in 300 ms. Whether a raw prompt (the document so far placed inside an already opened assistant turn, bypassing the thinking channel) avoids this is **not measured anywhere I found**. It must be tested first, before any runtime comparison.

**Quantisation formats.** MLX documents four quantisation modes: `affine`, `mxfp4`, `mxfp8` and `nvfp4`, with group sizes 32 for the MX modes and 16 for NVFP4 [42]. The official Inkling checkpoint loads in its native NVFP4 and MXFP8 without reconversion [14][15]. Whether M4 has hardware FP4 support is not stated in any source I read, and the M4 Pro table suggests no speed advantage for the native formats: affine 4-bit was about 20% faster [12]. The VisualInference card also reports "no measurable loss" for its 4-bit build (+0.002 nats held-out loss) and a more visible loss at 2-bit (+10% perplexity) [12]. So for the owner's M4 Max, test the affine 4-bit and 3-bit builds before the lossless 19.5 GB build.

**Memory on 36 GB.** The lossless 4/8-bit build peaked at 26.9 GB with a 4K prompt at default settings on an M5 Max, and at 21.4 to 22.3 GB with `prefill_step_size` 256 or 512 [11]. A 36 GB Mac's default GPU memory limit is roughly 75% (my background knowledge), so the lossless build is tight while another agent is also benchmarking. The 4-bit build (14.8 GiB weights) and 3-bit build (11.9 GiB) leave room [12].
