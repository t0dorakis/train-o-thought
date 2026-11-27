# Train of Thought: Architecture

Status: first working version, 2026-11-27.

## Shape

```
+-----------------------------+   POST /suggest    +------------------------------+
| app/  (Rust, Rune)          | -----------------> | engine/serve.py  :8765       |
| black editor, ghost text,   | <----------------- | prompt shape, trimming, log  |
| Tab accepts, Cmd+Enter slow |   POST /feedback   +------------------------------+
+-----------------------------+                       |                    |
                                          fast tier   v                    v  slow tier
                                 +---------------------------+  +---------------------------+
                                 | mlx_lm.server :8081       |  | Inkling 2 Mini, in-process |
                                 | Gemma 4 E2B base, 4-bit   |  | mlx-vlm, 4-bit             |
                                 | prefix cache, ~110 ms     |  | raw prompt, ~2-4 s         |
                                 +---------------------------+  +---------------------------+
```

The contract between app and engine lives in AGENTS.md under "The seam".

## Parts

**Editor app (`app/`).** Native Mac app in Rust on [Rune](https://github.com/anomalyco/rune), pinned to one `dev` revision. It edits one Markdown file, autosaves it, and draws the suggestion as grey text at the caret. It never builds prompts and never knows model names. DESIGN.md defines its look.

**Engine (`engine/serve.py`).** A small loopback HTTP service. It builds the prompt from the writer's own samples plus the end of the document, calls a model, trims the output to whole words and at most one sentence (two for the slow tier), and logs every shown, accepted and dismissed suggestion to `~/Documents/Train of Thought/.train-o-thought/events.jsonl`.

**Fast tier.** Gemma 4 E2B, the pre-trained base model (not the chat model), converted to MLX 4-bit and served by `mlx_lm.server`. A base model simply continues text, which is what tab completion needs. The server's prefix cache means a new keystroke only costs the new tokens.

**Slow tier.** Inkling 2 Mini (Thinking Machines, Apache 2.0), the VisualInference MLX 4-bit build, loaded in-process with `mlx-vlm`. Inkling is a chat model that thinks before it answers. The engine skips thinking by writing the prompt by hand: it opens the model's turn and places the document there, so the model continues the text directly.

**Style.** No training. The engine puts up to 12,000 characters of the writer's own texts from `~/Documents/Train of Thought/samples/` in front of every prompt. It re-reads that folder on each request.

## Measured on this Mac (M4 Max, 36 GB)

See `docs/benchmarks/2026-11-27-models.md`. Summary on a test text with 20 cuts:

| Model | Latency p50 | First word match |
|---|---|---|
| Gemma 4 E2B base, 4-bit | 113 ms | 55% |
| Gemma 4 E4B base, 4-bit | 180 ms | 25% |
| Inkling 2 Mini, 4-bit | 2.3 s | 65% |

The test text is short and not the writer's own, so treat the match rates as rough. Rerun with `cd engine && uv run python bench.py <your texts>`.

## Decisions

- **MLX over llama.cpp.** MLX is where Apple-silicon work happens in 2026, and `mlx_lm.server` has the prefix cache the fast tier needs. llama.cpp stays installed as a comparison point. Research: `docs/research/2026-11-27-local-inference-runtimes-apple-silicon.md`.
- **Engine as a sidecar, not embedded in the app.** Models change weekly; the Rust app should not. The sidecar also lets the bench reuse the exact production prompt shape.
- **The five-month rule** applies to the app framework and the models. Runtimes are judged by release cadence instead.

## Open questions

- Gemma 4 E4B scored worse than E2B on the test text, with very short answers. This may be a prompt-shape issue rather than the model.
- Inkling has no prefix cache in the current setup. Adding mlx-vlm's prompt cache could cut the slow tier to under a second.
- Retrieval of similar passages from the writer's archive, instead of a fixed sample block.
