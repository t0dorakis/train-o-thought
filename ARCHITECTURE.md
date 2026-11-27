# Train of Thought: Architecture

Status: Rust engine with managed MLX workers; the editor uses the same loopback API.

## Shape

```
+-----------------------------+   POST /suggest    +------------------------------+
| app/  (Rust, Rune)          | -----------------> | engine-rs/  (Rust)  :8765    |
| black editor, ghost text,   | <----------------- | prompt shape, trimming, log |
| Tab accepts, Cmd+Enter slow |   POST /feedback   +------------------------------+
+-----------------------------+                            |
                                         /                 |               \
                       mlx_lm.server [::1]:8765     words_worker.py    inkling_worker.py
                         base completion           word tools        slow completion + metaphors
```

The contract between app and engine lives in AGENTS.md under "The seam".

## Parts

**Editor app (`app/`).** Native Mac app in Rust on [Rune](https://github.com/anomalyco/rune), pinned to one `dev` revision. It edits one Markdown file, autosaves it, and draws the suggestion as grey text at the caret. It never builds prompts and never knows model names. DESIGN.md defines its look.

**Engine (`engine-rs/`).** `engine/run.sh` execs the Rust service on IPv4 loopback. Rust owns prompt policy, model and voice selection, response shaping and JSONL event logging. MLX stays in separate Python workers. The launcher manages the base server over IPv6 loopback and starts the words and Inkling children on demand over JSON Lines. It reaps owned children on shutdown; an explicit external base URL is borrowed, never restarted or stopped by Rust.

**Fast tier.** Gemma 4 E2B, the pre-trained base model (not the chat model), converted to MLX 4-bit and served by `mlx_lm.server`. A base model simply continues text, which is what tab completion needs. The server's prefix cache means a new keystroke only costs the new tokens.

**Slow tier.** Inkling 2 Mini (Thinking Machines, Apache 2.0), the VisualInference MLX 4-bit build, loaded by a long-lived child with `mlx-vlm`. Inkling is a chat model that thinks before it answers. The engine skips thinking by writing the prompt by hand: it opens the model's turn and places the document there, so the model continues the text directly.

**Style.** No training. The engine puts up to 12,000 characters of the writer's own texts from `~/Documents/Train of Thought/samples/` as context for suggestions. It re-reads the selected voice on each suggestion request. Word alternatives and surprise use a separate Gemma worker and do not use voice samples.

## Measured on this Mac (M4 Max, 36 GB)

See `docs/benchmarks/2026-11-27-models.md`. Summary on a test text with 20 cuts:

| Model | Latency p50 | First word match |
|---|---|---|
| Gemma 4 E2B base, 4-bit | 113 ms | 55% |
| Gemma 4 E4B base, 4-bit | 180 ms | 25% |
| Inkling 2 Mini, 4-bit | 2.3 s | 65% |

The test text is short and not the writer's own, so treat the match rates as rough. These are historical Python-era measurements. To measure the current pipeline, use `engine-rs/target/release/tot-engine bench <your texts>` against the running engine; see the [benchmark instructions](engine-rs/README.md#tools) for comparing tiers and models.

## Decisions

- **MLX over llama.cpp.** MLX is where Apple-silicon work happens in 2026, and `mlx_lm.server` has the prefix cache the fast tier needs. llama.cpp stays installed as a comparison point. Research: `docs/research/2026-11-27-local-inference-runtimes-apple-silicon.md`.
- **Engine as a sidecar, not embedded in the app.** Models change weekly; the Rust app should not. The sidecar also lets the bench reuse the exact production prompt shape.
- **The five-month rule** applies to the app framework and the models. Runtimes are judged by release cadence instead.

## Open questions

- Gemma 4 E4B scored worse than E2B on the test text, with very short answers. This may be a prompt-shape issue rather than the model.
- Inkling has no prefix cache in the current setup. Adding mlx-vlm's prompt cache could cut the slow tier to under a second.
- Retrieval of similar passages from the writer's archive, instead of a fixed sample block.
