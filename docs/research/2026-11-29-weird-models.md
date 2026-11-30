---
title: Weirder models and other strange things to play with
created: 2026-11-29
updated: 2026-11-29
status: draft
mode: standard
source-count: 53
---

# Weirder models and other strange things to play with

> Status 2026-11-30: model surveys are historical; only the pinned GGUF catalog defines supported models. Dream now rewrites selections in the native engine.

**Question.** The owner asked (translated): "I'd like to use even weirder models that are a bit more unrestricted. What could be on the table for more creative, more artistic output? Or other interesting research models that don't only create words but other weird things we could play with."

**Method.** Web search and page fetches on 2026-11-29. I checked every linked model against the Hugging Face API (repo exists, creation date, license, parameter count, base or instruct) and searched the Hub for MLX and GGUF conversions. EQ-Bench rows use the leaderboard's own model names. The source count covers the 53 linked pages I opened, not the API lookups. "HF created" is the repo creation date, which can precede the public release. Engine facts come from the installed `mlx-lm` 0.32.2 (`sample_utils.py`, `server.py`, `models/`), `engine/words.py`, `engine-rs/src/fast.rs` and `DESIGN.md`. I downloaded no weights, ran no model and did not call the engine. Speed on this Mac is unmeasured for every new model here; "Tab-speed" below means "small enough that it might be".

**Short answer.** The weirdest useful things are not new chat models. They sit next to the model we already run. Someone trained sparse autoencoders on exactly our base model (Gemma 4 E2B). The installed MLX server already supports two creativity samplers that the engine never sends. And a 13B model that has read nothing written after 1930 has a model class in our installed `mlx-lm` (untested here). This page builds on [Why AI writing is mediocre](2026-11-29-ai-writing-mediocrity.md), which found that base models write less alike than chat models. "Unrestricted" models are almost all abliterated *chat* models. That conflicts with VISION.md ("no instruction-tuned chat models for completion"), and a base model rarely needs it.

## Top 5 experiments

| # | Experiment | What it feels like | Effort | Runs locally | Vision |
|---|---|---|---|---|---|
| 1 | **Weirdness dial**: min-p + XTC + higher temperature per request | A slider in the white view: at 0 the ghost text is the safe guess. At 1 it reaches for the second-best word every time, but still in your voice. | S | Yes. `mlx_lm.server` 0.32.2 already accepts `min_p`, `xtc_probability` and `xtc_threshold` per request. The engine's default temperature is 0 (`settings.rs`), and at 0 `mlx-lm` returns the argmax before any sampler runs. The white view already offers temperature 0 to 1.2, so the dial adds the min-p floor and XTC on top of a temperature above 0. | Fits |
| 2 | **Anti-chat decoding**: Gemma 4 E2B base minus Gemma 4 E2B-it | Suggestions avoid exactly the words a chatbot would pick. It is an "anti-slop" mode built from the model itself. | M | Yes. Two E2B models share one tokenizer and are about 2x compute. | Fits (uses the chat model only as a negative) |
| 3 | **Mind strip**: SAE features of our own base model | A thin line under the paragraph names the concepts the model "sees" right now ("legal language", "regret", "lists"). Later you can push a concept up or down. | M (strip), L (steering) | Yes. The SAEs were trained on `google/gemma-4-E2B` itself. Port the encoder to MLX: one matmul + top-k at layer 17. | Fits ("mirror") |
| 4 | **Audible surprise**: surprisal drives the key synth | When you press Space, the word you just finished sets the Space sound: an expected word lands dull, a surprising one rings brighter. You hear the ordinary while you type. | S-M | Yes. No new model; `words.py` already scores every token. A word's score exists only once it ends, so the effect rides on Space and punctuation, not on letters. | Fits ("mirror") |
| 5 | **Talkie 1930**: a base model that has read nothing after 1930 | Switch the model and the ghost text continues your sentence like a 1920s essayist. It is a time-travel lens for your own draft. | S-M (convert, add to model list) | Probably. The installed `mlx-lm` has a `talkie` model class, but nobody here has converted or run the base. 13B is slower than E2B (unmeasured) and the context is only 2,048 tokens. | Departs: it adds a voice that is not the owner's. Treat it as a toy. |

Runners-up: a LoRA on the owner's texts (already on the vision path, not weird), a hear-it-back voice (Kokoro 82M), and a diffusion model that re-rolls a marked span (Dream 7B base, the one with documented infilling). Each is covered below.

---

## 1. Models: creative, unrestricted and odd base models

### "Unrestricted" and "creative" are different axes

- **Unrestricted** means the model does not refuse. Refusals come mostly from instruction and safety tuning. Abliteration removes a refusal direction from the weights of an instruct model. West and Potts found that aligned models lose to their base models on randomness and on creative originality: aligned models favour "pleasant writing over creative originality" ([arXiv 2505.00047](https://arxiv.org/abs/2505.00047), COLM 2025).
- **Base models can still refuse.** The Heretic run on LFM2.5-1.2B-**Base** counted 71/100 refusals before abliteration and 5/100 after ([MuXodious/LFM2.5-1.2B-Base-absolute-heresy](https://huggingface.co/MuXodious/LFM2.5-1.2B-Base-absolute-heresy)). The card does not say why. Nobody has published a refusal count for Gemma 4 E2B base. For Tab completion of the owner's own prose this rarely matters.
- **Creative** means diverse, surprising and low on cliché. That is a sampling and data question more than a refusal question (section 2).

**Risks, plainly.** Abliteration has side effects beyond refusals. On Gemma-4-26B-A4B-it it made trading calls 12.2 points more optimistic, gave longer justifications and used fewer uncertainty words ([arXiv 2607.17427](https://arxiv.org/abs/2607.17427)). It removed refusals but left a script-dependent political bias in place ([arXiv 2610.29342](https://arxiv.org/abs/2610.29342)). The Comma card warns that a model with no alignment "has no guardrails that limit what it may generate" ([common-pile/comma-v0.1-2t](https://huggingface.co/common-pile/comma-v0.1-2t)). A model without refusals will also complete slurs, private data patterns and violent text if the draft leads there. All of this stays on the owner's Mac.

### Abliterated Gemma 4 E2B (all are instruct, so they conflict with the vision)

| Repo | HF created | License | MLX / GGUF | Note |
|---|---|---|---|---|
| [huihui-ai/Huihui-gemma-4-E2B-it-abliterated](https://huggingface.co/huihui-ai/Huihui-gemma-4-E2B-it-abliterated) | 2026-04-08 | apache-2.0 | MLX 4-bit: [EZCon/Huihui-gemma-4-E2B-it-abliterated-4bit-mlx](https://huggingface.co/EZCon/Huihui-gemma-4-E2B-it-abliterated-4bit-mlx) | Card says the first 10 layers are not abliterated. |
| [wangzhang/gemma-4-E2B-it-abliterated](https://huggingface.co/wangzhang/gemma-4-E2B-it-abliterated) | 2026-04-10 | apache-2.0 | GGUF from third parties | Author reports 9/100 refusals at KL 0.0004 (self-reported). |
| [DuoNeural/Gemma-4-E2B-Heretic](https://huggingface.co/DuoNeural/Gemma-4-E2B-Heretic) | 2026-05-01 | gemma | GGUF | Heretic tool; 17/20 comply (self-reported). |
| [deadbydawn101/gemma-4-E2B-Heretic-Uncensored-mlx-4bit](https://huggingface.co/deadbydawn101/gemma-4-E2B-Heretic-Uncensored-mlx-4bit) | 2026-04-02 | apache-2.0 | MLX 4-bit | Quantized from `p-e-w/gemma-4-E2B-it-heretic-ara`. |

The tool behind most of them, [Heretic](https://github.com/p-e-w/heretic), co-optimises refusal rate and KL divergence. It is AGPL-3.0 and the repository is now archived. *Feels like:* the same E2B, minus "I can't help with that". Effort S (swap model). Local: yes, MLX 4-bit exists. **Verdict:** skip for Tab. If the owner wants a no-refusal *slow* tool later, these are the candidates. VISION.md says such a proposal must name the departure.

### Creative-writing benchmarks for small models

EQ-Bench Creative Writing v3 is judged by an LLM, with Elo plus slop and repetition scores. It only tests instruct models, so base models never appear. Small open models in the current data file ([eqbench.com](https://eqbench.com/creative_writing.html), read 2026-11-29; lower slop is better):

| Model | Elo | Slop |
|---|---|---|
| google/gemma-4-12B-it | 1289.5 | 32.3 |
| google/gemma-4-E4B-it | 1092.8 | 35.0 |
| nvidia/NVIDIA-Nemotron-3.5-Bolt-E4B | 1090.4 | 28.1 |
| sam-paech/Darkest-muse-v1 (Gemma 2 9B merge, 2024) | 1088.5 | 42.1 |
| google/gemma-3-4b-it | 1065.7 | 48.8 |
| meta-llama/llama-3.2-3b-instruct | 594.1 | 57.5 |

Frontier models sit around 2,000 to 2,200 Elo. No sub-14B model comes close, and the community creative fine-tunes of Gemma 4 are unbenchmarked: [andyoneal/Gemma-4-E4B-Nightcap](https://huggingface.co/andyoneal/Gemma-4-E4B-Nightcap) (merge of roleplay tunes, gemma license), [TheZeez/gemma-4-e4b-creative-DFT-exp](https://huggingface.co/TheZeez/gemma-4-e4b-creative-DFT-exp) (on a Heretic E4B-it), and Gutenberg-trained tunes at 12B ([alexnt2/Gemma4-Gutenberg-Literotica-12B](https://huggingface.co/alexnt2/Gemma4-Gutenberg-Literotica-12B), gemma license; [ToastyPigeon/gemma-4-12b-marvin-gutenberg-rp-v2](https://huggingface.co/ToastyPigeon/gemma-4-12b-marvin-gutenberg-rp-v2), no license listed) and 31B ([nbeerbower/Gemma4-Gutenberg-31B-Heretic](https://huggingface.co/nbeerbower/Gemma4-Gutenberg-31B-Heretic)). The lowest slop among small models belongs to [nvidia/NVIDIA-Nemotron-3.5-Bolt-E4B-BF16](https://huggingface.co/nvidia/NVIDIA-Nemotron-3.5-Bolt-E4B-BF16), an E4B-it fine-tune from October 2026. [sam-paech/Darkest-muse-v1](https://huggingface.co/sam-paech/Darkest-muse-v1) is the classic literary merge (Gemma 2 9B; source models trained on extracts from 629 public-domain novels; the author warns of "word / concept fixations"), but it dates from 2024 and is instruct.

The EQ-Bench **longform** board ([eqbench.com](https://eqbench.com/creative_writing_longform.html)) has no Gemma 4 E2B or E4B entry; Gemma 4 12B-it scores 48.7/100, Gemma 3 4B-it 34.4 and Qwen3 4B 17.0. **Searched, found nothing usable:** 2025-2026 poetry models (only old GPT-2 and Llama 3.x poetry LoRAs), and small German-only base models (the nearest is the German-English Soofi S 30B-A3B report, [arXiv 2607.09424](https://arxiv.org/abs/2607.09424), weights not confirmed).

*Feels like:* a chattier, more "literary" ghost text that is not yours. Effort S to M (convert, prompt as chat). Local: yes, GGUF for most, MLX for few. **Verdict:** none of these beats "base model + owner's texts" on the vision's own test, and all are chat models.

### Base models with unusual pretraining (the genuinely weird ones)

| Model | Size | HF created | License | Data | MLX / GGUF | Feel |
|---|---|---|---|---|---|---|
| [talkie-lm/talkie-1930-13b-base](https://huggingface.co/talkie-lm/talkie-1930-13b-base) | 13B | 2026-04-20 | apache-2.0 | 260B tokens of pre-1931 English: books, newspapers, patents, case law | Official repo is a raw 53 GB checkpoint. HF-format conversions: [xiaoningwang/talkie-1930-13b-base-hf](https://huggingface.co/xiaoningwang/talkie-1930-13b-base-hf). GGUF: [niklassheth/talkie-1930-13b-base-GGUF](https://huggingface.co/niklassheth/talkie-1930-13b-base-GGUF). Most MLX conversions are of the `-it` model; [N8Programs/talkie-box](https://huggingface.co/N8Programs/talkie-box) (MLX, tagged with the 1930 base) and [kofdai/talkie-1930-13b-mlx-mixed](https://huggingface.co/kofdai/talkie-1930-13b-mlx-mixed) (MLX) were not inspected. | 1930 English. It doubts a second world war will happen ([the-decoder](https://the-decoder.com/here-is-what-an-llm-that-knows-nothing-after-1930-thinks-our-world-looks-like-in-2026/)). |
| [talkie-lm/talkie-web-13b-base](https://huggingface.co/talkie-lm/talkie-web-13b-base) | 13B | 2026-04-20 | apache-2.0 | Same architecture and compute, trained on FineWeb | none checked | A control twin: same model, modern web. |
| [mhla/gpt1900-d34-22btok](https://huggingface.co/mhla/gpt1900-d34-22btok) | 3.3B (per [awesome-vintage-llms](https://github.com/entanglr/awesome-vintage-llms)) | 2026-02-23 | mit | Pre-1900 text | none found | Victorian. Format not checked. |
| Ranke-4B ([GitHub](https://github.com/history-llms/ranke-history-llms)) | 4B | v1 Dec 2025, v2 Aug 2026 | Apache-2.0 | Time-stamped historical text with cutoffs 1900, 1913, 1929 | No Hugging Face repo found; the page names no download location. | Not usable until weights are findable. |
| [common-pile/comma-v0.1-2t](https://huggingface.co/common-pile/comma-v0.1-2t) | 7B | 2025-06-05 | apache-2.0 | Only openly licensed and public-domain text, English | none checked | Cleaner provenance, older-book flavour, no guardrails. |
| [allenai/Bolmo-1B](https://huggingface.co/allenai/Bolmo-1B) / [allenai/Bolmo-7B](https://huggingface.co/allenai/Bolmo-7B) | 1.5B / 7.6B | 2025-12 | apache-2.0 | Byte-level retrofit of Olmo | No MLX class in `mlx-lm` 0.32.2 | Sees letters, not tokens (section 3). |

*Feels like:* your sentence finished by a 1930 newspaper, a Victorian novel or a public-domain library. Effort S to M per model (convert, add to the model list). Local: Talkie and Comma have MLX model classes; Bolmo does not.

The Talkie details come from the [talkie repo](https://github.com/talkie-lm/talkie) and its [model card](https://huggingface.co/talkie-lm/talkie-1930-13b-base). Its instruct twin was tuned on etiquette manuals, letter-writing guides and poetry collections. A related paper found that "naive" models, kept ignorant of a topic, produced seed ideas rated more novel ([arXiv 2611.11725](https://arxiv.org/abs/2611.11725), abstract only).

**Talkie on this Mac.** `mlx-lm` 0.32.2 ships `models/talkie.py` (Apple, 2026), so `mlx_lm.convert` from the HF-format base and `mlx_lm.server` should work. The config allows only **2,048 positions**, so the voice samples and the 6,000-character draft tail will not both fit. The prompt must shrink to the draft tail. At 13B and 4-bit, expect roughly 7 GB and several times E2B's latency. That is unmeasured; `tot-engine bench` would tell. It writes English only.

### Newer small base models (Tab-speed candidates)

All are pretrained base checkpoints. All have a model class in the installed `mlx-lm` (`gemma4`, `qwen3_5`, `lfm2`, `smollm3`, `ministral3`, `olmo3`).

| Model | Params | HF created | License | German | MLX conversion |
|---|---|---|---|---|---|
| [google/gemma-4-E2B](https://huggingface.co/google/gemma-4-E2B) (today) | 5.1B raw, 2.3B effective | 2026-03-02 | apache-2.0 | works today (PRODUCT.md) | in use |
| [google/gemma-4-E4B](https://huggingface.co/google/gemma-4-E4B) | 8B raw, 4.5B effective | 2026-03-02 | apache-2.0 | as E2B | measured earlier: 180 ms p50, 25% first-word match (ARCHITECTURE.md) |
| [Qwen/Qwen3.5-0.8B-Base](https://huggingface.co/Qwen/Qwen3.5-0.8B-Base) / [Qwen/Qwen3.5-2B-Base](https://huggingface.co/Qwen/Qwen3.5-2B-Base) / [Qwen/Qwen3.5-4B-Base](https://huggingface.co/Qwen/Qwen3.5-4B-Base) | 0.9 / 2.3 / 4.7B, with vision encoder | 2026-02-27/28 | apache-2.0 | 201 languages claimed ([card](https://huggingface.co/Qwen/Qwen3.5-2B-Base)) | only [Robin1333k/Qwen3.5-2B-Base-MLX-6bit](https://huggingface.co/Robin1333k/Qwen3.5-2B-Base-MLX-6bit); convert yourself |
| [LiquidAI/LFM2.5-1.2B-Base](https://huggingface.co/LiquidAI/LFM2.5-1.2B-Base) | 1.2B | 2026-01-05 | other (Liquid licence) | yes (8 languages) | [mlx-community/LFM2.5-1.2B-Base-4bit](https://huggingface.co/mlx-community/LFM2.5-1.2B-Base-4bit) |
| [mistralai/Ministral-3-3B-Base-2512](https://huggingface.co/mistralai/Ministral-3-3B-Base-2512) | 3.4B + 0.4B vision | 2025-10-31 | apache-2.0 | yes | [mlx-community/Ministral-3-3B-Base-2512-4bit](https://huggingface.co/mlx-community/Ministral-3-3B-Base-2512-4bit) |
| [HuggingFaceTB/SmolLM3-3B-Base](https://huggingface.co/HuggingFaceTB/SmolLM3-3B-Base) | 3.1B | 2025-06-19 | apache-2.0 | yes (6 native) | [mlx-community/SmolLM3-3B-Base-4bit](https://huggingface.co/mlx-community/SmolLM3-3B-Base-4bit) |
| [allenai/Olmo-3-1025-7B](https://huggingface.co/allenai/Olmo-3-1025-7B) | 7.3B | 2025-09-12 | apache-2.0 | not checked | [mlx-community/Olmo-3-1025-7B-bfloat16](https://huggingface.co/mlx-community/Olmo-3-1025-7B-bfloat16) only |

Sources: the [Gemma 4 launch post](https://huggingface.co/blog/gemma4) confirms a base checkpoint for every size and says nothing about fill-in-the-middle. The other facts come from the [LFM2.5](https://huggingface.co/LiquidAI/LFM2.5-1.2B-Base), [Ministral 3](https://huggingface.co/mistralai/Ministral-3-3B-Base-2512) and [SmolLM3](https://huggingface.co/HuggingFaceTB/SmolLM3-3B-Base) cards. **Verdict:** these are not weirder than Gemma; they are differently average. A different base model is worth a blind test only as "another voice". The LFM2.5 1.2B is the fastest candidate for a second, cheap model (for example as the amateur in contrastive decoding). *Feels like:* a different ghost voice in the model switcher. Effort S (convert, add to the list, run `tot-engine bench`). Local: yes, all have MLX classes.

## 2. Weirder output without a new model

| Idea | Feels like | Effort | Local / how | Evidence |
|---|---|---|---|---|
| **Min-p + higher temperature** | Riskier words that stay coherent | S | Request field `min_p` in `mlx_lm.server` 0.32.2; the engine sends only `temperature` today (`fast.rs`) | Min-p keeps quality at high temperature where top-p breaks; humans preferred it for creativity ([arXiv 2407.01082](https://arxiv.org/abs/2407.01082), ICLR 2025 oral). The mediocrity page warns that temperature alone soon turns to gibberish and is not a voice. |
| **XTC** (exclude top choices) | The model skips its own favourite word, often | S | Request fields `xtc_probability`, `xtc_threshold`; the server already protects newline and EOS from exclusion | Author's start values: threshold 0.1, probability 0.5, with min-p 0.02 ([PR #6335](https://github.com/oobabooga/text-generation-webui/pull/6335)). Some models lose coherence. |
| **DRY, typical-p, mirostat** | Less repetition | M | Not in `mlx-lm` 0.32.2; a custom logits processor in a worker | Only `repetition_penalty`, `presence_penalty` and `logit_bias` exist. |
| **Antislop list** | Bans the owner's own tics or AI clichés | S (logit_bias), M (backtracking) | `logit_bias` per request for single tokens; phrase-level needs backtracking | The Antislop sampler handles 8,000+ patterns where token bans break at about 2,000 ([arXiv 2510.15061](https://arxiv.org/abs/2510.15061)). |
| **Contrastive decoding** | Picks words a big model likes and a small model does not | M | Two models in one worker; same tokenizer needed | Expert minus amateur beats nucleus sampling on stories ([arXiv 2210.15097](https://arxiv.org/abs/2210.15097)). Proxy-tuning adds a tuned-minus-untuned difference ([arXiv 2401.08565](https://arxiv.org/abs/2401.08565)). **Anti-chat decoding** (top-5 #2) flips proxy-tuning's sign: base logits minus a fraction of (E2B-it minus E2B). That is my hypothesis, built from these papers and the base-beats-aligned result; no source tests it. |
| **Steering / control vectors** | A "stranger / plainer / darker" knob | M | [repeng](https://github.com/vgel/repeng) is PyTorch (MIT); [mlxterp](https://github.com/coairesearch/mlxterp) computes and adds steering vectors in MLX (MIT; Gemma not named) | repeng's "trippy" vector: vivid at strength 1, incoherent at 2.2. |
| **SAE features** | Name and nudge concepts | M-L | [decoderesearch/gemma-4-saes](https://huggingface.co/decoderesearch/gemma-4-saes) (see below) | |
| **Logit lens** | Hover a word to see what layers 8, 16 and 28 guessed before the final answer | M | `mlxterp.logit_lens()` claims any MLX model; Gemma 4's per-layer embeddings are untested | |
| **LoRA on owner's texts** | Voice without a long prompt | M | `mlx_lm.lora` is installed (LoRA, DoRA, QLoRA). E4B base 4-bit peaked at 6.2 GB of training memory on a 36 GB Mac ([mlx-lora-mac](https://github.com/claudiucalomfirescu/mlx-lora-mac), toy tasks) | VISION.md already plans a personal layer behind a blind test. Not weird, the most direct "more like me". |
| **Merging / frankenmerges** | Unpredictable hybrids | L | [mergekit](https://github.com/arcee-ai/mergekit) (LGPL-3.0, runs on CPU) passthrough stacks layers | No 2026 creative frankenmerge at small size found. Gemma 4's per-layer embeddings make layer surgery risky. Low value. |

**Gemma Scope status.** Google's [Gemma Scope 2](https://huggingface.co/google/gemma-scope-2-1b-pt) (Dec 2025, CC-BY-4.0) covers **Gemma 3** 270M to 27B, pretrained and instruct, with SAEs, transcoders and crosscoders. I found no official Google release for Gemma 4. A May 2026 paper on Gemma 4 E2B-IT trained its own SAE instead ([arXiv 2605.30162](https://arxiv.org/abs/2605.30162), abstract only). **But** Decode Research (David Chanin, Johnny Lin) published Matryoshka BatchTopK SAEs for Gemma 4 E2B (layers 6, 17, 28), E4B and 31B ([card](https://huggingface.co/decoderesearch/gemma-4-saes), HF created 2026-04-25). Their `runner_cfg.json` says `"model_name": "google/gemma-4-E2B"`: our base model, not the chat one. Each has 65k latents with 2k and 16k inner prefixes, trained on 1B tokens of the Pile without chat formatting. [Neuronpedia](https://www.neuronpedia.org/gemma-4-e2b) hosts browsable feature pages for the layer-17 set. The card states no license, so check before shipping. The SAEs were trained on full-precision activations; our 4-bit model will drift a little. Feature labels live on Neuronpedia; download them once so the writer's text never leaves the Mac.

## 3. Non-left-to-right and other weird things

**Text diffusion (rewrite or fill a span at once).** No diffusion model is Tab-ready on this Mac, and `mlx-lm` 0.32.2 has no diffusion decoder. The options:

| Model | Size | Base? | License | MLX | Note |
|---|---|---|---|---|---|
| [nvidia/Nemotron-Labs-Diffusion-3B-Base](https://huggingface.co/nvidia/Nemotron-Labs-Diffusion-3B-Base) | 3.8B | base | NVIDIA Open Model License | instruct only: [mlx-community/Nemotron-Labs-Diffusion-3B-4bit](https://huggingface.co/mlx-community/Nemotron-Labs-Diffusion-3B-4bit) (2.2 GB, converted with mlx-vlm) | One model, three modes: left-to-right, diffusion and self-speculation ([card](https://huggingface.co/nvidia/Nemotron-Labs-Diffusion-3B)). The smallest real option. |
| [Dream-org/Dream-v0-Base-7B](https://huggingface.co/Dream-org/Dream-v0-Base-7B) | 7.6B | base | apache-2.0 | none | Infilling and any-order decoding without special training ([blog](https://hkunlp.github.io/blog/2025/dream/)). |
| [GSAI-ML/LLaDA-8B-Base](https://huggingface.co/GSAI-ML/LLaDA-8B-Base) | 8B | base | mit | none | The original masked-diffusion LLM. |
| [inclusionAI/LLaDA2.1-mini](https://huggingface.co/inclusionAI/LLaDA2.1-mini) | 16B MoE | instruct | apache-2.0 | 2.0 only: [mlx-community/LLaDA2.0-mini-4bit](https://huggingface.co/mlx-community/LLaDA2.0-mini-4bit) (9 GB) | Can edit its own tokens while generating ([card](https://huggingface.co/inclusionAI/LLaDA2.1-mini)). |
| [google/diffusiongemma-26B-A4B-it](https://huggingface.co/google/diffusiongemma-26B-A4B-it) | 25.8B MoE, 3.8B active | instruct | apache-2.0 | [mlx-community/diffusiongemma-26B-A4B-it-4bit](https://huggingface.co/mlx-community/diffusiongemma-26B-A4B-it-4bit) | Fine-tuned from Gemma 4, 256-token blocks ([arXiv 2608.00146](https://arxiv.org/abs/2608.00146)). Stock `mlx-lm` and `mlx-vlm` cannot load it; it needs `mlx-optiq` ([OptiQ card](https://huggingface.co/mlx-community/diffusiongemma-26B-A4B-it-OptiQ-4bit)) or [Fast-dLLM-mlx](https://github.com/MacPaw/Fast-dLLM-mlx). |

Mercury (Inception) is API-only. Gemini Diffusion is closed. *Feels like:* mark three words and press a key; the model rewrites only that span so it fits both sides. Effort L. Vision: rewriting a span the owner marks is close to word alternatives; rewriting whole sentences unasked would break "I stay the author". Gemma 4 documents no fill-in-the-middle tokens, so a plain base model cannot do this without a diffusion model.

**Byte-level.** [Bolmo](https://allenai.org/blog/bolmo) (Dec 2025) gains about 20 points over Olmo 3 on character tasks and decodes about 125 bytes/s against 150 for the subword twin. *Feels like:* completions that can rhyme, pun and finish a half-typed word. Effort L (no MLX class). Watch only.

**Embedding tricks.** [google/embeddinggemma-300m](https://huggingface.co/google/embeddinggemma-300m) (gemma licence, 100+ languages; [mlx-community/embeddinggemma-300m-4bit](https://huggingface.co/mlx-community/embeddinggemma-300m-4bit)) can place every sentence the owner wrote on a map. [vec2text](https://github.com/vec2text/vec2text) turns embeddings back into text and shows smooth blends between two sentences. The README offers inverters for OpenAI ada-002 and GTR-base (English; GTR weights partly "upon request"), so blending works only with [sentence-transformers/gtr-t5-base](https://huggingface.co/sentence-transformers/gtr-t5-base). *Feels like:* "show me the sentence halfway between this one and my favourite paragraph from 2019". Effort M (retrieval), L (inversion). Retrieval of the owner's own nearest sentences is the useful half and is already an open question in ARCHITECTURE.md.

**Interpretability toys.** Top-5 #3 (mind strip) and the logit lens above. [mlx-lm-lens](https://github.com/adeelahmad/mlx-lm-lens) is a second MLX tool (Apache-2.0) that streams per-layer top-k predictions while generating; it handles 4-bit models.

**Sound that reacts to text.** The app already synthesises every key ([DESIGN.md](../../DESIGN.md#sound)).

| Model | Size | Licence | Mac | Feels like | Effort |
|---|---|---|---|---|---|
| None: surprisal to pitch (top-5 #4) | 0 | n/a | yes | Hear predictable words go dull | S-M |
| [google/magenta-realtime-2](https://huggingface.co/google/magenta-realtime-2) small | 230M (base 2.4B) | weights CC-BY-4.0, code Apache-2.0 | Real-time on any Apple-silicon Mac via an MLX C++ engine ([GitHub](https://github.com/magenta/magenta-realtime)) | A slow ambient bed whose style follows the paragraph's mood words; about 200 ms control latency | M |
| [stabilityai/stable-audio-3-small-sfx](https://huggingface.co/stabilityai/stable-audio-3-small-sfx) | 50M per the MLX README (568M on HF with its text encoder) | Stability Community | Official MLX build: 10 s of audio in about 1 s on an M1 ([README](https://github.com/Stability-AI/stable-audio-3/blob/main/optimized/mlx/README.md)) | A one-off foley sound when a paragraph ends | M |
| [stabilityai/stable-audio-open-small](https://huggingface.co/stabilityai/stable-audio-open-small) | 0.5B | Stability Community | Community MLX port | Up to 11 s of stereo sound effects ([card](https://huggingface.co/stabilityai/stable-audio-open-small)) | M |
| [mlx-community/Kokoro-82M-bf16](https://huggingface.co/mlx-community/Kokoro-82M-bf16) | 82M | apache-2.0 | MLX | Read the paragraph aloud to hear its rhythm | S-M |

**Image mood.** [black-forest-labs/FLUX.2-klein-4B](https://huggingface.co/black-forest-labs/FLUX.2-klein-4B) (Apache-2.0, 4 steps) runs through mflux ([mflux-community/flux2-klein-4b-mflux-q4](https://huggingface.co/mflux-community/flux2-klein-4b-mflux-q4)); [deepsweet/Z-Image-Turbo-6B-MLX-Q4](https://huggingface.co/deepsweet/Z-Image-Turbo-6B-MLX-Q4) is an alternative. No source measures either on an M4 Max. *Feels like:* a small mood plate when a text is finished. Effort M. It is decoration, not writing help, and needs a prompt the app would have to derive from the text.

## 4. Why this ranking

1. **Weirdness dial** is two request fields and one setting. It tests the owner's real question ("weirder") on the voice he already has, and it is reversible. The log-probability gate proposed in [Fast decision models](2026-11-27-fast-decision-models.md) would hide exactly the low-confidence suggestions the dial produces, so the dial must loosen that gate.
2. **Anti-chat decoding** targets the vision's main enemy, the average chat voice, with the model family we already ship. It is unproven, so it needs the blind test from VISION.md.
3. **Mind strip** is the only "see what the model thinks" toy that matches our exact model, and it can grow into steering.
4. **Audible surprise** turns an existing signal into the existing synth. It is the cheapest "other weird thing" and it is pure mirror.
5. **Talkie 1930** is the most surprising model found, and it runs with the installed MLX code. Its short context and foreign voice keep it a toy.

Not ranked: abliterated models (instruct, side effects), creative fine-tunes (instruct, unbenchmarked or weak), diffusion (no MLX decoder, too big or too slow for Tab), byte-level (no MLX), images (off the writing path).

## Notes on sources

- Gemma Scope 2 announcement and DeepMind release log, via search only; facts above come from the opened HF card.
- Read at the abstract only: arXiv 2505.00047, 2607.17427, 2610.29342, 2407.01082, 2510.15061, 2210.15097, 2401.08565, 2608.00146, 2611.11725, 2605.30162, 2607.09424.
- Model facts come from Hugging Face API lookups on 2026-11-29; cards were opened where the text quotes them.
- EQ-Bench numbers come from `creative_writing.js` v1.0.91, loaded by the leaderboard page on 2026-11-29.
