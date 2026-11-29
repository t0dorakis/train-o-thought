---
title: Fast decision models next to Gemma 4 E2B
created: 2026-11-27
updated: 2026-11-27
status: draft
mode: standard
source-count: 36
---

# Fast decision models next to Gemma 4 E2B

> Status 2026-11-29: of the build order, `events.jsonl` now records display, feedback with outcome and visible time, and log-probability confidence fields. The richer context features of step 1 and steps 3 to 5 are open. The page describes the Python-era engine: `engine/serve.py`, `engine/bench.py`, the Inkling slow tier and the two local pages cited as [34] are gone; `engine-rs/` and `tot-engine bench` replaced them.
>
> Status 2026-11-29: PRODUCT.md no longer has the five-month rule. The places below that apply it record the reasoning of 2026-11-27 only.

## Executive Summary

The owner asked whether Gemma 4 E2B can be paired with a "really, really super fast local decision model". The evidence says yes, but the first build should be a gate, not a second model. Copilot, Cursor, JetBrains and a VS Code study all decide whether to show a suggestion with a small model: logistic regression, gradient-boosted trees, or a policy trained into the main model [7][8][10][11]. These gates cost under 1 ms on a CPU [9] and raised acceptance by 28% to 48% while hiding 13% to 35% of suggestions [7][10][11]. Gemma's own token log-probabilities, which the installed mlx_lm.server can return in the same request, are the cheapest input [6].

mlx-vlm's "decision model" feature is real but different. It runs zero-token classifiers (Decider-2B, Laya, LiquidAI d1) that answer typed questions about a text [5][1][4]. None is trained on writing acceptance, and latencies exist only for d1-3B (30 ms, M5 Pro) and Laya (13 ms, M3 Max) [1][26]. Gemma 4 MTP drafters exist too, but no source measures E2B at batch size 1 on Apple silicon, they target the instruction-tuned model, and Apple-silicon studies show small or negative gains [19][22][23].

Recommendation: add measurement first (displayed event, request id, resolve reason, shadow mode). Then gate on Gemma's log-probabilities, hiding about 20%. Later, train a tiny tree model on cheap context features.

## Introduction

**Question.** Can a very fast local model decide whether and when Train of Thought should show a ghost-text suggestion, and which fast components (decision models, drafters, tiny classifiers) are worth adding next to Gemma 4 E2B base (4-bit, mlx_lm.server, about 113 ms p50 with a warm prefix cache [34])?

**Scope.** Four angles: (1) gating and accept-prediction in existing products and papers; (2) the "decision model" feature inside the installed mlx-vlm 0.8.1; (3) Gemma 4 speculative decoding drafters on Apple silicon; (4) sub-1B models and runtimes (MLX, Core ML, Neural Engine) for classification. The page ends with a build order and a measurement plan based on the engine's events.jsonl.

**Method.** Standard mode, 36 sources. I read the repo docs and code, the installed mlx-vlm and mlx-lm source (read only), and the live events log. I ran 40 web searches and fetches on 2026-11-27. I loaded no models, called no engine endpoint, and downloaded no weights. Several vendor numbers came from page summaries, so I mark single-source claims in the text.

**Assumptions.** The owner is the only user. The app is a prose writer, not a code editor, so every code-completion result is evidence about method, not a promise about prose. PRODUCT.md applies the "five-month rule" to models and frameworks [33]. Gemma 4 itself (released 2026-03-31 [24]) is already about eight months old, so I treat the rule as soft for models and as a hard filter only for clearly old candidates such as Gemma 3 270M (2025) [29].

## Finding 1: Products gate with small, cheap models, and the gains are large

The oldest documented gate is GitHub Copilot's contextual filter. A reverse-engineering write-up of the extension shows a logistic regression over 11 features (language, whether the last suggestion was accepted or rejected, time since then, length of the last prompt line, the last character before the cursor). Below a default score of 15% the client does not even call the model [8]. Cursor confirms the same description of Copilot, and says it chose a different route for Tab: it trains the Tab model itself with online reinforcement learning, with a reward of +0.75 for an accepted suggestion, -0.25 for a rejected one and 0 for silence. The break-even acceptance chance is therefore 25%. The result: 21% fewer suggestions and a 28% higher accept rate [7]. Copilot's 2026 unified inline model also learned to abstain, and GitHub's team found offline scores did not predict online behaviour, so they added a "pseudo-online" evaluation of reject rate and accept-to-reject ratio [14].

Academic and industrial studies show the same shape with separate classifiers:

- Microsoft-style "conditional suggestion display" (CDHF): a cascade of XGBoost and small neural models predicts acceptance. On held-out data from 535 programmers, 25.3% of suggestions could be hidden while 94.7% of the hidden ones would have been rejected. Features include the previous five actions, document length, suggestion length, Copilot's own confidence score and code embeddings. Feature plus inference time is about 10 ms on a GPU and under 1 ms on a CPU when embeddings are left out [9]. The paper also warns that using acceptance as a reward reduced suggestion quality [9]. The abstract and the body disagree on the acceptance gain (7.2% versus a counterfactual 23 points), so treat the gain as uncertain [9].
- JetBrains control models: a "trigger" model decides whether to call the LLM at all (about 120 telemetry features such as typing speed) and a "filter" model judges the generated completion (the trigger features plus a few hundred more about context, model execution and the completion). Both are CatBoost. In production A/B tests the filter raised the acceptance ratio by 33% to 48% in Java, Python and Kotlin. The trigger model blocked about 20% of completions, but generations fell only 13.8% because users changed their behaviour [10]. The paper reports no latency figure and says boosting was chosen because transformers have latency that is hard to guarantee on consumer hardware [10].
- A VS Code plugin study used only editor telemetry (typing speed, pauses, undo frequency, recent accept ratio) with a CatBoost pre-filter. Over four months acceptance rose from 18.4% to 34.2% and 35% of LLM calls were avoided [11].
- Earlier work on "smart invocation" used a small transformer on code context plus telemetry, deployed with 34 developers over 74k invocations [12], and an acceptance model combined with fusion ranking cut false positive completions from 55.1% to 17.4% [13].

Cotypist, the closest product to this app, runs Gemma 4 by default through llama.cpp, accepts one word per Tab press, and adapts its suggestion if the writer types one or two letters of a different word [15]. Its press page says nothing about how it decides when to suggest, so I found no public gating design for it. Supermaven's Babble claims range from sub-10 ms to sub-250 ms p99 in third-party pages with no method, so I cannot use them [16].

**Reading.** Two designs work: a small separate gate (Copilot, JetBrains, VS Code study) or gating baked into the main model (Cursor). A separate gate needs features and labelled outcomes. The cheapest, most informative features come free from the main model's own output (Finding 2) and from typing behaviour, not from a second language model.

## Finding 2: The main model's own log-probabilities are the cheapest gate input

CDHF used Copilot's own confidence score as one feature [9], a confidence-gated code decoder gates on the token distribution [35], and the JetBrains filter uses "model execution" features of the generated completion [10]. For this app, the installed mlx_lm 0.32.2 server returns log-probabilities in the same `/v1/completions` call that the engine already makes. In the installed server.py the request fields are `logprobs` (a boolean) and `top_logprobs` (an integer from 0 to 11), and the response builder attaches, for each generated token, the chosen token, its log-probability and the top alternatives [6]. The documentation on the main branch describes `logprobs` as an integer from 1 to 10 instead [31]. The two disagree, so the installed code is the reference for this machine. I did not call the live server to confirm the exact JSON shape, because that would touch the shared prompt cache.

Useful scalar signals from one call, all computed from the 12 generated tokens (max_tokens is 12 for the fast tier, see serve.py [33]):

1. Log-probability of the first token. A low value means the model has no strong idea how to continue.
2. Mean log-probability of the first 3 to 5 tokens.
3. Entropy or top-1 minus top-2 margin at the first token (needs `top_logprobs` of 2 to 5).
4. Whether the first token is a newline, a closing punctuation mark, or the stop token. The engine already returns an empty string in those cases.
5. The position where confidence first collapses. This enables truncating the suggestion at the last confident token instead of hiding it, which is a labelled inference from the signals above, not a result from a paper.

The engine decodes with temperature 0 [33], so the log-probabilities describe the same greedy path that the writer sees. A gate built on them adds no forward pass. Its cost is the top-k extraction per token, which I have not measured. I expect low single-digit milliseconds against a 113 ms request, and I label that an estimate.

One limit matters: a post-generation gate does not save time. The model already ran. It improves precision and calm (fewer wrong suggestions), not latency. A pre-generation gate (Finding 1, JetBrains trigger model) saves compute and avoids flicker but cannot use the model's confidence. The app already has a crude pre-gate: it requests only when the caret is at the end of the text or before a newline and no IME composition is active, after a 200 ms debounce [33].

## Finding 3: mlx-vlm's "decision model" feature is a typed-question classifier family, not a gate

**What the files do.** `mlx_vlm/decide.py` is a command line: `python -m mlx_vlm decide --model <id> --state <text> --questions <json>`. It loads a model with `utils.load`. If the model has a `system_one` method (the LiquidAI d1 family) it calls that, with optional `--set-size` and `--score-readout` (mean, median, argmax). Otherwise it calls `decision.predict`, which requires the model class to declare `decision_types`, validates each question (types choice, score, bool, multi_label; some models add noul, a yes/no probability), requires at least two criteria for choice and score questions, and then calls `model.predict` [5]. `mlx_vlm/server/decisions.py` exposes the same call as `POST /v1/decisions` with a body of `{model?, state, questions, images?, audio?}`. It runs the work in a thread, is non-streaming, records zero completion tokens, and answers HTTP 400 if no model is named or preloaded. `--decision-model` on the server only preloads one by setting `MLX_VLM_PRELOAD_DECISION_MODEL` [5].

**Which models it expects.** In the installed mlx-vlm 0.8.1 I found these classes that declare `decision_types` [5]:

| Class | What it is | Source |
|---|---|---|
| `decider2` | Mapika's Decider-2B, fine-tuned from Qwen3.5-2B-Base, Apache 2.0, 3.76 GB in the MLX build | [4][30] |
| `laya` | ModernBERT encoder plus a decision head, 421M (English) or 322M (multilingual) parameters, FP16 | [26] |
| `d1`, `d1_lfm3_vl` | LiquidAI d1-3B (LFM2.5-VL-3B base) and the shared implementation of the "System One" API, text and images | [1][5] |
| `d1_omni`, `d1_lfm3_omni` | LiquidAI d1-omni-600M (LFM2.5-Encoder-350M base, 587M parameters, 16K context), adds audio | [2][3][5] |
| `clef` | image and video decisions | [5] |

The d1 files carry LiquidAI's LFM Open License notice [5][3]. d1-omni is described by Liquid as an early experimental checkpoint [1].

**Latency.** Liquid reports d1-3B at 30 ms for one question, 41 ms for three questions over one state, and 640 ms for a 3.4K-token state on an Apple M5 Pro (8 ms on an RTX 4090) [1]. It publishes no number for d1-omni-600M [1][3]. For Laya, a third-party article quotes committed benchmark files: 13.4 ms (English, MLX FP16, M3 Max, single question), 5.0 ms for a short window on the Neural Engine through Core ML, but 91.7 ms against 52.0 ms on MLX for a 1,024-token request [26]. I found no latency figure for Decider-2B. All figures are vendor or author numbers on machines other than the M4 Max, and nobody has independently reproduced them [1][26].

**Fit for this use.** Four reasons it is not the first build:

1. Zero-shot questions are not trained on writing acceptance. The models are scored on the Decision Index and on routing and moderation style tasks [1][3]. DecisionPivot shows that item accuracy hides weak contrast behaviour: two models 2.6 points apart on a reference track differed 70.1% versus 44.2% on controlled contrast groups, and a model that ranked the right option higher in 92.3% of pairs answered both items correctly in only 74.1% [27]. A question like "Would this writer accept this continuation?" is far outside that distribution.
2. The outputs are probabilities for questions, not features you can train on. mlx-vlm does not expose the hidden state, so you cannot fit your own head on top without leaving the feature.
3. Process shape. The engine loads mlx-vlm in process for Inkling and runs every call on one MLX executor [33]. A decision model on that executor would queue behind a 2 to 6 second slow-tier call. The engine already has a second dedicated thread for a words model (`mlx-words` in serve.py [33]), so the pattern exists. The alternative, `mlx_vlm.server --decision-model`, is a third server process with its own memory.
4. Memory is shared with a live engine (Gemma E2B 2.5 GB, Inkling, a words model). Decider-2B adds 3.8 GB [4]. Laya adds about 0.8 to 0.9 GB peak [26].

**Where it could help later.** As a zero-shot judge of a different question: "is this a sentence boundary or a list item?", "is the writer in dialogue?", "which language is this?" (the engine already has a language detector for the thesaurus). Laya is the most plausible candidate for that role because it is the smallest of the installed decision models and has a published millisecond figure [26]. I would test it only after the logprob gate exists and the log shows what it misses.

## Finding 4: Speculative decoding for Gemma 4 is real, but it does not fit a 5 to 15 token completion yet

**What exists.** Google ships "assistant" drafters for Gemma 4 (E2B, E4B, 26B A4B, 31B). The drafter is a lightweight 4-layer head that reuses the target's embeddings and last-layer activations and cross-attends to the target's KV cache. E2B and E4B drafters use a clustered LM head to avoid a full-vocabulary projection [17][18]. Google claims "up to 3x" and gives no E2B figure; for the 26B mixture-of-experts model on Apple silicon it quotes about 2.2x at batch sizes of 4 to 8 [17]. The drafters are released alongside the instruction-tuned checkpoints, with names like `google/gemma-4-E2B-it-assistant` [18].

**The ggml-org files.** The owner's hint was right. The repository `ggml-org/gemma-4-E2B-it-GGUF` contains `mtp-gemma-4-E2B-it-Q4_0.gguf` (59 MB), `-Q8_0` (98 MB) and `-BF16` (170 MB) next to the main weights [21]. The base repository `ggml-org/gemma-4-E2B-GGUF` has no MTP file [21]. A third-party article dates llama.cpp's mainline MTP support to 2026-06-07 [32]. Unsloth's guide says GGUF speedups are about 1.4x to 2.2x, gains are smaller on lower-bandwidth devices, and the drafter needs about 2 GB of extra memory [20]. It gives no E2B-specific number [20]. The HF cache on this machine already holds `ggml-org/gemma-4-E2B-it-GGUF`.

**Apple silicon evidence.**

- mlx-vlm ships a Gemma 4 MTP drafter path (`--draft-model`, `--draft-kind mtp`) for bf16 instruction-tuned pairings. Its README measures E4B at 1.56x for batch size 4, 1.07x at batch size 8 and no gain at batch size 16, all on an M3 Max with a 17-token prompt. It states the drafter helps most on large targets and has no E2B figure and no batch-size-1 figure [19].
- "Lossless but Not Free" ran five draft and target pairs on an Apple-silicon laptop: three were slower than no drafting, the best reached 1.61x, and the cause was a quantized Metal path that verifies "parallel" tokens serially [22].
- An mlx-lm analysis found 1.05x on a 4-bit 8B model, because each extra verified token cost about 1 ms against a baseline of about 8.8 ms per token [23].
- The mlx-dspark project reports 2.6x to 4.2x on Gemma 4 12B 8-bit on an M4 Pro, but its page does not mention E2B and all figures are for 200 token outputs [36].

**Why it does not fit here.**

1. The fast request is about 113 ms for at most 12 tokens [33][34]. Drafting only shortens the decode part. It cannot shorten the HTTP hop, the prompt prefill of new keystrokes, or time to first token. For 5 to 15 tokens there are one or two verification rounds, so the fixed overhead of drafting is a large share. No source measures this regime.
2. The drafter was trained for the instruction-tuned model. The engine runs the base model on purpose [33]. Whether the `-it` drafter accepts tokens from the base model is untested; it is a reasonable guess that acceptance is lower, and I label that an inference.
3. The installed stack does not line up. The installed mlx_lm 0.32.2 supports a classic small draft model through `draft_model` and `num_draft_tokens`, and that setting turns off batching (`is_batchable = draft_model is None`) [6]. The Gemma 4 MTP path lives in mlx-vlm 0.8.1 (`speculative/drafters/gemma4_assistant`) [5][19]. Using it would mean replacing `mlx_lm.server` and its prefix cache for the fast tier. The llama.cpp route would mean a second runtime.
4. Speculative decoding is lossless, so it does not change what the writer sees. It buys latency only. The fast tier already meets the 300 ms goal stated in the runtime page [34].

**Verdict.** Skip for now. The only scenario worth testing is the slow tier: Inkling 2 Mini already has a DSpark path listed in mlx-dspark [36], and the slow tier is where seconds, not tens of milliseconds, are spent.

## Finding 5: Tiny models are fast, but a tree model on cheap features is faster and enough

Tiny language models are not the right tool here. They give a feel for the cost of a model-based gate:

- Laya-class encoders: 7 to 13 ms in MLX on an M3 Max for short inputs, 5 ms on the Neural Engine through Core ML at a fixed window of 96 tokens, and a Core ML graph that is 1.39x faster than MLX and uses 2.8x less energy for short requests [26]. These are author numbers on a different chip.
- LFM2.5-Encoder-350M (354.5M parameters, LFM Open License, 8K context) is designed to be fine-tuned for classification and can run on device [28]. I found no latency number for it, and its release date is unverified.
- Gemma 3 270M (0.3B, text only, 32K context) is the obvious tiny decoder, but it is from 2025, fails the five-month rule and has no published latency in the source I read [29].
- Apple's Foundation Models framework: I found no classification latency number in any source, so I cannot assess it.

Runtime facts for the three paths:

- **MLX** is what the engine already uses. Anything under 1B runs in tens of milliseconds at most, but it shares the GPU with Gemma. A gate that runs in parallel with Gemma will contend for the same GPU.
- **Core ML and the Neural Engine** avoid the GPU but have a fixed dispatch cost. One M4 Mac mini measurement found about 0.095 ms of XPC and IOKit overhead per dispatch, Core ML adding 2x to 4x on small operations, and advice to avoid operations under 1 ms [25]. Core ML needs fixed shapes, a conversion step and a 500 to 850 MB bundle for Laya-sized models [26]. The ANE is a good fit only for a model you want to run all the time without touching the GPU.
- **CPU** is the right home for a gradient-boosted tree. CDHF measured under 1 ms on a CPU without embeddings [9]. A CatBoost or logistic model needs no runtime beyond a small Python or Rust library.

**Reading.** For "should we show this?", the winning input is behaviour and model confidence, not text understanding. A 300M encoder reads the text but does not know typing speed, recent accept history or the model's uncertainty, which JetBrains and the VS Code study found to be the useful features [10][11].

## Finding 6: What the events log can and cannot tell you today

I read the log at `~/Documents/Train of Thought/.train-o-thought/events.jsonl` read-only. It has 371 lines: 148 fast "shown", 9 slow "shown", 80 feedback, plus alternatives, metaphors and error events. The code explains the fields.

- **"shown" is logged when the engine answers** a request, not when the app displays it [33]. The app drops a reply if the caret moved, so many "shown" events were never visible. In 147 consecutive fast gaps, 53 are under 0.5 s apart, which fits fast typing with superseded requests.
- **Feedback is sent only for a suggestion that was on screen** [33]. So the 79 fast feedback events are the real denominator, not the 148 "shown" events. 32 were accepted, 47 not: 40.5% accepted, with a Wilson 95% interval of about 30% to 51%.
- **accepted=true is logged on two paths:** Tab (`clear(true)` in the Tab handler) and typing the whole ghost text through [33]. The log does not tell them apart. Escape, a typed deviation, a caret move and a superseding edit are all `accepted=false` [33]. A partial typed-through suggestion that then deviates counts as a dismissal.
- **Short suggestions fared worse.** Suggestions of one or two words were accepted 3 times in 27 (about 11%), three words or more 29 times in 52 (about 56%). With these counts this is a hint, not a result.
- **The log looks like dev traffic.** It opens with the same suggestions (for example " waiting for her.") repeated about 44 s apart, and a German test sentence appears. With n=79 the uncertainty is wide. Use it to check the pipeline, not as a baseline or as training data.

Missing fields that block measurement: a request id that links request, display and resolution; a `displayed` timestamp; the resolve reason (Tab, typed through, Escape, deviation, superseded); dwell time; keystrokes typed since; the text context (length, last character, sentence position); and any model confidence.

## Synthesis and Insights

1. **Gate on behaviour plus the model's own confidence, not on a second language model.** Four independent studies and two products converge on small tree or linear models and policy gating, using typing speed, recent accept history and generation features [7][8][9][10][11]. Evidence from code editors, applied here by inference to prose.
2. **Gating trades volume for rate, so the rate alone can mislead.** Cursor hid 21% of suggestions for a 28% higher rate; JetBrains saw a trigger model block 20% of calls but only 13.8% fewer generations because users changed behaviour [7][10]. The right objective is accepted suggestions per minute of writing with a guardrail on dismissals, plus a small holdout to measure the cost of hiding.
3. **Acceptance as a pure reward is risky.** CDHF found it lowered suggestion quality [9]. A prose tool should also watch suggestion length and dismissals, and consider a word-by-word accept (Cotypist's design [15]) so partial value counts.
4. **Speed is not the current bottleneck.** 113 ms p50 on the fast tier is below the owner's stated target [34], while 40% acceptance on suggestions the writer actually sees is a precision problem. Both MTP and a fast decision model are latency tools. The gate is the only item aimed at precision.
5. **The five-month rule supports the plan.** Everything proposed first (logprobs, a small tree model) uses libraries already installed or older and stable, and avoids adding a new model dependency.

## Limitations & Caveats

- I could not run any model, so every latency for this machine is an estimate. Published latencies are from an M5 Pro (d1-3B, vendor), an M3 Max (Laya, MLX-vs-ANE, third-party article, not independently reproduced) and an M4 Mac mini (ANE dispatch, one blog) [1][25][26]. None is an M4 Max measurement.
- Triangulation. The three-source rule holds for claim 1 of Finding 1 (gate sizes and gains: [7][9][10][11]). It does not hold for: Cotypist's trigger design (one press page, silent on gating [15]); Supermaven (conflicting third-party pages [16]); the llama.cpp MTP merge date (a third-party article [32]); E2B MTP speedup (no source); Decider-2B latency (no source); and the claim that the `-it` drafter will not suit the base model (my inference).
- Several fetched pages came through a page-summary tool, so figures like the JetBrains table and the CDHF operating points should be re-read in the papers before they go into a decision [9][10].
- The papers are about code. Prose has no compiler, no static analysis, and a different acceptance pattern (longer, more tolerant of rewording).
- The mlx-lm docs and installed code disagree on the logprobs parameters [6][31]. I read the installed code but did not call the server.
- The source counts as "36" include local repo files and installed package source; those are primary evidence, not independent corroboration.

## Recommendations

**Build order.**

1. **Measurement first (about a day).** In the app and engine: add a `request_id` to `/suggest` and `/feedback`; log a `displayed` event when a reply is actually shown; log a resolve reason (`tab`, `typed_through`, `escape`, `deviated`, `superseded`) and dwell time; log context features (characters since the last pause, time since the last accept or reject, last character, whether the caret is at a sentence start, suggestion length in words and tokens). This changes the seam in AGENTS.md, which must be updated on both sides in the same commit [33].
2. **Logprob gate in shadow mode.** Add `logprobs: true, top_logprobs: 2` to the fast-tier request, compute the Finding 2 scalars, log them with every suggestion, and hide nothing. Calibrate offline too: `engine/bench.py` already produces cuts with a first-word match label [33][34], so you can plot match rate against first-token log-probability before any live data exists. Match is only a proxy for acceptance.
3. **Switch the gate on** with a hand-set threshold that hides about 20% of suggestions (Cursor 21%, JetBrains 20%, CDHF 25% [7][9][10]), and randomize 10% to 20% of requests per request id into a holdout that shows everything. Also try truncating at the first low-confidence token instead of hiding.
4. **Train a tiny gate** (logistic regression or CatBoost, under 1 ms on CPU [9]) once there are a few thousand resolved events. At a personal volume that may take weeks, so keep the hand-set rule until then.
5. **Later and only on evidence:** Laya or Decider as a zero-shot judge for context questions [26][4]; MTP on the slow tier [36]; Core ML only if a gate must run off the GPU.

**Expected latency.** Logprob gate: no extra forward pass; extra cost is top-k extraction, estimated at a few milliseconds (unmeasured). Tree gate: under 1 ms on CPU [9]. An encoder gate such as Laya: about 7 to 13 ms in MLX on an M3 Max [26], so budget 10 to 20 ms on the M4 Max after you measure it, and note it competes with Gemma for the GPU. None of these should move p50 above 130 ms.

**How to measure benefit from events.jsonl.**

- Denominator: displayed suggestions that reached a resolve event (the feedback count), not "shown".
- Primary metric: accepted suggestions per 1,000 characters typed, or per writing minute. A gate that raises the rate by hiding is a loss if the count of accepted suggestions falls.
- Secondary: acceptance rate on displayed suggestions, dismiss rate, share of requests shown, time to accept.
- Shadow analysis: for each hidden-in-shadow suggestion, record whether it would have been accepted. The cost of a threshold is the accepted share among the hidden ones; the benefit is the rejected share. Plot both against the threshold.
- Sample size: to see a 5 point change in acceptance near 40% you need about 370 resolved events per arm. At the current rate that is the whole log, so collect before deciding.
- Keep Tab acceptances and typed-through acceptances separate, as they mean different things.
- Treat the present log as a pipeline check, not as a baseline (Finding 6).

## Bibliography

[1] Liquid AI (2026). "Open d1: Edge decision models for text, vision, and audio". Liquid AI blog. https://www.liquid.ai/blog/d1-open (retrieved 2026-11-27)
[2] Liquid AI (2026). "d1-omni-600M". Liquid Docs. https://docs.liquid.ai/lfm/models/d1-omni-600m (2026-11-27)
[3] LiquidAI (2026). "LiquidAI/d1-omni-600M". Hugging Face model card. https://huggingface.co/LiquidAI/d1-omni-600M (2026-11-27)
[4] nativ-community (2026). "decider-2b". Hugging Face model card (MLX build of Mapika's model). https://huggingface.co/nativ-community/decider-2b (2026-11-27)
[5] Blaizzy/mlx-vlm (2026). Installed package mlx-vlm 0.8.1: `decide.py`, `decision.py`, `server/decisions.py`, `server/cli.py`, `models/*/`, package METADATA. Local file, ~/dev/train-o-thought/engine/.venv/lib/python3.12/site-packages/mlx_vlm (read 2026-11-27)
[6] ml-explore/mlx-lm (2026). Installed package mlx-lm 0.32.2: `server.py`. Local file, same venv (read 2026-11-27)
[7] Cursor (2025). "Improving Cursor Tab with online RL". Cursor blog. https://cursor.com/blog/tab-rl (2026-11-27)
[8] thakkarparth007 (2022). "Copilot internals". copilot-explorer. https://thakkarparth007.github.io/copilot-explorer/posts/copilot-internals.html (2026-11-27)
[9] Authors of arXiv:2306.04930 (2023). "When to Show a Suggestion? Integrating Human Feedback in AI-Assisted Programming" (AAAI). https://arxiv.org/html/2306.04930 (2026-11-27)
[10] Authors of arXiv:2601.20223 (2026). "Control Models for In-IDE Code Completion" (JetBrains IDEs). https://arxiv.org/html/2601.20223 (2026-11-27)
[11] Authors of arXiv:2511.18849 (2025). "Pre-Filtering Code Suggestions using Developer Behavioral Telemetry". https://arxiv.org/html/2511.18849 (2026-11-27)
[12] Authors of arXiv:2405.14753 (2024). "A Transformer-Based Approach for Smart Invocation of Automatic Code Completion". https://arxiv.org/abs/2405.14753 (2026-11-27)
[13] Authors of arXiv:2106.13928 (2021). "Toward Less Hidden Cost of Code Completion with Acceptance and Ranking Models". https://arxiv.org/abs/2106.13928 (2026-11-27)
[14] VS Code team (2026). "Building the new GitHub Copilot Inline Suggestions Model: Part One". VS Code blog, 2026-09-16. https://code.visualstudio.com/blogs/2026/09/16/building-the-github-copilot-inline-suggestions-model-part-one (2026-11-27)
[15] Cotypist (2026). "Press Kit". https://cotypist.app/press (2026-11-27)
[16] DevToolLab, aicoolies and others (2026). Supermaven review pages with conflicting latency claims. Web search results, e.g. https://devtoollab.com/ai-tools/supermaven (2026-11-27)
[17] Google (2026). "Accelerating Gemma 4: faster inference with multi-token prediction drafters". Google blog. https://blog.google/innovation-and-ai/technology/developers-tools/multi-token-prediction-gemma-4/ (2026-11-27)
[18] Google (2026). "Speed-up Gemma 4 with Multi-Token Prediction". Gemma docs. https://gemma.ai/get-started/capabilities/mtp/ (2026-11-27)
[19] Blaizzy (2026). "gemma4_assistant drafter README". mlx-vlm on GitHub. https://github.com/Blaizzy/mlx-vlm/blob/main/mlx_vlm/speculative/drafters/gemma4_assistant/README.md (2026-11-27)
[20] Unsloth (2026). "How to Run MTP Models: Multi-Token Prediction Guide". https://unsloth.ai/docs/models/mtp (2026-11-27)
[21] ggml-org (2026). File listing of `ggml-org/gemma-4-E2B-it-GGUF` and `ggml-org/gemma-4-E2B-GGUF`. Hugging Face API, https://huggingface.co/api/models/ggml-org/gemma-4-E2B-it-GGUF/tree/main (2026-11-27)
[22] Authors of arXiv:2607.17283 (2026). "Lossless but Not Free: An Empirical Anatomy of Speculative Decoding on Consumer Hardware". https://arxiv.org/abs/2607.17283 (2026-11-27)
[23] ml-explore/mlx-lm contributors (2026). "EAGLE-3 speculative decoding prototype: implementation + Apple Silicon analysis", Discussion 890. https://github.com/ml-explore/mlx-lm/discussions/890 (2026-11-27)
[24] Google (2026). "Gemma releases". https://ai.google.dev/gemma/docs/releases (via search result, 2026-11-27)
[25] maderix (2026). "Inside the M4 Apple Neural Engine, Part 2: ANE Benchmarks". Substack. https://maderix.substack.com/p/inside-the-m4-apple-neural-engine-615 (2026-11-27)
[26] Satyajit (2026). "Laya on Apple silicon: 1.39x, not 50x". https://ai.satyajit.si/articles/laya-mlx (2026-11-27)
[27] Authors of arXiv:2610.28522 (2026). "DecisionPivot: A Diagnostic Benchmark for Decision Models in LLM Systems". https://arxiv.org/abs/2610.28522 (2026-11-27)
[28] LiquidAI (2026). "LFM2.5-Encoder-350M". Hugging Face model card. https://huggingface.co/LiquidAI/LFM2.5-Encoder-350M (2026-11-27)
[29] Google (2025). "gemma-3-270m". Hugging Face model card. https://huggingface.co/google/gemma-3-270m (2026-11-27)
[30] Mapika (2026). "decider: System One style models fine-tuned from Qwen3.5". GitHub, via search result. https://github.com/Mapika/decider (2026-11-27)
[31] ml-explore (2026). "mlx_lm SERVER.md". https://github.com/ml-explore/mlx-lm/blob/main/mlx_lm/SERVER.md (2026-11-27)
[32] DEV Community (2026). "How to Get 2x Speed on Gemma 4 with Multi-Token Prediction in llama.cpp". Search result, https://dev.to/everylocalai/how-to-get-2x-speed-on-gemma-4-with-multi-token-prediction-in-llamacpp-1b8e (2026-11-27)
[33] Train of Thought repo (2026). ARCHITECTURE.md, PRODUCT.md, AGENTS.md, `engine/serve.py`, `engine/run.sh`, `app/src/main.rs`, `app/src/engine.rs`, and the events log. Local files, ~/dev/train-o-thought (read 2026-11-27)
[34] Train of Thought repo (2026). `docs/benchmarks/2026-11-27-models.md` and `docs/research/2026-11-27-local-inference-runtimes-apple-silicon.md`. Local files (read 2026-11-27)
[35] Authors of arXiv:2607.28529 (2026). "CoGate: Confidence-Gated Co-Decoding for Secure Code Generation". Search result, https://arxiv.org/html/2607.28529 (2026-11-27).
[36] ARahim3 (2026). "mlx-dspark". GitHub. https://github.com/ARahim3/mlx-dspark (2026-11-27)

## Methodology Appendix

**Mode and phases.** Standard. Scope, plan, one parallel round of 20 searches, one parallel round of 20 page fetches, one round of local reads (repo, installed packages, events log), one round of follow-up fetches for numbers the advisor flagged (CDHF, JetBrains, VS Code study full text; ggml-org file tree through the Hugging Face API). No subagents.

**Source quality.** Primary: installed source code, repo files, arXiv papers, vendor model cards and docs, Cursor and Google blogs. Secondary: the Copilot reverse-engineering write-up [8], a third-party Laya article [26], one ANE benchmark blog [25], mlx-dspark [36], Unsloth docs [20]. Weak: Supermaven review pages [16] and the llama.cpp merge article [32].

**Triangulation.** Gate gains and sizes: four independent sources [7][9][10][11]. Speculative decoding being weak on Apple silicon: three [19][22][23]. Everything else is single-source or inference and is labelled in the text and in Limitations.

**Deferrals.** Not done: running any model or the live engine, downloading weights, benchmarking latency on this M4 Max, reading the full text of the DFIP and "System 1 models" papers, checking d1 and LFM2.5-Encoder release dates against the five-month rule, testing whether the `-it` MTP drafter works with the base model. Search-result-only sources: [16][24][30][32][35].
