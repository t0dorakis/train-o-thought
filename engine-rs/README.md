# Rust engine

`engine/run.sh` execs the release binary on `127.0.0.1:8765`. Completion, word tools and Dream rewrites run in process on native GGUFs. Build with `cargo build --release --locked` here (requires CMake and Clang/libclang). See [source setup](../README.md#run-from-source) and [the HTTP contract](../docs/seam.md). Routine tests use loopback fixtures, not weights.

## Run on a private port

```sh
TOT_HOME="$(mktemp -d)" TOT_ENGINE_PORT=8798 engine/run.sh    # from the repo root
curl -fsS http://127.0.0.1:8798/health
curl -fsS http://127.0.0.1:8798/suggest -H 'Content-Type: application/json' \
  -d '{"text":"On the other side of the river, we could see","tier":"fast"}'
```

A private `TOT_HOME` keeps the owner's settings, texts and event log untouched. Point an editor at the engine with `TOT_ENGINE_URL`. Ctrl+C or SIGTERM stops the engine and the workers it started.

An explicit `TOT_FAST_URL` borrows a local raw completion server; it is never spawned or stopped by Train of Thought. An explicitly configured `TOT_FAST_EXECUTABLE` and `TOT_FAST_MANAGED_PORT` can instead start an external server for supervisor testing. Neither is needed for GGUF inference.

## Completion

Select an installed GGUF such as `gemma-4-E2B-Q4_K_M` in the white view, or set `TOT_FAST_MODEL` to that ID for a new home. The engine uses statically linked llama.cpp/ggml and Metal.

- Native inference uses a single blocking lane, a context of up to 8,192 tokens, and an exact-token KV prefix across requests (rewinding at edits, dropping it on settings changes). A dropped request cancels at load progress, prefill batch or generation token boundaries; it retains admission until the native work returns. Oversize prompts return no suggestion rather than clipping the assembled prompt.
- A fatal native abort exits the engine, not just a worker. Restart the engine with the same `TOT_HOME` to recover saved settings.
- `/health` stays 503 until a synthetic one-token completion succeeds. Startup is capped at 120 s. With no installed default checkpoint, the API still starts. Install a checkpoint before asking for a suggestion.
- One completion model is resident. Selecting another model starts nothing; the next generation retires the previous model before activating the new one.
- One inference is admitted at a time, with no queue: an overlapping request returns an empty suggestion.
- Completions are non-streaming; warm inference has a 60 s deadline. An external server reply is capped at 256 KiB.
- The prompt takes the last 6,000 scalars of the draft, with trailing spaces and tabs removed. `suggest.rs` shapes the first nonblank line locally, returns at most one sentence, and on a token cap drops an incomplete final word when a whole word precedes it.

## Model registry

The white view installs pinned GGUFs with license and provenance files. `engine/models.json` records repositories, revisions, names, lengths and SHA-256 digests. Partial downloads under `$TOT_MODELS_DIR/.downloads` can resume. Completed checkpoints publish atomically and need no restart. One transfer runs at a time; other requests queue FIFO and duplicates join the same job. Disconnecting the progress client does not stop a transfer; use `/models/cancel`. No text or prompts are sent to artifact hosts.

Custom completion models can be placed in `<id>/model.gguf` or configured explicitly with `TOT_FAST_MODEL_DIR` (a path to a file, despite the variable name). Symlinked model directories and files are not registered or removed. Old non-GGUF installs are not read or removed.

The catalog's redistribution flag means redistribution is permitted **subject to the upstream terms**, not that the app redistributes anything:

| Model | License and conditions |
|---|---|
| Gemma E2B / E4B, including words | [Apache-2.0](https://ai.google.dev/gemma/docs/gemma_4_license): include license and applicable notices and identify changes. |
| Dream | [Apache-2.0](https://github.com/DreamLM/Dream/blob/31f94a60d187e3fd481fee3bbc2c732eb94a879c/LICENSE): same conditions; retain upstream and GGUF provenance. |
| LFM Base trial | [LFM Open License v1.0](https://huggingface.co/LiquidAI/LFM2.5-2.6B-Base/blob/c57bdaed1ef166fe3095dda07f4a5e789ad5321e/LICENSE): keep attribution, license and change notices; commercial use at $10M+ annual revenue requires a separate license. |

## Tools

From `engine-rs/`:

```sh
cargo run --release --locked -- voice ~/Downloads/essay.pdf --name essays
cargo run --release --locked -- stats --since 24
cargo run --release --locked -- bench --port 8804 essay.md > essay-bench.md
cargo run --release --locked -- compare "The last ferry cast off"
```

**voice** imports Markdown or plain text. PDF is optional: install Poppler for `pdftotext`, or export as plain text and import that instead. It filters page furniture and selects prose from across the source into `samples/<name>/<name>.md`. The budget defaults to 10,000 characters (`--budget`), with up to 5% slack for whole paragraphs. Re-importing a name replaces that text atomically.

**bench** drives `/suggest` on a running engine. Use a private engine and `TOT_HOME`, because its requests write generated rows that are never shown. With no files it uses the bundled ferry fixture. It takes up to 20 fixed cuts per text, primes each cut with the prefix 40 characters shorter, and reports HTTP wall time, engine time and first-word and first-three-word matches. The first unprimed call is reported separately. These are request times, not key-to-ghost latency. Compare models by selecting one through `/settings` and running again with the same files.

**compare** is the blind taste test. Each nonblank line of `$TOT_HOME/compare.md` is a JSON settings patch, two to four in all, such as `{"temperature":0}` and `{"temperature":0.5}`. It sends the same text with each patch through the configured backend, prints the answers in shuffled order, asks for a pick by number and appends it to `$TOT_HOME/.train-o-thought/compare.jsonl`. Use it with an isolated configuration; saved settings stay unchanged.

**stats** summarizes the event log for the last N hours (default 8,760). Its "per 1000 written ≈" denominator is an estimate: the range of generated document lengths in the window, not a count of edits.

The event log is `$TOT_HOME/.train-o-thought/events.jsonl`: generation, display and feedback rows that share the suggestion id. Generated rows hold the suggestion and context flags, never the prompt or document text. Confidence fields appear only when the worker returns token log-probabilities.

## Configuration

Environment variables are read at startup. Model installations and deletions are visible without restarting.

| Variable | Default | Meaning |
|---|---|---|
| `TOT_HOME` | `~/Documents/Train of Thought` | `prompt.md` (created if missing), `samples/`, `.train-o-thought/` |
| `TOT_SAMPLES` | `$TOT_HOME/samples` | Texts, read recursively; symlinks are skipped |
| `TOT_ENGINE_PORT` | `8765` (standalone), `0` (app-owned sidecar) | App API on IPv4 loopback; `0` lets the OS choose the port |
| `TOT_MODELS_DIR` | `models/` in the main checkout | GGUF installs; in the app bundle this defaults to the support directory's `models/` |
| `TOT_FAST_MODEL` | `gemma-4-E2B-Q4_K_M` | Default completion model id |
| `TOT_FAST_MODEL_DIR` | unset | Explicit local GGUF path, not removable through the registry |
| `TOT_FAST_URL` | unset | Optional borrowed raw completion server; literal loopback HTTP |
| `TOT_FAST_MANAGED_PORT` | unset | Optional external supervisor port on IPv6 loopback; mutually exclusive with `TOT_FAST_URL` |
| `TOT_FAST_EXECUTABLE` | unset | Absolute executable path for the optional external supervisor |
| `TOT_WORDS_MODEL` | `words-gemma-4-E2B-Q4_K_M` | Independent word-tools model id; empty disables word tools |
| `TOT_DIFFUSE_IDLE_SECS` | `300` | Idle timeout for Dream |

Add routes through `router(state)`. Snapshot model and text choices before inference; never hold a state lock across worker I/O. The request body limit is 8 MiB.

## Word tools

Word tools reuse the pinned Gemma E2B completion GGUF by default, with no separate download. A legacy words install can still be used if the completion file is absent. Word tools load on demand in a separate context, with independent admission and KV. The native causal lanes can also reuse the loaded model when both resolve to the same file.

One request uses the words lane at a time; an overlapping request returns an empty list, as does every request when word tools are disabled. `/alternatives` uses the word and English/German language hints, not the sentence. `/surprise` scores only the last 6,000 scalars, omits the document's first word and any clipped word, and reports byte ranges into the original document.

## Diffusion

`/diffuse` uses `dream-v0-base-7b-Q4_K_M`. Install it from the white view; missing weights return 503. The lane loads on first request, releases the model on idle, and checks for client cancellation between steps. It permits a bounded wait for one rewrite at a time. The backend boundary in `src/inference/rewrite.rs` isolates the sampler from the route. See [native build provenance](native/README.md).

The sampler computes the full sequence once with the span masked, keeps the keys and values of the context, and then recomputes only the span for each step (Fast-dLLM's dual cache, one block). The first alternative is greedy; the other two sample at temperature 0.8, top-p 0.95.
