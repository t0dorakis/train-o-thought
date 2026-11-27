---
title: "Local inference runtimes on Apple silicon for ultra-low-latency inline completion (late 2026)"
created: 2026-11-27
updated: 2026-11-27
status: draft
mode: deep
source-count: 54
---

# Local inference runtimes on Apple silicon for ultra-low-latency inline completion (late 2026)

## Executive Summary

The owner's suspicion is half right. On Apple silicon in late 2026, MLX is the engine that vendors optimise first: Ollama moved its Mac backend to MLX [1], Exo and LM Studio build on it [22][26], and the fastest Inkling 2 Mini numbers all come from MLX-based stacks [10][28]. But llama.cpp is not obsolete. It shipped v1.1.0 on 2026-11-26 with Inkling 2 Mini and a DSpark draft method [16], it is what the baseline competitor Cotypist ships [38], and I found no same-quant, same-prompt measurement showing an MLX win for cache-hit completions.

For a tab-completion product the runtime matters less than four things: a token-granular prefix cache, a raw continuation path with no reasoning preamble, a warm resident model, and a short output cap. Inkling 2 Mini is a chat model whose template can still think at the lowest effort setting [10][12], so the preamble is the largest unmeasured risk to the 300 ms goal. Speculative decoding (DSpark, MTP) raises throughput on repeated text but does not shorten time to first token, and sources disagree on whether it helps prose [10][12][29].

Recommendation: run a local sidecar, not an embedded runtime. Stand up stock mlx-lm with a Gemma 4 E2B base checkpoint first, because mlx-lm has `/v1/completions`, an LRU prompt cache and Gemma 4 support [2][4][40]. In parallel, run Inkling 2 Mini through mlx-vlm and, as an A/B control, llama-server on the same prompts [16][17]. Skip TokenSpeed (no Apple silicon) [19][20], Exo [22], and Rust MLX bindings [31] for today.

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

## Finding 3: MLX-native servers add caching and speculation, at the cost of younger code

**vllm-mlx** (waybarrios, created 2025-12-06, Apache-2.0, 1.7k stars) released v0.6.0 on 2026-10-20 [24]. Its README lists continuous batching, a paged KV cache, a trie-based prefix cache shared across requests, an SSD-tiered cache, `--warm-prompts` to preload prefixes at startup (claimed 1.3 to 2.25x TTFT), `/v1/completions`, and `--enable-mtp` for supported models [24]. The companion paper reports 5.8x speedups on cached text queries, from the authors' own benchmarks [25]. Inkling is not named in the README sections I read.

**oMLX** (jundot, Apache-2.0, native SwiftUI menubar app) offers a hot-RAM plus cold-SSD block cache with prefix sharing and copy-on-write, continuous batching, and "Lightning MTP", native speculative decoding from a model's own MTP heads [27]. A community build of Inkling 2 Mini ships for it and needs oMLX 0.8.1 or later [47]. Reported MTP gains are 1.07x to 1.88x depending on model and context, self-reported [27].

**MTPLX** (youssofal, created 2026-05-02, Apache-2.0) is a Mac app and CLI with an OpenAI and Anthropic compatible server. It has its own Metal kernels for Inkling and reports exact sampling through rejection sampling [28]. All its headline numbers are M5 Max. It claims 1.6x on a 16 GB M4 Mac mini [28]. It is the youngest serious option, which fits the owner's recency rule, but it is a single-maintainer project and its speed claims are self-published.

**LM Studio's mlx-engine** (MIT; the app itself is closed source) saves KV state at fixed 256-token boundaries and restores the longest cached prefix, prefilling only the suffix. v1.8.5 (June 2026 post) cut repeated-image wall time from 23.79 s to 6.88 s on an M3 Max 36 GB, and the post gives no TTFT figure [26]. The 256-token checkpoint idea is directly useful for Handschrift's design (Finding 7). I did not verify its raw completions endpoint.

**inkling2-mlx** (internet-projects, created 2026-11-20, v0.2.8 on 2026-11-26) packages mlx-vlm plus Inkling kernels and tool parsing [10]. A separate project of the same name (Quorafind, created 2026-11-23, one star) ships a Rust launcher in front of a Python worker with prefix matching on conversation state and system-prompt snapshots [13]. Both are days old.

**Pattern.** Every server above solves the same problem, reuse of a shared prefix, with the same idea: key cached KV by token blocks. The differences are Python-only versus Swift shell, and who maintains the Inkling kernels.

## Finding 4: Ollama now runs on MLX on Mac, but its cache behaviour is the concern

Ollama announced an MLX backend on 2026-03-30 (0.19 preview) for Macs with more than 32 GB of unified memory [1]. On Qwen3.5-35B-A3B it reported prefill 1,810 tok/s and decode 112 tok/s on the MLX path against 1,154 and 58 on 0.18 (an M5-class test; the post gives no TTFT numbers) [1]. It also describes cache snapshots at points in the prompt and eviction that keeps shared prefixes longer [1]. The current release line is 0.40.x (0.40.18 on 2026-11-24) [51]. Thinking Machines lists Ollama as an Apple route for Inkling 2 Mini and says it runs on Macs with 32 GB [14][48]. The owner's 36 GB passes the stated threshold.

Concerns for completion use. Issue #18267 reported that the MLX runner restored its prefix cache only in multiples of 8,192 tokens, so a one-character edit re-prefilled up to 8,191 tokens (17 to 27 s on an M5 Max with a 27B model). It was closed on 2026-09-05 [39]; I did not verify the fix. Ollama's `/api/generate` documents `suffix` and cached-token reporting [39], but I found no evidence that suffix (fill-in-the-middle) works on the MLX runner. Ollama is a good Go sidecar with `keep_alive`, yet it hides cache control. I rate it a baseline to compare against, not the primary.

## Finding 5: llama.cpp is still strong, and it already loads Inkling

llama.cpp moved to v1.1.0 on 2026-11-26. The release adds Inkling 2 (text and vision) and Inkling 2 Mini, splits speculative decoding into `draft-dflash`, `draft-dflash2`, `draft-dspark` and `draft-lilicorr`, refactors slot scheduling with per-prompt running hashes, retries cached prompt restore, and brings Metal mat-vec tuning [16]. Native MTP speculative decoding merged in May 2026 behind a flag [18]. Inkling GGUFs are among the most downloaded variants (unsloth 2.4M, ggml-org 0.76M downloads) [41].

llama-server offers what completion needs: raw `/completion`, an `/infill` route with `--spm-infill`, prompt caching on by default, `--cache-reuse N` for KV shifting, and `--slot-save-path` for saving slot caches [17]. Cotypist, the baseline, says it runs "via llama.cpp" with Gemma 4 by default [38]. That proves the engine can deliver the product feel with a small model.

Evidence of a speed gap is weak. The numbers I found come from a vendor-affiliated post (stock llama.cpp at about 40 tok/s on copy-heavy prompts against 122 for a custom engine on an M5 Max) and from user reports mixing quants and tokenizer bugs, one of which found a tokenizer mismatch in a third-party llama.cpp build (user reports surfaced by search; a vendor-neutral write-up of MLX versus llama.cpp on Apple silicon is [45]). A llama.cpp pull request cut Gemma 4 E2B/E4B prompt-processing cost [53]. A comparative study of Apple-silicon runtimes exists but predates 2026 models [44]. Conclusion: llama.cpp is a fair control, not a loser. Verdict on the owner's belief: MLX leads for new-model optimisation on Apple silicon, but nobody has shown that gap to matter for cache-hit completions.

## Finding 6: TokenSpeed, Exo, Apple Foundation Models and MLX Swift

**TokenSpeed** (LightSeek Foundation, MIT, created 2026-05-06, v0.1.1 on 2026-10-06, 3k stars) is a data-center engine. Its README and Inkling day-0 post name only NVIDIA Blackwell and AMD Instinct hardware, with a C++ scheduler and Python execution plane [19][20][21]. It has no Apple silicon or Metal backend. Its 317 tok/s with MTP on four B200 GPUs says nothing about a Mac [20]. Not applicable.

**Exo** (Apache-2.0, 48k stars) is a cluster tool that pools devices over Thunderbolt with RDMA. It uses MLX as its backend and exposes OpenAI, Claude, Responses and Ollama-compatible APIs [22]. The last tagged release I saw is v1.0.71 on 2026-04-23 [22]. Its Inkling numbers come from an engine it calls "upcoming" [23]. Cluster tooling gives a single-Mac completion app nothing it needs.

**Apple Foundation Models.** WWDC26 added a `LanguageModel` protocol so a session can sit on Apple's model, Private Cloud Compute, third-party models, or an open MLX model through an `MLXLanguageModel` bridge; the pieces are in first macOS 27 and iOS 27 betas and marked Beta [35][56]. Apple's on-device window is documented at 4,096 tokens per session [35], too small for a style block plus a document, and the session API is built for chat with a session-bound KV cache that developers should not invalidate [36]. It offers no raw continuation. Not for today; revisit when macOS 27 ships.

**MLX Swift.** mlx-swift-lm is at a new 3.x major version with LLM and VLM implementations, grammar-constrained generation, and a `MLXFoundationModels` bridge [32]. It is the right path if Handschrift ever becomes a pure Swift app. The owner's stack is Rust with Rune, and Inkling support in Swift is unverified. Swama, a Swift server, shipped v2.5.1 on 2026-10-07 [49]; I did not evaluate it.

## Finding 7: Rust-callable options are real but not ready for Inkling

**mistral.rs** (MIT, v0.9.5 on 2026-10-19) is the most credible Rust-native engine. It has a Rust SDK, Metal support, paged attention that became the default on supported Metal models in v0.9.5, prefix caching including multimodal, and Gemma 4 support [30]. Its published benchmark tables I read cover GB10, B200 and H100, not Apple chips [30]. I did not find Inkling in its supported-model notes I read, so a looped model is unverified.

**mlx-rs** (oxiglade, Apache-2.0 and MIT, version 0.34.0, 396 stars) is unofficial; the README says "Project is in active development" and its example is Mistral text generation [31]. A fork's note warns that the Rust to C FFI boundary adds per-operation latency that shows on small models, and a different crate's note says its stream handle is thread-affine (both via search summaries). It has no Inkling model and would require porting a looped MoE with fused kernels, which is days of work.

**candle** (Hugging Face, 21k stars, pushed 2026-11-26) has a Metal backend, but the metal-candle project notes it favours correctness over speed, with optimisation planned later [43].

**Verdict.** Do not embed for the first version. A sidecar keeps the Python and Metal stack swappable and testable, which is the "swap and test" advantage that ARCHITECTURE.md already names. Revisit embedding only if sidecar start time or process management becomes a pain.

## Finding 8: The latency tricks that matter, ranked for tab completion

1. **Prefix caching with a checkpoint at the end of the style block.** The prompt is a fixed block (style samples) plus the document so far. Every request should reuse cached KV for everything but the characters typed since the last request. At roughly 900 to 1,000 tok/s prefill on M4 Max class hardware (sources [29][50]), a cold prefill of a 2,000-token prompt costs about 2 s, while a 20-token delta costs about 20 to 30 ms (my estimate from those rates). Cold prefill alone breaks the 300 ms goal, so cache misses are the real enemy. Edits in the middle of a document invalidate everything after the edit. Sliding-window and hybrid models cannot always rewind [8][26], so save an explicit copy of the cache after the style block and clone from it. This is a design inference from the cited limits, not something I saw tested.
2. **No reasoning preamble.** See Finding 2. Measure this before anything else.
3. **Short `max_tokens` and stop strings.** 15 words is about 20 to 25 tokens. Use `max_tokens` near 24 and stop at newline or sentence end [2]. Fewer tokens mean less looped compute: each Inkling token costs 48 layer applications, and one project measures about 7.3 ms per extra pass per token [13].
4. **Stream and cut at a word boundary.** Show the first word as soon as a space or punctuation token arrives. At 60 tok/s, a first word of one to three tokens is about 17 to 50 ms after prefill (estimate).
5. **Keep the model warm and cancel stale requests.** Load at app start, run one dummy request to compile Metal kernels, never unload. Cancel the in-flight request on each keystroke. Ollama has `keep_alive` [51]; vllm-mlx has `--warm-prompts` [24]; llama-server keeps the model resident.
6. **Quantisation.** Affine 4-bit ran about 20% faster than the shipped NVFP4/MXFP8 on an M4 Pro with no measurable loss [12]. M5 neural accelerators mostly speed prefill [34], which the owner's M4 Max lacks [28].
7. **Speculative decoding last.** It cannot reduce time to first token, may hurt on prose, and breaks batching and cache trimming in mlx-lm [4][8][10][12].

**Estimated budget (labelled estimate, not measurement).** Debounce 0 to 50 ms, local request 2 ms, delta prefill 20 to 70 ms, first token 17 ms, first word 17 to 50 ms more: about 60 to 190 ms on Inkling 2 Mini with a cache hit and no preamble. Gemma 4 E2B is smaller, with community decode figures from about 80 to 205 tok/s (hardware not always stated) [52], so it would sit lower.

## Finding 9: Side-by-side comparison

| Runtime | Release recency (checked 2026-11-27) | Prefix cache | Raw continuation | Inkling 2 Mini | Next to a Rust app | Maturity for this job |
|---|---|---|---|---|---|---|
| mlx-lm server | v0.32.2, 2026-10-16 [6] | LRU, token keyed, reports cached_tokens [4] | `/v1/completions` [4] | Not released, PRs open [7] | Loopback HTTP sidecar | Good, non-production label [2] |
| mlx-vlm | v0.8.1, 2026-11-23 [9] | Automatic prefix cache modules in repo, unverified [46] | Python API takes a raw string [10] | Yes, plus DSpark [10] | Python sidecar | Fast moving, days old for Inkling |
| vllm-mlx | v0.6.0, 2026-10-20 [24] | Trie, paged, SSD tier, warm prompts [24] | `/v1/completions` [24] | Not named | HTTP sidecar | Young, one maintainer |
| oMLX | Recent, date not retrieved [27] | Hot RAM plus SSD blocks [27] | Not verified | Community build [47] | Menubar app plus HTTP | Young |
| MTPLX | Created 2026-05-02 [28] | Prompt cache in server [28] | Not verified | Yes, own kernels [28] | App plus HTTP | Young, self-reported speeds |
| LM Studio engine | v1.8.5 era, June 2026 [26] | 256-token checkpoints [26] | Not verified | Reported by users | Closed app, local server | Mature app, closed source |
| Ollama 0.40.x | 2026-11-24 [51] | Snapshots, issue closed [1][39] | `raw`, `suffix` documented, MLX path unverified [39] | Yes [14][48] | Go server, easy | Mature, opaque cache |
| llama.cpp v1.1.0 | 2026-11-26 [16] | `cache_prompt`, `--cache-reuse`, slot save [17] | `/completion`, `/infill` [17] | Yes, plus DSpark [16] | llama-server sidecar or C API | Most mature |
| TokenSpeed | v0.1.1, 2026-10-06 [19] | Not stated | n/a | NVIDIA and AMD only [20] | n/a | Not on Apple silicon |
| Exo | v1.0.71, 2026-04-23 [22] | Not assessed | Chat APIs [22] | Yes, via upcoming engine [23] | HTTP | Cluster oriented |
| mistral.rs | v0.9.5, 2026-10-19 [30] | Prefix cache [30] | Rust SDK [30] | Not listed | Native crate | Good, Inkling unverified |
| mlx-rs | 0.34.0, date not retrieved [31] | None built in | Build it yourself | No | Native crate | Unofficial |
| Apple Foundation Models | WWDC26 beta [35] | Session-bound [36] | No | No | Swift only | Beta, 4,096 window [35] |

## Critique pass (red team)

The case for Inkling as the default is weakest where it matters most. If the preamble test fails, the 26B model has no advantage over a 2B base model for this task, and the report's lane B becomes a quality experiment only. The case for MLX over llama.cpp rests on vendor behaviour (Ollama and LM Studio both chose MLX for Mac) and on M5 results, not on a measured gap on the owner's chip. The cache-trimming argument is the most likely place for surprise: if mlx-lm's server handles Gemma 4 sliding-window caches by silently re-prefilling, the `cached_tokens` log will show it, and the checkpoint design is the fix. Finally, a looped model doubles per-token cache entries (48 caches for 24 layers of weights [13]), so memory pressure may force a smaller cache budget than the Gemma lane needs.

## Synthesis & Insights

The runtime question dissolves into a model question. The runtimes worth testing are mlx-lm (stock, for Gemma 4), mlx-vlm (for Inkling today), and llama-server (the control). Everything else is either off-platform (TokenSpeed), off-purpose (Exo, Apple FM today), or too young for this model (Rust bindings).

Inference: Inkling 2 Mini is a poor fit for ghost text in the first hour. It is chat-tuned, it runs 48 layer passes per token, it needs 15 to 20 GB of a 36 GB machine, its speed stack is days old, and its best speed numbers come from an M5 Max. Gemma 4 E2B has a pre-trained (non-chat) checkpoint [40], mlx-lm and llama.cpp both support it [2][53], and Cotypist already proves the product shape with it [38]. The architecture doc's bet on Inkling is worth keeping as the quality candidate, but the pipeline should work with Gemma first.

On the five-month rule: it fits models and app frameworks, not runtimes. MLX dates from 2023 but ships a release roughly every month (v0.32.5 on 2026-11-25) [5]. Judge runtimes by release cadence. By that test, mlx-lm (October release, Inkling not yet in a release), mlx-vlm (weekly), llama.cpp (v1.1.0 yesterday) and MTPLX (May 2026) all pass; Exo (April) lags.

## Limitations & Caveats

- No model was run. Every speed is third-party. Several are vendor or self-published (MTPLX, Exo, inkling2-mlx, oMLX).
- Few M4 Max numbers exist. The best are one repository with its own patches [29] and one single-source card [50]. M5 figures do not transfer [28][34].
- Some details came through search summaries only: the ddalcu card [50], the VisualInference DSpark result on M4 Pro, the llama.cpp-versus-custom-engine figures, the mlx-rs and candle notes. Treat them as hedged.
- Release dates were not retrieved for mlx-rs (tags show 0.34.0 as newest), candle, mlx-swift-lm, mlx-engine and oMLX, because GitHub calls timed out.
- I did not read mlx_vlm's server file (the fetch failed), so mlx-vlm's raw `/v1/completions` and text prefix cache are unverified. Its repository does contain automatic prefix cache modules (`apc.py`) [46].
- Ollama's MLX cache fix after issue #18267 is unverified [39].
- Sources conflict on DSpark benefit [10][11][12][29] and on Ollama's MLX enablement (variable name and memory floor); the official blog says more than 32 GB [1].
- Memory-limit and bandwidth statements marked "background knowledge" are not cited.

## Recommendations

1. **Today, lane A (ship):** run `mlx_lm.server` with a 4-bit Gemma 4 E2B pre-trained checkpoint (convert it with mlx_lm.convert if no MLX base build exists), bound to loopback, called from Rust with streaming `/v1/completions`, `max_tokens` about 24, a stop list, and a warm-up call at launch [2][4][40]. Log `cached_tokens` on every call to prove cache hits [4].
2. **Today, lane B (quality):** run Inkling 2 Mini on mlx-vlm (pin a commit or the 0.8.1 release) with the affine 4-bit build, `prefill_step_size` 256, and a hand-built raw prompt [9][11][12]. First measure whether any thinking text appears before the first visible token. If it does, drop Inkling for this product.
3. **Control:** run llama-server v1.1.0 with the same GGUF family on the same prompts. This settles the owner's llama.cpp question with data from the owner's own machine [16][17].
4. **Design:** keep a cloned cache snapshot after the style block; treat any edit before the cursor as a rebuild from that snapshot.
5. **Architecture answers.** Runtime and the five-month rule: apply it to models and frameworks, and judge runtimes by release cadence. Embed or sidecar: sidecar now, since no Rust-native engine runs Inkling today [30][31][43].
6. **Do not use today:** TokenSpeed, Exo, Apple Foundation Models, mlx-rs, candle. Revisit Apple FM after macOS 27 and mistral.rs when it lists Inkling.
7. **Handoff to the benchmark agent:** measure p50 and p95 time to first visible word with cache hit, with a 20-token delta, with a cold prefix, and after a backspace. Compare 4-bit affine against native formats, DSpark on and off, and the three runtimes.

## Bibliography

[1] Ollama (2026). "Ollama is now powered by MLX on Apple Silicon in preview". Ollama Blog. https://ollama.com/blog/mlx (retrieved 2026-11-27)
[2] ml-explore (2026). "HTTP Model Server (SERVER.md)". mlx-lm. https://github.com/ml-explore/mlx-lm/blob/main/mlx_lm/SERVER.md
[3] ml-explore (2026). "Experimental HTTP Model Server (SERVER_V2.md)". mlx-lm. https://github.com/ml-explore/mlx-lm/blob/main/mlx_lm/SERVER_V2.md
[4] ml-explore (2026). "server.py". mlx-lm. https://github.com/ml-explore/mlx-lm/blob/main/mlx_lm/server.py
[5] ml-explore (2026). "Releases, ml-explore/mlx" (v0.32.5, 2026-11-25). GitHub. https://github.com/ml-explore/mlx/releases
[6] ml-explore (2026). "Releases, ml-explore/mlx-lm" (v0.32.2, 2026-10-16). GitHub. https://github.com/ml-explore/mlx-lm/releases
[7] ml-explore (2026). "Add Inkling 2 model (#2061)" and "Add Inkling 2 Mini model (#2086)". mlx-lm pull requests. https://github.com/ml-explore/mlx-lm/pull/2061 and https://github.com/ml-explore/mlx-lm/pull/2086
[8] mlx-lm issue (2026). "mlx_lm.server speculative decoding fails on Qwen 35B target: ArraysCache is not trimmable (#1446)". GitHub. https://github.com/ml-explore/mlx-lm/issues/1446
[9] Blaizzy (2026). "Releases, mlx-vlm" (v0.8.1, 2026-11-23). GitHub. https://github.com/Blaizzy/mlx-vlm/releases
[10] internet-projects / NetProjects (2026). "inkling2-mlx README (v0.2.8)". GitHub. https://github.com/internet-projects/inkling2-mlx
[11] netprojects (2026). "Inkling-2-Mini-MLX-4-8bit model card". Hugging Face. https://huggingface.co/netprojects/Inkling-2-Mini-MLX-4-8bit
[12] VisualInference (2026). "Inkling-2-Mini-MLX-4bit model card". Hugging Face. https://huggingface.co/VisualInference/Inkling-2-Mini-MLX-4bit
[13] Quorafind (2026). "inkling2-mlx: NVFP4/MXFP8 experts, DSpark, Rust launcher". GitHub. https://github.com/Quorafind/inkling2-mlx
[14] Thinking Machines Lab (2026). "Inkling-2-Mini model card". Hugging Face. https://huggingface.co/thinkingmachines/Inkling-2-Mini
[15] Hugging Face (2026). "Welcome Inkling 2 Mini, Cutting-edge Performance for your Local Setup". Hugging Face Blog. https://huggingface.co/blog/inkling2mini
[16] ggml-org (2026). "llama.cpp v1.1.0 release notes". GitHub. https://github.com/ggml-org/llama.cpp/releases/tag/v1.1.0
[17] ggml-org (2026). "llama.cpp server README". GitHub. https://github.com/ggml-org/llama.cpp/blob/master/tools/server/README.md
[18] am17an (2026). "llama + spec: MTP Support (#22673)". llama.cpp pull request. https://github.com/ggml-org/llama.cpp/pull/22673
[19] LightSeek Foundation (2026). "TokenSpeed repository". GitHub. https://github.com/lightseekorg/tokenspeed
[20] LightSeek Foundation (2026). "TML Inkling at Day 0: FP4 Inference on NVIDIA and AMD with TokenSpeed". https://lightseek.org/blog/tokenspeed-inkling.html
[21] LightSeek Foundation (2026). "TokenSpeed: A Speed-of-Light LLM Inference Engine for Agentic Workloads". https://lightseek.org/blog/lightseek-tokenspeed.html
[22] exo-explore (2026). "exo README and releases". GitHub. https://github.com/exo-explore/exo
[23] EXO Labs (2026). Posts on Inkling 2 Mini speeds. X. https://x.com/exolabs/status/2123953913342935486 and https://x.com/exolabs/status/2123953917302354430
[24] waybarrios (2026). "vllm-mlx README and releases (v0.6.0)". GitHub. https://github.com/waybarrios/vllm-mlx
[25] Barrios (2026). "vllm-mlx: Efficient LLM/MLLM Inference on Apple Silicon". arXiv 2601.19139. https://www.arxiv.org/pdf/2601.19139
[26] LM Studio (2026). "Improving LM Studio's MLX Engine for Agentic Workflows". https://lmstudio.ai/blog/mlx-engine-agentic-workloads
[27] jundot (2026). "oMLX README and releases". GitHub. https://github.com/jundot/omlx
[28] youssofal (2026). "MTPLX README". GitHub. https://github.com/youssofal/mtplx
[29] tomascupr (2026). "inkling-mini-mac-longctx". GitHub. https://github.com/tomascupr/inkling-mini-mac-longctx
[30] EricLBuehler (2026). "mistral.rs README and releases (v0.9.5)". GitHub. https://github.com/EricLBuehler/mistral.rs
[31] oxiglade (2026). "mlx-rs README". GitHub. https://github.com/oxiglade/mlx-rs
[32] ml-explore (2026). "mlx-swift-lm README". GitHub. https://github.com/ml-explore/mlx-swift-lm
[33] ml-explore (2026). "Releases, mlx-swift" (0.33.0, 2026-10-27). GitHub. https://github.com/ml-explore/mlx-swift/releases
[34] Apple Machine Learning Research (2026). "Exploring LLMs with MLX and the Neural Accelerators in the M5 GPU". https://machinelearning.apple.com/research/exploring-llms-mlx-m5
[35] Magda, I. (2026). "Foundation Models, Year Two: From On-Device API to General LLM Runtime". https://ivanmagda.dev/posts/wwdc26-foundation-models-year-two/
[36] Apple (2025). "Apple Intelligence Foundation Language Models Tech Report 2025". arXiv 2507.13575. https://arxiv.org/pdf/2507.13575
[37] Cheng, X. et al. (2026). "DSpark: Confidence-Scheduled Speculative Decoding with Semi-Autoregressive Generation". arXiv 2607.05147. https://arxiv.org/abs/2607.05147
[38] Accelerated Thought GmbH (2026). "Cotypist press kit". https://cotypist.app/press
[39] ollama/ollama (2026). "MLX runner: prefix-cache restore truncated to a multiple of 8192 (#18267)". GitHub issue, closed 2026-09-05. https://github.com/ollama/ollama/issues/18267
[40] Google DeepMind (2026). "gemma-4-E2B (pre-trained) model card". Hugging Face. https://huggingface.co/google/gemma-4-E2B
[41] Hugging Face (2026). "Model search API: inkling-2-mini" and "author=thinkingmachines". https://huggingface.co/api/models?search=inkling-2-mini
[42] MLX (2026). "mlx.core.quantize, MLX 0.32.4 documentation". https://ml-explore.github.io/mlx/build/html/python/_autosummary/mlx.core.quantize.html
[43] Hugging Face (2026). "candle repository" and metal-candle benchmark notes. https://github.com/huggingface/candle
[44] Production-grade local LLM inference on Apple Silicon (2025). "A Comparative Study of MLX, MLC-LLM, Ollama, llama.cpp, and PyTorch MPS". arXiv 2511.05502. https://arxiv.org/pdf/2511.05502
[45] yage.ai (2026). "MLX vs llama.cpp on Apple Silicon: Benchmarks, M5 Neural Accelerators, and Why Ollama Switched". https://yage.ai/share/mlx-apple-silicon-en-20260331.html
[46] Blaizzy (2026). "mlx-vlm repository (models inkling, inkling2; apc.py)". GitHub. https://github.com/Blaizzy/mlx-vlm
[47] mlx-community (2026). "Inkling-2-Mini-oQ4e-mtp". Hugging Face. https://huggingface.co/mlx-community/Inkling-2-Mini-oQ4e-mtp
[48] Thinking Machines (2026). Post: Inkling 2 Mini runs on Macs with 32GB through Ollama. X. https://x.com/thinkymachines/status/2123871647371501591
[49] Trans-N-ai (2026). "Swama releases (v2.5.1, 2026-10-07)". GitHub. https://github.com/Trans-N-ai/swama
[50] ddalcu (2026). "Inkling-2-Mini-MLX-8bit model card". Hugging Face. https://huggingface.co/ddalcu/Inkling-2-Mini-MLX-8bit
[51] ollama (2026). "Releases, ollama/ollama" (0.40.18, 2026-11-24). GitHub. https://github.com/ollama/ollama/releases
[52] Incept5 (2026). "gemma4-benchmark: MLX benchmark of Gemma 4 on Apple Silicon". GitHub. https://github.com/Incept5/gemma4-benchmark
[53] max-krasnyansky (2026). "gemma4: graph optimizations (#31356)". llama.cpp pull request. https://github.com/ggml-org/llama.cpp/pull/31356
[56] Apple (2026). "What's new in the Foundation Models framework, WWDC26 session 241". https://developer.apple.com/videos/play/wwdc2026/241/

## Methodology Appendix

**Mode and phases.** Deep mode. Scope, plan, parallel retrieval (about 30 web searches and 40 file or API fetches), triangulation, outline refinement, synthesis, a critique pass, and refinement. The critique (advisor review) moved the report toward ranking by loading, raw continuation, cache rewind and first-word latency, and it added checks of mlx-lm Inkling status, Ollama issue #18267, the Gemma 4 pre-trained card and Cotypist's runtime.

**Source quality.** Primary: GitHub release feeds and source files, Hugging Face model cards, the arXiv DSpark paper, vendor docs. Secondary: community model cards and blogs. Weakest: search summaries, flagged in text. Vendor benchmarks are labelled as such.

**Triangulation.** Three or more sources back: MLX Mac backend adoption [1][22][26]; the reasoning-effort caveat has two [10][12]; DSpark behaviour has four conflicting [10][11][12][29]. Single-source claims are hedged in the text: [50], the Ollama fix, mlx-vlm server features.

**Deferrals.** No models were run. Missing dates: mlx-rs, candle, mlx-swift-lm, mlx-engine, oMLX. Numbering skips [54] and [55] on purpose, since they were dropped during editing.
