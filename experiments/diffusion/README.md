# Text diffusion prototype (phase 1)

A local prototype of a text diffusion language model, outside the app. It runs three operations on any text: **infill** a gap, **renoise** a marked span, and **continue** the text. It records every intermediate denoising state, so a UI could show a sentence "crystallizing" in place. Nothing in `app/` or `engine-rs/` changed.

Measured 2026-11-29 on the M4 Max (36 GB) with the owner's engine idle beside it. Models were loaded one at a time.

## What runs

| File | What it does |
|---|---|
| `diffusion.py` | The sampler. It loads an mlx-lm Qwen2 or Qwen3 checkpoint and runs it with **no causal mask**, so every token sees both sides. It has the three operations and a trace of every step. |
| `worker.py` | A stdio JSON Lines worker shaped like `engine/words_worker.py`. It can become an engine worker later. |
| `prepare.py` | Builds the model folders: Dream GGUF Q8_0 to MLX 4-bit, and the A2D Qwen3 config fix. |
| `sanity.py` | Fails if the model cannot see the right context, and prints a known answer. |
| `bench.py`, `examples.py` | Steps vs latency vs output, English and German. Results are in `results/`. |

```sh
cd experiments/diffusion && uv sync
M=~/dev/train-o-thought/models/.diffusion
.venv/bin/python sanity.py $M/dream-v0-base-7b-4bit dream
printf '%s\n' '{"op":"infill","text":"The cat [gap] on the mat.","tokens":3}' \
  | .venv/bin/python worker.py $M/dream-v0-base-7b-4bit dream
```

### The worker protocol

The worker prints `{"ready":true,"model":"..."}` and then answers one JSON line per request:

- `{"op":"infill","text":"... [gap] ...","tokens":16,"steps":16}`. `[gap:N]` sets the length inline.
- `{"op":"renoise","text":"... [[span]] ...","strength":1.0}`. Strength 1 regenerates the whole span (`tokens` can change its length). A lower strength re-masks that share of the span's **whole words** and keeps the rest.
- `{"op":"continue","text":"...","tokens":24,"block":8}`. `block` denoises left to right in blocks (LLaDA's semi-autoregressive mode).
- Shared options: `steps` (default: one per masked token), `alg` (`entropy`, `maskgit_plus`, `random`), `temperature`, `top_p`, `seed`, `trace`.

Every reply has `text` (the whole new text), `generated` (only the new part), `ms`, `ms_per_step`, `seq_len` and `trace`. The trace lists the span after each step, with `░` for each still-masked token.

## Models

| Model | Kind | Size here | License | Role |
|---|---|---|---|---|
| [Dream-org/Dream-v0-Base-7B](https://huggingface.co/Dream-org/Dream-v0-Base-7B) | **base**, masked diffusion, Qwen2.5 7B architecture | 4.0 GB as MLX 4-bit (from the 8.1 GB [Q8_0 GGUF](https://huggingface.co/mradermacher/Dream-v0-Base-7B-GGUF)) | Apache-2.0 | **The quality model.** |
| [dllm-hub/Qwen3-0.6B-diffusion-mdlm-v0.1](https://huggingface.co/dllm-hub/Qwen3-0.6B-diffusion-mdlm-v0.1) | chat-tuned MDLM, Qwen3 0.6B | 1.5 GB bf16 | Apache-2.0 | Speed probe only. |

**Why Dream base.** Its authors document infilling and any-order decoding without extra training. It is a base model, which matches VISION.md: it continues and fills text instead of answering. Its architecture is plain Qwen2, so the installed `mlx-lm` 0.32.2 runs it once the causal mask is removed. Dream also predicts token *i* at position *i-1* (it was initialised from an autoregressive model), so the sampler shifts logits by one. The known-answer check catches a missing shift: with the shift it fills "The capital of France is ░" with " Paris", "Water boils at 100 degrees ░" with " Celsius", and "Ich trinke gern eine Tasse ░" with " Tee". Without the shift it gives "." and "at".

**Why the 0.6B model is only a probe.** It was tuned on chat data only. Raw prose collapses into ",,,,,," unless the text sits inside an assistant turn, so the frame opens one for it. Even then its prose is weak and its German is poor.

**Downloads: 9.6 GB in total.** That is the Dream Q8_0 GGUF (8.10 GB, sha256 checked against the Hub), the 0.6B model (1.50 GB) and Dream's tokenizer and config files (5 MB). The network gave only about 1-5 MB/s, so the 15.2 GB bf16 Dream checkpoint was not an option. All weights live under `models/.diffusion/`, which the engine's model scan skips: the scan only reads direct children of `models/` that hold a `config.json`. Delete `models/.diffusion/src/` (8.1 GB) once the 4-bit folder is built.

### Options I did not pick

- **llama.cpp `llama-diffusion-cli`** (installed, 1.1.0) runs Dream, LLaDA and RND1 GGUFs. It only continues a prompt, so it offers no infill or renoise. With the same Dream Q8_0 it took 138 ms per step at about 43 tokens, against about 95 ms per step for this MLX 4-bit sampler at the same length, and it has no server mode.
- **LLaDA-8B-Base** (MIT) is the original masked diffusion LLM. It was trained mostly on English and Chinese, so it is weaker for German than Dream's Qwen2.5 base.
- **mlx-vlm 0.8.1** (already in the engine venv) ships diffusion generators for `nemotron_labs_diffusion`, `llada2_moe` and `diffusion_gemma`. Those models are instruct models (Nemotron 3B 4-bit is 2.2 GB under the NVIDIA Open Model License; LLaDA2.0-mini 4-bit is 9 GB; DiffusionGemma 26B-A4B is 13 GB or more). They are the path for an instruct "rewrite this" tool, not for base infill.
- **MacPaw Fast-dLLM-mlx** adds KV caching for Dream-style models. It is the reference for making this faster (see next steps).
- **MDLM-OWT (170M)** is the original MDLM. It uses a GPT-2 tokenizer, English only and its own DiT code. It is too weak to show the interaction.

## Speed

There is no KV cache, so every step is one full forward pass over the whole sequence (frame + text + span). Cost grows with sequence length:

| Sequence length (tokens) | 16 | 32 | 64 | 128 | 256 |
|---|---|---|---|---|---|
| Dream 7B 4-bit, ms per forward pass | 26 | 50 | 94 | 181 | 348 |
| Qwen3 0.6B MDLM bf16, ms per forward pass | 11 | 11 | 12 | 19 | 35 |

Peak memory: Dream 5.0 GB, the 0.6B model 1.9 GB. Load: about 0.3 s from a warm disk cache. First call: 0.1 s.

### Steps vs quality vs latency (Dream, 16 tokens, temperature 0, entropy order)

The sequences are 24-45 tokens long. Latency moved by up to 1.5x between two identical runs, because the owner's engine shares the GPU. The table shows the first, quieter run.

| Steps | Tokens per step | Infill (EN) | Renoise (EN) | Latency | Quality |
|---|---|---|---|---|---|
| 2 | 8 | " when the sun set,, the would,, a beam of light lighted" | " Women h and and and and and ..." | 0.12-0.23 s | Broken: doubled words and stray commas. |
| 4 | 4 | " when the sun set,, the lighthouse would a a beam of light out" | " Women haggled back and forth, selling the prices over, fruit and vegetables" | 0.25-0.45 s | Readable but wrong in places. |
| 8 | 2 | " when the sun set, the lighthouse keeper would shine the bright beam of light" | " Women were selling eggs, cheese, bread, meat, fish, fruit and vegetables" | 0.5-0.95 s | **Good for English.** German still breaks. |
| 16 | 1 | " when the sun set, the lighthouse keeper lit the lamp. Its light danced" | " Women were selling fish, meat, vegetables, fruit, flowers, bread and cakes" | 0.9-1.8 s | Best. German becomes mostly grammatical. |

- `entropy` and `maskgit_plus` order give similar quality. `maskgit_plus` writes a little more varied text ("Women in bright, flowing gowns haggled over prices of fruits and vegetables").
- Temperature 0.8 with top-p 0.95 gives a different, mostly fluent span per seed at the same cost. That is the "re-roll" button.
- Partial renoise is the cheapest operation. At strength 0.25 the English span re-masks two words and takes 0.06-0.15 s; the longer German span takes 0.3-0.9 s.
- The 0.6B model is 6-8x faster (16 steps in about 0.18 s), but its text is not usable.

## Example outputs (Dream base, temperature 0)

Neutral fixture texts, not owner texts. All runs are in `results/`.

**Infill, English** (24 tokens, 24 steps, 2.5 s):
> We left the city before sunrise. The road climbed slowly into the hills, **and the sun was bright and warm. The air was still, and the trees were filled with the green of spring.** By noon we could see the sea.

**Renoise, English, strength 0.4** (re-masks 40% of the words, 4 steps, 0.3 s):
> The library closed at six. Outside, the ░░ flickered░ one by░, and the last students hurried home.
> The library closed at six. **Outside, the streetlights flickered on one by one**, and the last students hurried home.

**Renoise, English, strength 1** (11 tokens, 0.9 s):
> The library closed at six. **The last of the books were returned, the doors closed**, and the last students hurried home.

**Infill, German** (16 tokens, 16 steps, `maskgit_plus` order, 1.7-3.0 s):
> Der Zug hielt kurz vor Mitternacht in einem kleinen Bahnhof. **Der Zug war leer und leblos. Niemand stieg noch ein**, und niemand stieg aus.

**Renoise, German** (16 tokens, 16 steps):
> Im Herbst färben sich die Blätter im Park. **Sie werden gelb, roth und blau. Sie fallen zu Boden**, bevor der erste Frost kommt.

German is the weak spot. Short German spans work. Longer ones drift into repetition ("so heft, so heftig, so heft") or misspellings ("roth", "Tase"). Continuation of a German fragment can also slip into English Wikipedia style ("Am Ende des langen Sommers is a 1954 West ...").

### A denoising sequence (infill, English, 16 tokens, 16 steps)

Each line is one forward pass. `░` is a token that is still noise.

```
░░░░░░░░░░░░░░░░
 when░░░░░░░░░░░░░░░
 when the sun set░░░░░░░░░░░░
 when the sun set, the l░░░░░░░░░
 when the sun set, the lighthouse keeper lit░░░░░░
 when the sun set, the lighthouse keeper lit the░.░░░
 when the sun set, the lighthouse keeper lit the░. Its light░
 when the sun set, the lighthouse keeper lit the lamp. Its light danced
```

The order is not always left to right. In German infill the model first fixes the words that meet the right-hand context, then fills from the left:

```
░░░░░░░░░░░░░░░░
░░░░░░░░░░░░░░░ ein
░░░░░░░░░░ Niemand░░░ ein
░░░░░░░░░. Niemand stieg░ ein
 Der Zug war░░░░░░. Niemand stieg░ ein
 Der Zug war░ und der Zug war leer. Niemand stieg░ ein
 Der Zug war voll und der Zug war leer. Niemand stieg nicht ein
```

In a list it places the commas and "and" first, then the nouns: `░░░░,░,░,░,░,░ and░` becomes "fish, meat, vegetables, fruit, flowers, bread and cakes".

## What interaction it suggests

1. **Fill the gap.** The writer leaves a gap while drafting, for example with a placeholder or a key. The model fills it so that it fits *both* sides. Tab completion cannot do this: Gemma 4 has no fill-in-the-middle tokens.
2. **Shake a phrase.** The writer selects a phrase and presses a key. Strength 0.25-0.5 keeps most words and swaps the rest. It is the sentence-level sibling of word alternatives, and at 0.1-0.4 s it feels instant.
3. **Re-roll a span.** Strength 1 with a new seed gives a fresh version that still fits both sides. Each press costs 0.5-2 s.
4. **Crystallize.** The span starts as a soft grey shimmer, one glyph per token. Words settle in place over 8-16 frames, with the joints (punctuation, "and", the words next to the right context) settling first. The trace already holds every frame. That steady arrival, instead of the instant final text, makes the wait feel like part of the act.

All four keep the writer as the author: the model touches only the span the writer marked. VISION.md asks for exactly that, and this differs from Tab, which writes ahead of the caret.

## Proposed seam and UI for a mode switch (for a later issue)

Nothing here is built. It is a starting point for the issue.

**Engine (engine-rs).** Add a diffusion worker beside the words worker: started on first use, JSON Lines over stdio (this `worker.py`), one request at a time, an empty result on overlap. It holds one diffusion model (Dream 4-bit, 5 GB). The completion worker and the diffusion worker should not both stay resident by default. The engine would reap the idle one, as it already does when the completion model changes.

**Seam (docs/seam.md), new routes:**

- `POST /fill` with `{"before": "...", "after": "...", "tokens": 16, "seed": 0}` returns `{"fill": "...", "frames": ["░░░...", ...], "model": "...", "ms": 900, "id": "..."}`.
- `POST /renoise` with `{"before": "...", "span": "...", "after": "...", "strength": 0.4, "seed": 0}` returns the same shape with `"span"`.
- `/feedback` gains outcomes for the new suggestion kinds, with the same id scheme as `/suggest`.
- The engine cuts the context to a window around the span (for example 96 tokens before and 32 after), because cost grows with sequence length. The app sends text as it does for `/suggest` and never builds prompts.

**App (DESIGN.md).** A mode lives in the white view and in a status-bar glyph: **Tab** (today) or **Diffusion**. In diffusion mode, grey ghost text at the caret is off. Instead:

- A gap shortcut inserts a placeholder; when typing pauses, the gap crystallizes in grey, and Tab accepts it.
- With a selection, one key renoises it (light shake). Pressed again, it re-rolls with a new seed. Esc restores the original.
- Frames play at a fixed rate (for example 40 ms per frame), whatever the model's step time, so the motion feels calm. If the model is slower, the animation waits on the last frame.

The mode is a user choice, not an automatic switch: the two modes compete for the same keys and the same GPU memory.

## Limits and next steps

- **Speed is the main gap.** A 16-token span takes about 1 s; 8 steps are acceptable in English (about 0.5-0.9 s). Two known fixes remain: (1) a context window around the span (64 tokens instead of 256 makes each step about 3.7x cheaper); (2) caching the keys and values of the context, which stays fixed during a fill (the Fast-dLLM dual cache, ported for MLX by MacPaw).
- **Fixed length.** The model fills exactly N tokens. EOS tokens are dropped from the result, which lets a span shrink somewhat. A UI may want 2-3 lengths and pick the most confident one.
- **German** is usable only for short spans with Dream 7B at 4 bits. Try Q8 (8 GB, about 2x slower) or a newer multilingual base diffusion model before building the UI around German.
- **Not verified:** quality of MLX 4-bit against bf16 Dream (the bf16 weights were not downloaded), and behaviour beyond 256 tokens of context.

**Recommended next step:** add the context window and the step-count default (one step per token, capped at 16) to `worker.py`. Then open an issue for `/fill` and `/renoise` with a throwaway UI mock driven by the saved traces. That mock answers the real question, whether crystallizing a span feels good while writing, before any engine work.
