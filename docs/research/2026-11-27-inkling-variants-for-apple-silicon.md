---
title: "Inkling variants and builds for Handschrift on a 36 GB M4 Max"
created: 2026-11-27
updated: 2026-11-27
status: complete
mode: deep
source-count: 53
---

# Inkling variants and builds for Handschrift on a 36 GB M4 Max

## Executive Summary

Only one Inkling model fits a 36 GB Mac: Inkling 2 Mini (26.4B parameters, 3.4B active, 5.4B counting the three loop passes). Every other Inkling is a data-center model, and Thinking Machines has published no base checkpoint, no Nano and no distilled small variant [1][2][4][6][7]. Every Mini build on Hugging Face is a re-pack of the same chat-tuned weights, so the choice is a choice of runtime and precision, not of model.

The release is already 4-bit in most expert layers, so the 19.5 GB "lossless" MLX builds lose nothing, and smaller builds only trade quality for speed that Handschrift does not need [9][11][23]. Decode on an M4 Max is about 80 to 84 tokens per second, and prompt reading is about 1,000 tokens per second [23][30]. A 6-word ghost suggestion therefore costs about 100 ms of decoding. The first word depends on the prefix cache, not on the build.

Ranking: (1) ddalcu/Inkling-2-Mini-MLX-8bit on mlx-serve, (2) netprojects/Inkling-2-Mini-MLX-4-8bit on mlx-vlm, (3) ggml-org Inkling-2-Mini-NVFP4.gguf on llama.cpp, which beats the IQ4_NL file on quality at the same size [15]. Skip DSpark: it does not help on free prose [29][42]. Raw continuation without the chat template is untested by anyone. Test an open assistant turn first.

## Introduction

The question is which Inkling model and build gives Handschrift the best low-latency prose continuation on an Apple M4 Max with 36 GB of unified memory. Handschrift shows 3 to 15 words of grey ghost text in the writer's own voice, fully local, with the style taken from text in the prompt. The target is a first word in under 300 ms [52].

Scope. I covered the whole Inkling family on Hugging Face, every notable Apple-silicon build of Inkling 2 Mini, the speculative draft (DSpark and its rivals), and the question of a base checkpoint. I searched the Hugging Face API for "Inkling" sorted by downloads and by trending, listed the thinkingmachines organization, and read the model cards and file trees of the builds I rank or exclude [7][8]. I did not download weights and did not run anything.

Method and assumptions. Numbers come from model cards and GitHub pages written by the build authors, so they are vendor claims. Almost none were measured on an M4 Max, and none on a 36 GB M4 Max. I label inference as inference. I use GB for 10^9 bytes and GiB for 2^30 bytes, as each source does, and I convert when I compare. KL numbers from different sources use different test text and different references, so I compare them only inside one source.

## Finding 1: The family has one Mac-sized member, and no base model exists

Thinking Machines has published these Inkling checkpoints on Hugging Face [7]:

| Model | Size | Date | Fits 36 GB? | Notes |
|---|---|---|---|---|
| thinkingmachines/Inkling | 975B total, 41B active, 66 layers | 2026-07-14 | No | BF16 and NVFP4 repos [6] |
| thinkingmachines/Inkling-Small | 276B total, 12B active, 42 layers | 2026-07-27 | No | BF16 and NVFP4 repos, shards of 13 to 18 GB each [6] |
| thinkingmachines/Inkling-2-Small | 594B total, 17B active, 48 layers, 8 of 384 experts | 2026-11-04 | No | Needs 500 GB or more of GPU memory in NVFP4 [4] |
| thinkingmachines/Inkling-2-Mini | 26.4B total, 3.4B active (5.4B with loops), 24 layers | 2026-11-17 repo, released 11-20 | Yes | Single 19.5 GB checkpoint plus a 0.64 GB draft [1] |
| thinkingmachines/TML-d24-varloop-research | Same size as Mini, loop count chosen at inference | 2026-11-18 | Yes, but research only | Not for production, behaves unpredictably away from 3 passes [5] |

Inkling 2 Mini has 24 stored layers. The middle 12 run three times, giving 48 layer applications per token. Each token routes to 8 of 128 experts. The card says each extra pass adds about 1.0B effective active parameters, so the real per-token compute is 5.4B, not 3.4B [1]. Ollama labels the model "26b-a5b" for the same reason [35].

There is no Nano, no edge size, no distilled small release and no base checkpoint. I checked four places. The thinkingmachines organization lists exactly the models in the table above and two tokenizer repos [7]. The launch post describes pretraining, a mid-training prune from 384 to 128 experts, a 1T-token "healing" phase distilled from a larger internal Inkling, supervised fine-tuning, 2.2T tokens of reinforcement learning and on-policy distillation. It never offers the intermediate checkpoints [2]. The Hugging Face launch blog does not mention a base model or raw completion [3]. A web search for a pretrained or non-instruct checkpoint found none [53]. The nearest thing is the varloop research model, and it is also post-trained: it shares pretraining and early mid-training with Mini, then trains with 1 to 5 loop passes and is post-trained at 3 [5].

Searches on Hugging Face for "nano", "tiny", "base", "distill", "edge" and "lite" turned up three kinds of repo, none of them useful here [8]. The first kind is test fixtures such as tiny-random/inkling and trl-internal-testing/tiny-Inkling2ForConditionalGeneration. The second is hobby models such as AnshVivek/tiny-inkling-pretrain, whose card does not exist. The third is quantization tiers named "Nano", for example IsValorum APEX-I-NanoPlus and mudler APEX-I-Nano (11.3 GB), which are heavier compressions of Mini, not smaller models [50]. catplusplus/Inkling-2-Nano-160K-v2 is a 4:8 sparse NVFP4 re-quantization of Mini aimed at NVIDIA Blackwell hardware [51].

Implication. For completion, a base model would be ideal, because base models continue text by design. Mini is a chat model trained with reinforcement learning, so every build below inherits that. This is the largest single risk to the Voice goal in Handschrift, and no build choice can fix it (inference).

## Finding 2: Every build is the same model, and the release is already 4-bit

Thinking Machines trained Mini with 4-bit NVFP4 experts from pretraining through reinforcement learning, so the release is not a compressed copy of a bigger model. Layers 0 to 19 hold NVFP4 experts and layers 20 to 23 hold MXFP8 experts [1][2]. The netprojects card puts it plainly: Thinking Machines released no higher-precision weights, so a build that keeps the experts as released already carries the full precision [9].

This explains the quality numbers in Finding 3. Builds that keep the experts untouched (netprojects 4-8bit, ddalcu 8-bit, nativ nvfp4, Basalt, MTPLX Optimized Quality, the ggml-org NVFP4 file) all measure at the noise floor against the release. ddalcu measures a mean KL of 0.0040 and says that figure is the noise floor of the method, because two exact computations of one pack differ by 0.0037 to 0.0042 [23]. Basalt reports 0.00297 and 97.83% top-1 for the same bits [49]. netprojects reports 0.0018 and 98.4% [9]. These are the same weights read slightly differently.

What the "variants" change is the part outside the experts, plus the runtime. The official file keeps attention, embeddings and the output head in bf16. Several packs round them to 8-bit, which halves the bytes read per token. ddalcu says this makes decoding about 15% faster at the same quality, because the bf16 attention and head are read in full for every token [23]. VisualInference goes further: it requantizes the four MXFP8 expert layers to 4-bit and rounds everything else to 8-bit, which it measures at +0.2% perplexity and about 20% faster decoding on an M4 Pro [11].

## Finding 3: Per-build facts

Quality figures use each author's own test, as noted. Speed is decode in tokens per second unless stated. "Peak" is peak memory.

### MLX builds (Apple silicon native)

| Build | Size | Quality vs release | Speed | Peak memory | Runtime |
|---|---|---|---|---|---|
| netprojects/Inkling-2-Mini-MLX-4-8bit | 19.5 GB + 0.64 GB draft | Tensors bit-identical to the release; KL 0.0018, 98.4% same top token, GSM8K 47/50 [9] | M5 Max: 36.6 on stock mlx-vlm, about 84 with inkling2-mlx 0.2.6 and 4-bit; prefill 1,752 / 1,658 / 1,208 tok/s at 1K / 8K / 32K [9] | 27.8 GB at 8K prompt, 21.4 GB with prefill step 256 [9] | mlx-vlm main (Neywa-Labs fork) or inkling2-mlx [9][38] |
| netprojects LayerFit 4bit | 16.5 GB + 0.64 GB | KL 0.0101, 97.7%, GSM8K 46/50 [9] | M5 Max: 43.6 stock [9] | 23.6 GB at 8K, default step [9] | same |
| netprojects LayerFit 3bit | 14.1 GB + 0.64 GB | KL 0.0225, 95.5%, GSM8K 45/50 [9] | M5 Max: 44.4 stock [9] | 21.4 GB at 8K [9] | same |
| netprojects LayerFit 2.5bit / 2bit | 10.8 / 9.5 GB | KL 0.0656 / 0.1066, 91.0% / 90.2% [9][10] | not measured [9] | 18.25 / 17.05 GB [9] | same, aimed at 24 and 16 GB Macs |
| VisualInference/Inkling-2-Mini-MLX-4bit | 14.8 GiB | +0.002 nats loss (+0.2% perplexity), HumanEval 36/40 [11] | M4 Pro 48 GB: 31.1 vs 25.9 for the release [11] | 15.5 / 16.2 / 16.9 GiB at short / 4K / 16K prompts [11] | mlx-vlm main |
| VisualInference 3bit / 2bit | 11.9 / 9.1 GiB | +1.4% / +10.0% perplexity [11] | 33.8 / 33.4 on M4 Pro [11] | 14.1 / 11.2 GiB at 16K [11] | same |
| ddalcu/Inkling-2-Mini-MLX-8bit | 18.1 GB weights, 0.64 GB draft, 0.99 GB second draft folder (card says 19.7 GB total) [23] | Experts untouched, attention and head 8-bit; KL 0.0040, 97.2% top-1, perplexity 6.149 vs 6.147 [23] | M4 Max: decode 84, up to 96 with draft, prefill 1,010 tok/s; M5 Ultra 118; M1 Pro 32 GB 28 [23] | Not published | mlx-serve (MIT) [23][39] |
| mlx-community/Inkling-2-Mini-4bit | 17.3 GB (four shards) | Experts as released, attention and head 4-bit affine; no numbers published [21] | M4 Pro 24 GB with a speed patch: 46.5; unpatched PR build 31.1 [31] | Needs a GPU limit raise on 24 GB Macs [31] | mlx-lm PR 2086, still open [47] |
| mlx-community oQ4e-mtp / oQ3e-mtp / oQ2.5e-mtp | 15.1 GiB at 4.915 bits per weight / about 3.95 / 3.3 bits [22] | No quality numbers on the card [22] | oMLX on M4 Pro: 34.6 to 34.9; on M5 Max oMLX averages 57.6 vs 73.8 for mlx-serve [31][26] | Not published | oMLX 0.8.1 or later [22] |
| pipenetwork 8bit / bf16, ddalcu, nativ-community/Inkling-2-Mini-nvfp4 | 8-bit about 18 GB; nativ 19.5 GB plus 0.64 GB draft | Experts untouched [48] | Not measured | Not published | mlx-lm PR or a patched mlx-vlm wheel shipped inside the repo [48] |
| Youssofal MTPLX Optimized Quality / Speed / Bare Speed | 20.2 / 17.2 / 16.0 GB [26][28] | Quality pack is the release unchanged; the others are trimmed [26] | M5 Max: 103.8 / 123.8 / 128.8 peak with MTP; M3/M4 code path forced on an M5 Max: 106.1 [27][28] | 22.4 / 19.9 / 18.2 GiB at 4,142 tokens [26][27] | MTPLX app and CLI [27] |
| balllvin/Inkling-2-Mini-MLX | Code only, no weights; pulls the official 20.2 GB checkpoint [12] | Exact weights; KL 2.48e-10 vs PyTorch [12] | M5 Pro 64 GB: 48.97 plain, 120.19 with MTP on tool tasks [12] | 29.6 GiB active at 256K context with MTP on 64 GB [12] | inkling-mlx; Metal 4 kernels need an M5, M1 to M4 fall back and are untested [12] |

Notes on the table.

netprojects. This is the most carefully checked MLX release. The experts are repacked into MLX's native nvfp4 and mxfp8 formats with every value unchanged. Attention, embeddings and head stay in bf16. The card says 32 GB Macs should use the 3-bit or 4-bit LayerFit build and 48 GB and up should use 4-8bit [9]. The same card also shows that the 4-8bit build fits a 36 GB Mac if the prefill step is lowered: peak memory falls from 27.8 GB to 21.4 GB at prefill step 256 for an 8K prompt [9]. The first Handschrift architecture note says 4-8bit is meant for 48 GB and more, which is the card's table, not its limit; the card's own memory notes show it fits at 36 GB [52][9].

VisualInference. Its 4-bit and 3-bit builds are not the released weights. It uses error-compensated requantization ("gptq" in its tags) and also rounds attention to 8-bit. Its comparison on an M4 Pro is the only independent-looking set of memory and speed figures for 4-bit-class builds on an M4-generation chip, but the author's own tests are small (GSM8K 50 questions, HumanEval 40) and the card says differences of a few problems are noise [11].

balllvin. This repository holds a runtime, not weights, and its fast path targets the M5 (Metal 4 tensor units) [12]. M1 to M4 fall back to a path the author calls untested. It is not a fit for an M4 Max. Its memory table says 32 GB is the minimum, with no draft and a 2 GB cache cap [12].

mlx-community. The 4-bit build needs the unmerged mlx-lm pull request 2086 [21][47]. The Hugging Face blog says MLX support was "added to the mlx-lm project", which conflicts with the pull request still being open on 2026-11-23 [3][47]. I could not resolve the conflict, so treat stock mlx-lm as unconfirmed. The oQ builds need oMLX, and the MTPLX comparison on an M5 Max found oMLX the slowest of three engines [22][26].

### GGUF builds (llama.cpp family)

| Build | Size | Quality vs reference | Speed on Apple silicon | Runtime |
|---|---|---|---|---|
| ggml-org Inkling-2-Mini-NVFP4.gguf | 17.63 GB | KL 0.0029, 97.6% same top token vs BF16, wikitext-2 [15] | None published for Mac | llama.cpp, mainline since b12611 [15][17] |
| ggml-org Inkling-2-Mini-IQ4_NL.gguf | 17.63 GB | KL 0.0095, 95.5% [15] | None published for Mac | same |
| ggml-org Q8_0 / BF16 | 27.82 / 52.23 GB | KL 0.0030, 97.6% for Q8_0 [15] | None | same, too large for comfort at 36 GB |
| unsloth UD-Q4_K_XL / Q4_K_M / IQ4_XS | 17.63 / 16.61 / 15.73 GB | KL 0.0107 / 0.0108 / 0.0109; 98.0 / 97.9 / 97.7% vs UD-Q8_K_XL [16] | Fork on M1 Max 64 GB: 36.9 vs 24.8 stock (tg64, UD-Q4_K_XL) [29] | Unsloth builds, or the Mainline_Support copies on mainline [17] |
| unsloth UD-Q3_K_XL / IQ3_XXS / Q2_K_XL | 13.63 / 11.66 / 9.14 GB | KL 0.0174 / 0.0269 / 0.0595 [16] | None | same |
| bartowski IQ4_NL / Q4_K_M / Q6_K_L | 16.11 / 18.66 / 25.36 GB | None on the card [20] | None | llama.cpp |
| ISTA-DASLab GSQ-RCO IQ3_S / IQ2_S | 11.43 / 8.98 GB (2.75 to 3.5 bits per weight) | IQ3_S reaches 99.2% of the base task average on AIME25, GPQA and LiveCodeBench, within 1.0 point; no KL [14] | None | llama.cpp |
| Lucebox Fast IQ4_NL | 17.63 GB (16-GB variant 15.03 GB) | Prose KL 0.023 nats, 93.4% top-1 (author's own test) [25] | AMD R9700 only [25] | luce_server and llama.cpp; the "Fast" build changes reasoning length, not weights [25] |
| mudler APEX-I-Compact / Mini / Nano | 14.10 / 12.36 / 11.34 GB | Evaluated for three tiers only [50] | None | llama.cpp |
| Ollama inkling-2-mini | latest 18 to 20 GB; 26b-a5b-nvfp4 20 GB (MLX runner); 26b-a5b-iq4_NL 18 GB [35] | "No quantization loss" claim for the NVFP4 tag [35] | M4 Pro 36 GB, mlx runner: 21 GB resident, thinking off 296 tokens in 10.8 s (about 27 tok/s including load effects) [41] | Ollama 0.40.17 or later |

Notes on the table.

ggml-org's two 17.63 GB files are the same size, and the NVFP4 file keeps the released NVFP4 experts with everything else at Q8_0. It has a third of the KL of the IQ4_NL file (0.0029 vs 0.0095) and a higher same-token rate (97.6% vs 95.5%) [15]. A separate agent is already fetching the IQ4_NL file. On this evidence the NVFP4 file is the better choice at no cost in size, provided mainline Metal runs it at full speed. I could not confirm that. One indirect signal: the Unsloth-based Metal fork's page says upstream's NVFP4 kernel reached 35.0 tok/s against the fork's 36.5 on an M1 Max [29]. That test used a UD quant, not the ggml-org file, so treat it as a hint only.

unsloth. The main folder holds Unsloth's own "looped layout" and needs Unsloth Studio or Unsloth's prebuilt llama.cpp. The Mainline_Support folder holds the same tensors with mainline names and a .gguf_file extension that you rename to .gguf. Those need mainline llama.cpp build b12611 or newer, because older builds lose the per-expert NVFP4 scales on the second and third loop passes and produce nonsense (perplexity about 130 instead of 7.65) [17]. An independent write-up reproduced the word-salad failure on build 12608 and the fix in pull request 32704 [40]. Unsloth's DSpark page still says mainline has no DSpark support, but the pull request it names (32218) is now merged, as of 2026-11-25 [18][34].

Ollama. The library page lists three tags. The NVFP4 tag is labeled MLX, so on a Mac Ollama can run an MLX-based runner [35][41]. One independent run on an M4 Pro with 36 GB saw about 21 GB resident, 100% GPU and the mlx runner [41]. Its speed number is a rough figure from total tokens and wall time, not a clean decode rate.

Strata. strata-engine/Inkling-2-Mini-Strata ships .strata packs for a separate app: SQ-10 (10.47 GB, 92.35% same word), SQ-15 (14.35 GB, 96.68%) and SQ-20 (19.35 GB, 100% on its tests, WikiText-2 perplexity 6.141) [13]. On an Apple M5 Max 128 GB it reports 108.9, 100.0 and 114.5 tokens per second and prompt speeds near 3,000 tokens per second. On an M4 Mac mini 32 GB, SQ-10 reached 27.6 [13]. The card still contains unfilled placeholders and "VERIFY before publishing" comments in its source, which lowers my trust in it. It needs the Strata app, which adds a second runtime to a Rust app, with no M4 Max figure.

Others. About 100 other Mini repos exist [8]. The most downloaded after unsloth (2.45M) and ggml-org (763K) are uncensored or "abliterated" finetunes, such as AtomicChat Uncensored (762K) and OpenUncensored. They change refusal behavior, not completion behavior, so they add nothing for Handschrift (inference). The "Basalt" file (jesdga) is a format for a Blackwell GPU engine and does not run on a Mac [49]. The ian139 writer LoRA is a 67 MB adapter for grounded long-form answers in chat form, with a base-model writing score near 6 out of 10 on its own judged suite. It is not a style tool [44].

## Finding 4: Measured speed on an M4 Max, and what it implies for latency

I found exactly two published M4 Max decode measurements.

- ddalcu, mlx-serve, 8-bit attention pack: decode 84 tok/s, up to 96 with its draft, prompt processing 1,010 tok/s. The card does not give the memory size or GPU core count [23].
- tomascupr, official weights, M4 Max Mac Studio 64 GB, draft head on: prefill 1,040 tok/s and decode 80.4 at a 4K prompt, 927.8 and 75.7 at 32K, 706 and 56.6 at 131K [30].

Neighboring chips. An M4 Pro 24 GB reaches 46.5 with a patched mlx-lm (400 to 410 tok/s prompt reading at 4K) [31]. An M5 Max reaches 80 to 130 depending on engine, with prefill around 1,600 to 2,500 [9][26][27]. One M5 Max Mac Studio test without a draft reported only 29.1 tok/s of decode at a 16K context, far below the other M5 Max figures. I treat it as an outlier, possibly from its reasoning and temperature settings [43].

The M4 Max is sold with two memory-bandwidth tiers. As far as I remember, the 36 GB model is the lower-bandwidth one. I did not verify this in a source today. If true, both M4 Max figures above may come from a faster configuration than yours, and the 36 GB Mac could land lower (inference, unverified). Measure on your own machine.

What this means for Handschrift. Decoding at 80 to 84 tokens per second is about 12 ms per token (inference from [23][30]). A suggestion of 3 to 15 words is about 5 to 22 tokens, so 60 to 260 ms of decoding. Prompt reading at about 1,000 tokens per second means a few new tokens cost a few tens of milliseconds. The first word therefore costs roughly one prefill of the typed delta plus one decode step, if the prefix cache holds (inference).

The cache is the real risk. A prompt of 4,142 tokens with no cache takes 1.5 to 2.8 seconds to first token on an M5 Max, depending on engine, and a long uncached prompt on a 128 GB M5 Max took 11 seconds at 16K tokens [26][27][43]. The same comparison measured a repeat of the identical 4,142-token prompt at 0.19 s for mlx-serve, 0.21 s for oMLX and 0.81 s for MTPLX [26]. Another source quotes 0.06 to 0.07 s for a cached follow-up on MTPLX, measured on a different code path on an M5 Max [26][28]. These figures conflict, none is from an M4 Max, and all of them include chat-style overhead. They show that "cached" does not mean "free", and that 300 ms is not guaranteed even with a hit. Keep the style block and recent text short (about 1,500 to 3,000 tokens) and measure TTFT with a warm cache on your Mac before building anything else (inference).

One more cost is built into the model. Each loop pass keeps its own KV cache. Per the balllvin memory notes, the model has 40 sliding-window layer visits (window 1,024, about 160 MiB per stream) and 8 global visits at 32 KiB per token, about 1 GiB per 32K tokens [12][15]. At 3K tokens this is small, so memory peaks come from prefill activations, not cache size. That is why netprojects sees 27.8 GB at an 8K prompt with the default prefill step and 21.4 GB with step 256 [9].

## Finding 5: DSpark and other drafts do not help short prose suggestions

Mini ships a 3-layer block drafter (mtp.safetensors, 0.64 GB, block size 8) that reads three loop-layer taps and the final state [3][18]. It is named DSpark, not a standard MTP head. llama.cpp has the flag --spec-type draft-dspark, and the Unsloth page says --mtp does not apply [18]. Mainline support landed in pull request 32218, merged 2026-11-25 [34]. The GGUF drafters exist in several places: unsloth (0.40 to 0.75 GB), ISTA-DASLab (0.40 and 0.75 GB), mudler (0.50 GB) [14][17][18][50]. On Apple silicon the netprojects, VisualInference, nativ, mlx-community and ddalcu packs bundle the same draft file, and ddalcu adds the incoai DFlash2 draft as a second one (0.99 GB) [9][11][22][23][48].

The evidence is consistently poor for prose:

- The Metal fork page measures DSpark as a net loss on an M1 Max (23 to 29 vs 31 to 34 tok/s). A 2-token verify costs 43.5 ms against 28.1 ms for one token, because a mixture-of-experts model reads experts per token, and prose drafts are often rejected [29].
- The maya-inkling-mini page says the drafter helps on code, edits and structured text, and "on free prose it accepts about 2 tokens per window"; its prose speed rose from 126 to 131 tok/s against 124 to 212 for document edits [42].
- The netprojects card says that on ordinary chat DSpark is slower than plain generation after its fast-decode update, and that DSpark suits rewrites [9]. The VisualInference card says it is "not a dependable gain on an M4 Pro" [11].
- The mlx-vlm README says DSpark decoding "currently requires greedy sampling", though netprojects says its v0.2.7 handles sampled drafts by speculative sampling [37][9].
- Unsloth measured a gain of 1.11x to 1.17x on a B200, which is a data-center GPU [19]. Lucebox measured HumanEval speed rising from 126 to 141.9 tok/s on an AMD card, again on code [25].

For suggestions of 5 to 22 tokens at about 80 tok/s, a draft saves at best a few tens of milliseconds and adds a failure mode. I recommend not loading it. That also saves 0.64 GB and removes a variable from the latency test. The incoai DFlash2 draft has higher acceptance on code and math benchmarks (3.9 to 5.0 tokens per step against 2.95 to 3.66 for DSpark) but was only measured on an NVIDIA H200 with SGLang, and its MT-Bench figure (3.90 vs 2.95) is the closest to prose [24]. It is not packaged for any Mac runtime I could verify, except inside ddalcu's pack for mlx-serve [23].

## Finding 6: Raw continuation without the chat template is untested, and the template gives two options

Nobody I found has published prose-continuation quality for Mini. Searches for raw completion turned up only secondary hints. A llama.cpp issue shows that the raw /completion endpoint with a hand-rendered prompt produces a valid answer when the chat parser drops it, so the model does respond to raw token input [32]. A model card warns against "raw non-chat completion at temperature 0.0" because it can loop endlessly after answering [45]. The ian139 card does not say whether it tried raw continuation [44]. Treat everything below as inference, to be tested.

The chat template defines the wire format [46][20]. A system message carries the effort level: <|message_system|><|content_text|>Thinking effort level: 0<|end_message|>, where "none" maps to 0 and the default is 0.9 [46]. User text goes in <|message_user|><|content_text|>...<|end_message|>. The assistant answers in <|message_model|><|content_text|>...<|end_message|>, and a thinking block would use <|content_thinking|> [46]. The template adds no generation prompt, so the model writes its own header, including a possible thinking block [32][46]. Even at effort "none" the model can still reason a little, and the Strata and netprojects cards both say reasoning cannot be fully turned off [9][13].

Two prompt shapes follow from this.

1. No template. Send the style samples and the document tail as plain text to a raw completion endpoint. This is closest to what a base model would want. The risk is that a chat-and-RL-tuned model drifts, emits control tokens, or answers as an assistant. Nothing in the sources says how it behaves.
2. Open assistant turn. Render effort 0 in the system message, put the instruction and the writer's style samples in a user message, then end the prompt with <|message_model|><|content_text|> followed by the document tail with no <|end_message|>. Stop on <|end_message|>. Starting inside the text block should skip the thinking step, and the document sits in the assistant turn, where the model is trained to produce prose. This follows how the llama.cpp maintainers describe the reply format [32]. It is the shape I would test first.

Caching works with either shape. The fixed prefix (system message plus style samples) never changes, and a document that grows at the end extends the cache. Edits in the middle invalidate everything after the edit.

Sampling. Thinking Machines recommends temperature 1.0 with top-p 1.0, top-k off and min-p 0 [17][18]. Common sense for ghost text suggests a lower temperature, but the temperature-0 warning applies to raw completion [45]. Test temperatures from 0.6 to 1.0 (inference).

Which runtimes accept raw prompts, and do they cache them?

- llama.cpp: /completion takes a rendered prompt [32]. I did not verify cache_prompt on Mini today, and issue 32778 is a serious open bug: prompts over about 96 tokens produced all-question-mark output on CUDA and CPU and corrupted the cached prefix, with a workaround of --no-op-offload or -ub 16. The issue was still open on 2026-11-22, and nobody reported it on Metal in what I read [33].
- mlx-vlm: the server lists chat and responses endpoints only, and its README does not say raw prompts are supported through the API. The Python generate() function accepts a plain string, and the README lists Automatic Prefix Caching behind APC_ENABLED=1 [37].
- mlx-serve: the README lists "OpenAI chat, completions and Responses, Anthropic Messages and Ollama" on one port. It does not give paths or cache behavior, but the MTPLX comparison shows a 0.19 s repeat for it, so it caches [39][26].
- Ollama: /api/generate has raw: true, which disables templating, and returns prompt_eval_cached_count, so caching is visible [36].
- MTPLX: an app and CLI that offers OpenAI- and Anthropic-compatible endpoints; raw support not documented [27].

## Finding 7: Memory on a 36 GB Mac

The default GPU-visible memory is lower than the total. The nedcut project reports that on a 24 GB Mac, macOS limits the GPU to about 17.8 GB, about 74%, and raises it with sudo sysctl iogpu.wired_limit_mb [31]. By the same ratio a 36 GB Mac gets about 26.6 GB (inference). netprojects says its 2-bit build can be stretched with the same sysctl [9].

Against that budget:

- A 19.5 GB build with a small prompt peaks around 21 to 22 GB. netprojects measured 22.3 and 22.6 GB at step 512 and 21.4 and 21.6 GB at step 256 for 4K and 8K prompts, and 27.8 GB at 8K with default settings [9]. MTPLX measures 22.4 GiB for Optimized Quality at 4,142 tokens [26].
- A 17.6 GB GGUF has a working set of about 19.7 GB at 8K context per one write-up (a file size plus measured overhead, not a Mac measurement) [40].
- A 14.8 GiB build (VisualInference 4-bit) peaks at 15.5 to 16.9 GiB [11].

Handschrift does not need an 8K prompt, so any of these fit. The real limit is the other agent: the IQ4_NL download (17.6 GB) and an MLX build (about 20 GB) cannot both be resident while the app, the editor and macOS also need memory. Load one model at a time and unload it after each benchmark.

## Synthesis & Insights

Three patterns come out of the evidence.

First, the build matters much less than the runtime. The same released weights decode at 18.6 to 36.9 tok/s on an M1 Max depending on whether you use MLX or a tuned llama.cpp [29], and at 26 to 86 on newer chips depending on the MLX engine [9][26]. The tuned runtimes (inkling2-mlx, MTPLX, mlx-serve) run close to the memory-bandwidth limit, and they differ from stock by up to 3x [9][27]. Choosing between two 4-bit-class weight files changes quality by amounts inside noise [9][23][49]. Choosing between runtimes changes speed by a factor of two or more (inference from the sources cited).

Second, for a 5-to-22-token completion, decode speed is already sufficient on an M4 Max, and first-token time is dominated by prefix-cache behavior. That is why I rank a runtime with a completion endpoint, a proven cache and an M4 Max measurement above a build that is a little smaller or a little faster in a chat benchmark. A 3-bit or 4-bit build gives 20 to 30% faster decoding in the sources, which saves 15 to 30 ms on a 10-token suggestion, and costs 1.4% perplexity (VisualInference 3-bit) or KL 0.0225 (netprojects 3-bit) [9][11]. Since Handschrift's first law is "my voice wins", a small loss in fidelity should count more than a few milliseconds (inference).

Third, the biggest risk is neither speed nor quantization. It is that Mini is a chat-and-RL-tuned model with no base counterpart. Every build inherits that, and none of the sources tests prose continuation. The variants that look attractive ("Uncensored", "Heretic", "Basalt", "Fast") do not change this. The Lucebox "Fast" build shortens reasoning to speed up answers, which is irrelevant when thinking is skipped [25].

A smaller point about the loop count. The varloop research model lets you run 1 or 2 passes instead of 3, and the Hugging Face blog says this "will make inference run a lot faster" with lower quality [3]. The model's own table shows 1 pass collapses on agentic coding (SWE-bench Pro 39.7% against 78.9% at 3 passes) and 2 passes sits well below 3 on most rows [5]. Two passes would save about a quarter of layer compute (36 of 48 layer applications). That is a modest gain for a clear quality drop, on a model its authors call not fit for production, and I found no verified Mac runtime that exposes the loop count [5]. I do not recommend it, but a 2-pass test is a cheap curiosity if a loop-count switch exists in the runtime (inference).

## Limitations & Caveats

- No source measures an M4 Max with 36 GB. The two M4 Max figures come from builds with unknown memory and GPU configuration. If the 36 GB machine has the lower-bandwidth chip, expect lower speeds (unverified recollection).
- Almost all numbers are vendor or hobbyist claims from model cards and GitHub pages. Several are one run on one Mac. The comparative MTPLX numbers come from the vendor of MTPLX.
- Quality numbers use different references, text and tests. The netprojects, ggml-org, Unsloth, VisualInference, ddalcu and Strata KL or perplexity values cannot be put on one scale. Within each source the ordering is consistent with bit width, which is the only comparison I rely on [9][13][15][16][23].
- Cached first-token figures conflict (0.06 to 0.81 s) and none is from an M4 Max.
- Whether mlx-lm's Inkling support is merged is unresolved: the Hugging Face blog says it was added, the pull request was open on 2026-11-23 [3][47].
- I did not read every card. The empty raw responses for the LayerFit 3bit, 4bit and 2.5bit READMEs forced me to use the table in the 4-8bit card for those builds, and the Mini card's evaluation section is HTML that I summarized from tables only [9].
- Several MLX options require installing code from unpinned forks (Neywa-Labs/mlx-vlm, internet-projects/inkling2-mlx, a wheel inside nativ-community's repo) [9][48]. Pin a commit and read the diff before running them on a machine with private writing on it.
- The varloop table covers agentic and vision tasks, not prose [5]. The prose behavior of any build is unknown.
- All of this is under one week old and moves daily. Pull requests mentioned here (mlx-lm 2086, llama.cpp 32778) may change by the time you read this.

## Recommendations

Ranking for this Mac, for low-latency prose continuation.

1. ddalcu/Inkling-2-Mini-MLX-8bit, served by mlx-serve (MIT). This is the only build with a published M4 Max result (decode 84 tok/s, prefill 1,010 tok/s), the experts are the release's own bytes, and the card reports perplexity 6.149 against 6.147 for the release (KL 0.0040, at the noise floor) [23]. The server advertises a completions endpoint, and it has the quickest repeat-prompt result in the one comparison that includes it (0.19 s at 4,142 tokens on an M5 Max) [26][39]. Download the four model-0000N-of-00004.safetensors shards, model.safetensors.index.json and the config and tokenizer files at the repo root. Skip the drafter/ folder (0.99 GB). Skip mtp.safetensors too, because you will not use a draft. Example: hf download ddalcu/Inkling-2-Mini-MLX-8bit --exclude "drafter/*" "mtp.safetensors" (check the root file list first). About 18.1 GB. Weak spots: single-author repo, prefix cache and raw endpoint behavior not documented on the page, no memory peak published.

2. netprojects/Inkling-2-Mini-MLX-4-8bit, served by mlx-vlm main or inkling2-mlx. This is the reference-quality build: every tensor is bit-identical to the release, KL 0.0018, 98.4% same top token, and the card documents memory at 36 GB scale (21.4 GB at prefill step 256) [9]. Use it if you prefer a Python process you control. Call generate() with a plain string, set prefill_step_size=256 and turn on APC_ENABLED=1 for the prefix cache [9][37]. Download the whole repo, about 20.1 GB, and skip mtp.safetensors. Weak spots: requires a git install of a fork, the server only exposes chat endpoints, and the M4 Max speed is not published (M5 Max: about 84 tok/s with inkling2-mlx 0.2.6) [9][38].

3. ggml-org/Inkling-2-Mini-GGUF, file Inkling-2-Mini-NVFP4.gguf (17.63 GB), served by mainline llama-server (b12611 or newer, which today also includes DSpark; do not enable it). It has the best published quality among GGUFs at this size (KL 0.0029, 97.6% top-1) and a mature raw /completion endpoint [15][32]. Prefer it over IQ4_NL (KL 0.0095, 95.5%) at the same 17.63 GB. Weak spots: no Apple speed is published for the file, M1 Max numbers for related files are about 25 to 37 tok/s, issue 32778 is open, and I could not confirm that mainline Metal runs the NVFP4 tensors at full speed [29][33].

Fallback if memory is tight or the first-word budget is missed: VisualInference/Inkling-2-Mini-MLX-4bit (14.8 GiB, +0.2% perplexity, about 20% faster than the release on an M4 Pro) or netprojects/Inkling-2-Mini-LayerFit-MLX-4bit (16.5 GB, KL 0.0101) [9][11]. Do not use anything below 4-bit for a voice product: the 3-bit builds cost 1.4% perplexity or KL 0.0225, and 2-bit builds cost 10% [9][11].

Do not use: DSpark or DFlash2 drafts, the uncensored and heretic finetunes, varloop at fewer passes, Strata (extra runtime, placeholders on its card, no M4 Max number), balllvin (M5-only fast path), Inkling 2 Small and larger (do not fit), Lucebox Fast, and the oQ builds (slowest engine in the one comparison) [12][13][22][26][29].

Next steps for the benchmarking agent, in order.

1. Pick one build at a time and run both prompt shapes from Finding 6 (no template, and open assistant turn at effort 0) on five of your own passages. Judge by eye whether it continues or answers.
2. Measure first-token time with a warm prefix cache at 1,500 and 3,000 tokens, and with a cache miss. Report the 50th and 95th percentile. The target is 300 ms.
3. Compare the open-assistant-turn shape at temperatures 0.6, 0.8 and 1.0.
4. Only if step 2 misses the budget, try the VisualInference 4-bit fallback.

## Bibliography

[1] Thinking Machines Lab (2026). "Inkling 2 Mini (model card)". Hugging Face. https://huggingface.co/thinkingmachines/Inkling-2-Mini (retrieved 2026-11-27)
[2] Thinking Machines Lab (2026). "Introducing Inkling 2 Mini". thinkingmachines.ai. https://thinkingmachines.ai/news/inkling-2-mini/ (retrieved 2026-11-27)
[3] Hugging Face (2026). "Welcome Inkling 2 Mini, Cutting-edge Performance for your Local Setup". Hugging Face blog. https://huggingface.co/blog/inkling2mini (retrieved 2026-11-27)
[4] Thinking Machines Lab (2026). "Inkling 2 Small (model card)". Hugging Face. https://huggingface.co/thinkingmachines/Inkling-2-Small (retrieved 2026-11-27)
[5] Thinking Machines Lab (2026). "TML-d24-varloop-research (model card)". Hugging Face. https://huggingface.co/thinkingmachines/TML-d24-varloop-research (retrieved 2026-11-27)
[6] Thinking Machines Lab (2026). "Inkling and Inkling-Small (model cards)". Hugging Face. https://huggingface.co/thinkingmachines/Inkling and https://huggingface.co/thinkingmachines/Inkling-Small (retrieved 2026-11-27)
[7] Hugging Face (2026). "Models by author thinkingmachines (API listing)". https://huggingface.co/api/models?author=thinkingmachines&limit=100 (retrieved 2026-11-27)
[8] Hugging Face (2026). "Model search for Inkling, sorted by downloads and by trending score (API), plus searches for nano, tiny, base, distill, edge, lite". https://huggingface.co/api/models?search=Inkling&sort=downloads&direction=-1&limit=100 (retrieved 2026-11-27)
[9] NetProjects (2026). "Inkling 2 Mini for Apple Silicon (MLX, 4/8-bit, lossless, + DSpark)". Hugging Face. https://huggingface.co/netprojects/Inkling-2-Mini-MLX-4-8bit (retrieved 2026-11-27)
[10] NetProjects (2026). "Inkling 2 Mini for Apple Silicon (MLX, 2-bit LayerFit, for 16 GB Macs)". Hugging Face. https://huggingface.co/netprojects/Inkling-2-Mini-LayerFit-MLX-2bit (retrieved 2026-11-27)
[11] VisualInference (2026). "Inkling 2 Mini for MLX, 4bit / 3bit / 2bit". Hugging Face. https://huggingface.co/VisualInference/Inkling-2-Mini-MLX-4bit (retrieved 2026-11-27)
[12] balllvin (2026). "Inkling-2-Mini-MLX (Apple Silicon Metal 4 Runtime)". Hugging Face. https://huggingface.co/balllvin/Inkling-2-Mini-MLX (retrieved 2026-11-27)
[13] strata-engine (2026). "Inkling 2 Mini for Strata". Hugging Face. https://huggingface.co/strata-engine/Inkling-2-Mini-Strata (retrieved 2026-11-27)
[14] ISTA-DASLab (2026). "Inkling-2-Mini GSQ-RCO GGUFs". Hugging Face. https://huggingface.co/ISTA-DASLab/Inkling-2-Mini-GSQ-RCO-GGUF (retrieved 2026-11-27)
[15] ggml-org (2026). "Inkling-2-Mini-GGUF". Hugging Face. https://huggingface.co/ggml-org/Inkling-2-Mini-GGUF (retrieved 2026-11-27)
[16] Unsloth (2026). "Inkling-2-Mini-GGUF (model card and KLD table)". Hugging Face. https://huggingface.co/unsloth/Inkling-2-Mini-GGUF (retrieved 2026-11-27)
[17] Unsloth (2026). "Mainline_Support README". Hugging Face. https://huggingface.co/unsloth/Inkling-2-Mini-GGUF/blob/main/Mainline_Support/README.md (retrieved 2026-11-27)
[18] Unsloth (2026). "DSpark speculative decoding drafters for Inkling-2-Mini". Hugging Face. https://huggingface.co/unsloth/Inkling-2-Mini-GGUF/blob/main/dspark/README.md (retrieved 2026-11-27)
[19] Unsloth (2026). "Inkling 2 Mini, Run Locally Guide". https://unsloth.ai/docs/models/inkling-2-mini (retrieved 2026-11-27)
[20] bartowski (2026). "Llamacpp imatrix Quantizations of Inkling-2-Mini". Hugging Face. https://huggingface.co/bartowski/Inkling-2-Mini-GGUF (retrieved 2026-11-27)
[21] mlx-community (2026). "Inkling-2-Mini-4bit". Hugging Face. https://huggingface.co/mlx-community/Inkling-2-Mini-4bit (retrieved 2026-11-27)
[22] mlx-community (2026). "Inkling-2-Mini-oQ4e-mtp, oQ3e-mtp, oQ2.5e-mtp". Hugging Face. https://huggingface.co/mlx-community/Inkling-2-Mini-oQ4e-mtp (retrieved 2026-11-27)
[23] ddalcu (2026). "Inkling 2 Mini, MLX 8-bit". Hugging Face. https://huggingface.co/ddalcu/Inkling-2-Mini-MLX-8bit (retrieved 2026-11-27)
[24] Inco AI (2026). "Inkling-2-Mini-DFlash2". Hugging Face. https://huggingface.co/incoai/Inkling-2-Mini-DFlash2 (retrieved 2026-11-27)
[25] Lucebox (2026). "Inkling 2 Mini Fast (GGUF)". Hugging Face. https://huggingface.co/Lucebox/Inkling-2-Mini-Fast-GGUF (retrieved 2026-11-27)
[26] Youssofal (2026). "Inkling 2 Mini Optimized Quality (MTPLX pack, with engine comparison)". Hugging Face. https://huggingface.co/Youssofal/Inkling-2-Mini-MTPLX-Optimized-Quality (retrieved 2026-11-27)
[27] youssofal (2026). "MTPLX". GitHub. https://github.com/youssofal/mtplx (retrieved 2026-11-27)
[28] MTPLX (2026). "Inkling 2 Mini on a Mac". https://mtplx.com/models/inkling-2-mini/ (retrieved 2026-11-27)
[29] GlebRadchenko (2026). "llama.cpp fork for Inkling-2-Mini on Apple Silicon (Metal)". GitHub. https://github.com/GlebRadchenko/llama.cpp (retrieved 2026-11-27)
[30] tomascupr (2026). "inkling-mini-mac-longctx: Inkling-2-Mini on one M4 Max 64 GB". GitHub. https://github.com/tomascupr/inkling-mini-mac-longctx (retrieved 2026-11-27)
[31] nedcut (2026). "inkling2-mini-mac: Inkling 2 Mini on Apple silicon". GitHub. https://github.com/nedcut/inkling2-mini-mac (retrieved 2026-11-27)
[32] ggml-org/llama.cpp (2026). "Issue 32745: Inkling 2 raw grammar requests return empty content". GitHub. https://github.com/ggml-org/llama.cpp/issues/32745 (retrieved 2026-11-27)
[33] ggml-org/llama.cpp (2026). "Issue 32778: prompts longer than about 96 tokens produce all-? output". GitHub. https://github.com/ggml-org/llama.cpp/issues/32778 (retrieved 2026-11-27, state via gh api: open, updated 2026-11-22)
[34] ggml-org/llama.cpp (2026). "Pull request 32218: feat: Inkling 2 DSpark support". GitHub. https://github.com/ggml-org/llama.cpp/pull/32218 (retrieved 2026-11-27, state via gh api: merged, updated 2026-11-25)
[35] Ollama (2026). "inkling-2-mini". https://ollama.com/library/inkling-2-mini (retrieved 2026-11-27)
[36] Ollama (2026). "API documentation (generate, raw, suffix, keep_alive)". GitHub. https://github.com/ollama/ollama/blob/main/docs/api.md (retrieved 2026-11-27)
[37] Blaizzy (2026). "mlx-vlm". GitHub. https://github.com/Blaizzy/mlx-vlm (retrieved 2026-11-27)
[38] internet-projects (2026). "inkling2-mlx". GitHub. https://github.com/internet-projects/inkling2-mlx (retrieved 2026-11-27)
[39] ddalcu (2026). "mlx-serve". GitHub. https://github.com/ddalcu/mlx-serve (retrieved 2026-11-27)
[40] ComputingForGeeks (2026). "Run Inkling 2 Mini Locally: llama.cpp CPU Benchmarks". https://computingforgeeks.com/run-inkling-2-mini-locally/ (retrieved 2026-11-27)
[41] Flavio Copes (2026). "A deep dive into Inkling 2 Mini". https://flaviocopes.com/inkling-2-mini/ (retrieved 2026-11-27)
[42] alesha-pro (2026). "maya-inkling-mini: Inkling 2 Mini on one RTX 3090". GitHub. https://github.com/alesha-pro/maya-inkling-mini (retrieved 2026-11-27)
[43] Mihai Leanzero (2026). "Inkling 2 Mini Mac Benchmarks: 290 s at 144k". DEV Community. https://dev.to/mihai_leanzero/inkling-2-mini-mac-benchmarks-290-s-at-144k-839 (retrieved 2026-11-27)
[44] ian139 (2026). "inkling-2-mini-grounded-writer-lora". Hugging Face. https://huggingface.co/ian139/inkling-2-mini-grounded-writer-lora (retrieved 2026-11-27)
[45] Abiray (2026). "Inkling-2-Mini-Uncensored-GGUF (usage notes)". Hugging Face. https://huggingface.co/Abiray/Inkling-2-Mini-Uncensored-GGUF (retrieved 2026-11-27)
[46] Thinking Machines Lab (2026). "chat_template.jinja for Inkling-2-Mini". Hugging Face. https://huggingface.co/thinkingmachines/Inkling-2-Mini/raw/main/chat_template.jinja (retrieved 2026-11-27)
[47] ml-explore (2026). "Pull request 2086: Add Inkling 2 Mini model". GitHub. https://github.com/ml-explore/mlx-lm/pull/2086 (retrieved 2026-11-27, state via gh api: open, not merged, updated 2026-11-23)
[48] nativ-community (2026). "Inkling-2-Mini-nvfp4 (MLX)". Hugging Face. https://huggingface.co/nativ-community/Inkling-2-Mini-nvfp4 (retrieved 2026-11-27)
[49] jesdga (2026). "Inkling-2-Mini-Basalt". Hugging Face. https://huggingface.co/jesdga/Inkling-2-Mini-Basalt (retrieved 2026-11-27)
[50] mudler (2026). "Inkling-2-Mini-APEX-GGUF". Hugging Face. https://huggingface.co/mudler/Inkling-2-Mini-APEX-GGUF (retrieved 2026-11-27)
[51] catplusplus (2026). "Inkling-2-Nano-160K-v2 (4:8 Sparse NVFP4)". Hugging Face. https://huggingface.co/catplusplus/Inkling-2-Nano-160K-v2 (retrieved 2026-11-27)
[52] Handschrift (2026). "PRODUCT.md, VISION.md, ARCHITECTURE.md". Local files, /Users/theodor.hillmann/dev/handschrift (read 2026-11-27)
[53] Web search (2026). "Thinking Machines Inkling 2 Mini base model pretrained checkpoint release" (results: Medium, MarkTechPost, mixpeek, MindStudio, letsdatascience; none mention a base checkpoint). Searched 2026-11-27

## Methodology Appendix

Mode: deep, as requested. Phases: scope (Mac, latency, base model, family, builds), plan (Hugging Face API sweep first, then cards and trees, then runtime evidence), retrieve (Hugging Face API listings, raw card and file-tree reads for about 40 repos, a dozen web searches and about twenty page fetches), triangulate, synthesize, critique, refine.

Sources. 53 are listed and every one is cited in the body. Primary sources are Thinking Machines cards and post, the llama.cpp pull request and issue pages (state checked with gh api), and the authors' own model cards. Secondary sources are blog posts and search summaries, used only for runtime facts. The Ollama M4 Pro speed of about 27 tok/s appeared only in a search summary, so I did not cite it as a measurement; I used the primary fetch of [41] instead.

Triangulation. Three or more independent sources support: the Mini architecture and sizes [1][2][35]; the release being native 4-bit [1][2][9][23]; no base checkpoint [2][3][7][53]; DSpark being weak on prose [9][11][29][42]. Single-source claims, hedged in the text: the M4 Max decode figure from ddalcu [23] (partly supported by [30]); the cached first-token timings [26][28]; the Strata numbers [13]; the Lucebox prose KL [25].

Deferred or not done. No model was downloaded, loaded or run. The M4 Max memory-bandwidth tier is from my memory, not a source. The Apple GPU memory limit for a 36 GB Mac is extrapolated from a 24 GB ratio. mlx-vlm, mlx-serve and MTPLX raw-completion support is not confirmed in their documentation. Cache hits for each engine were not verified by running them.

Outline adaptation. The initial plan had a section on every Hugging Face variant. The evidence showed the variants differ mainly in runtime and not in weights, so I merged the per-build material into one table-driven finding and spent the saved space on the cache and raw-continuation findings, which decide the outcome.
