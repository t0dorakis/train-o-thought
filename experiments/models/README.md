# Raw Tab model bake-off (#24)

Run on Apple silicon with the engine's `mlx-lm` environment (`0.32.2` for #24), Python 3.12 and the engine's pinned Rust toolchain. No app, voice samples, system prompt, chat template, or production server is used. `tab.rs` calls the Rust engine's actual prompt and ghost-text shaping functions. The generation request mirrors `engine-rs/src/{fast,suggest}.rs`, except for the explicit seed at temperature 0.8.

From the repo root, download the three pinned checkpoints into ignored `models/` with the Hugging Face CLI (`HF_HUB_DISABLE_XET=1` uses HTTPS instead of Xet). `PY` should point to an existing environment with MLX-LM; use a read-only path to the existing Gemma 4 E2B base MLX 4-bit weights as `GEMMA`.

```sh
hf download nikimoriOne/Qwen3.5-2B-Base-4bit --revision c32119831cebc79ff3fcccd3f41825ca8831a3ef --local-dir models/qwen-3.5-2b-base-4bit
hf download LiquidAI/LFM2.5-2.6B-Base --revision c57bdaed1ef166fe3095dda07f4a5e789ad5321e --local-dir models/lfm2.5-2.6b-base-source
hf download NovaCorp/Nano.Imp-Creative.Writing-Heretic-3.2-1B --revision f9dea1e624b2bb1d9bd4dbba77c3b79ada1c8169 --local-dir models/nano-imp-1b-source

PY=engine/.venv/bin/python
GEMMA=models/gemma-4-E2B-4bit
"$PY" experiments/models/bakeoff.py gemma "$GEMMA"
"$PY" experiments/models/bakeoff.py qwen models/qwen-3.5-2b-base-4bit
"$PY" experiments/models/bakeoff.py lfm models/lfm2.5-2.6b-base-4bit --convert models/lfm2.5-2.6b-base-source
# mlx-lm 0.32.2's Llama loader reads legacy RoPE keys. Normalize the local
# Nano config before conversion so it uses the checkpoint's intended RoPE.
"$PY" experiments/models/legacy_llama_rope.py models/nano-imp-1b-source/config.json
"$PY" experiments/models/bakeoff.py nano models/nano-imp-1b-4bit --convert models/nano-imp-1b-source
```

Use a fresh label on reruns; omit `--convert` if the converted weights already exist. Conversion and inference hold the shared model slot (TCP listener on loopback port 8830); the owned worker listens on 8840 and is reaped when each run exits. No model is fetched during inference. Keep `.mephisto-proof/` out of Git (check your local excludes).

Each run uses the same 15 synthetic cuts (5 plain English, 5 absurd English, 5 German), a 12-token ceiling, a newline stop and top-2 logprobs. Per cut and temperature it discards the first request from latency statistics, then measures three repeats; only temperature 0.8 uses seed 24. The repeats estimate latency, not additional quality samples. Report both warm p50 and the p50 for requests that actually used all 12 tokens (early stops otherwise make a model look faster). Results include server-reported cached tokens: warm process does not necessarily mean warm KV cache, particularly for hybrid recurrent models. Measured time includes loopback HTTP, excludes editor debounce and Rust shaping, and is not time to first token. The memory receipt records macOS `footprint` after the replay (including peak if available), plus RSS in JSON. Raw and shaped completions, server logs and memory receipts stay local in `.mephisto-proof/`.
