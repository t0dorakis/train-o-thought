# Rust engine

`engine/run.sh` execs the release binary on `127.0.0.1:8765`. Completion runs in-process for GGUF or uses a managed MLX worker on IPv6 loopback. Word tools and span rewrites prefer an installed native GGUF and retain their legacy MLX workers. Build with `cargo build --release --locked` here (requires CMake and Clang/libclang), and install the Python workers with `(cd ../engine && uv sync --locked)`. First-time setup is in [the project README](../README.md#run-from-source); the HTTP contract is [docs/seam.md](../docs/seam.md). Tests use loopback fixtures and need no model.

## Run on a private port

```sh
TOT_HOME="$(mktemp -d)" TOT_ENGINE_PORT=8798 engine/run.sh    # from the repo root
curl -fsS http://127.0.0.1:8798/health
curl -fsS http://127.0.0.1:8798/suggest -H 'Content-Type: application/json' \
  -d '{"text":"On the other side of the river, we could see","tier":"fast"}'
```

A private `TOT_HOME` keeps the owner's settings, texts and event log untouched. Point an editor at the engine with `TOT_ENGINE_URL`. Ctrl+C or SIGTERM stops the engine and the workers it started.

To borrow a completion server that already runs, set `TOT_FAST_URL='http://[::1]:<port>/v1/completions'`. A borrowed server is never spawned, retried or killed. Setting both `TOT_FAST_URL` and `TOT_FAST_MANAGED_PORT` is an error. Stock `mlx_lm.server` trims the leading space of byte-level BPE completions; the managed `engine/fast_worker` wrapper preserves it.

## Completion

Select an installed GGUF such as `gemma-4-E2B-Q4_K_M` in the white view, or set `TOT_FAST_MODEL` to that ID for a new home. The owned engine uses statically linked llama.cpp/ggml and Metal; no `fast_worker` process is started for that selection. Explicit borrowed completion URLs remain MLX-only.

- Native inference uses a single blocking lane, a context of up to 8,192 tokens, and an exact-token KV prefix across requests (rewinding at edits, dropping it on settings changes). A dropped request cancels at load progress, prefill batch or generation token boundaries; it retains admission until the native work returns. Oversize prompts return no suggestion rather than clipping the assembled prompt.
- A fatal native abort exits the engine, not just a worker. Restart the engine with the same `TOT_HOME` to recover saved settings.
- `/health` stays 503 until a synthetic one-token completion succeeds. Startup is capped at 120 s. With no installed default checkpoint, the managed API still starts but waits for a local model selection before spawning a worker.
- One completion model is resident. Selecting another model starts nothing; the next generation retires the previous model before activating the new one.
- One inference is admitted at a time, with no queue: an overlapping request returns an empty suggestion.
- For MLX, a dead process, an unhealthy generation loop or an inference timeout replaces the worker, and the request that found it retries once. An HTTP error with a healthy `/health` restarts nothing. Failed startups back off for 1 s.
- Completions are non-streaming. MLX replies are capped at 256 KiB, and its health probe has a 1 s deadline. Warm inference has a 60 s deadline.
- The prompt takes the last 6,000 scalars of the draft, with trailing spaces and tabs removed. `suggest.rs` shapes the first nonblank line locally, returns at most one sentence, and on a token cap drops an incomplete final word when a whole word precedes it.

## Model registry

The white view is the installer. The engine starts with an empty models directory; completion, words and Dream resolve through the registry on demand. Missing weights do not start a worker or fetch anything. Locally prepared checkpoints with a config and non-empty safetensors remain usable, including the old `.diffusion/dream-v0-base-7b-4bit` location. Symlinked model directories are not registered or removed. To keep a manual checkpoint outside the registry, use an explicit worker override.

[`engine/models.json`](../engine/models.json) embeds the list of public repositories, pinned revisions, paths, download sizes and SHA-256 checksums. A ready MLX snapshot needs only `sources`. For upstream weights, `prepare` selects the local conversion in [`engine/prepare_model.py`](../engine/prepare_model.py); source files are verified before the converter sees them. Changing hosts requires replacing the source pins, sizes and hashes and, for ready MLX files, dropping `prepare`. The community Gemma 4 base MLX packages are not byte-for-byte the text-only conversions used in the original checkout. The words entry is an independently removable copy of E2B: set `TOT_WORDS_MODEL=gemma-4-E2B-4bit` to share the completion install instead. Inkling is retired; the A2D checkpoint is an experiment only.

Partial and verified source files live under `$TOT_MODELS_DIR/.downloads/`. After interruption, click the same row to resume. An interrupted conversion can reuse the verified files; it needs space for both the downloaded sources and the output. Completed checkpoints appear atomically and need no restart. Only one transfer runs at a time. No text or prompts are sent to Hugging Face.

The catalog's redistribution flag means redistribution is permitted **subject to the upstream terms**, not that the app redistributes anything:

| Model | License and conditions |
|---|---|
| Gemma E2B / E4B, including words | [Apache-2.0](https://ai.google.dev/gemma/docs/gemma_4_license): include license and applicable notices and identify changes. |
| Dream | [Apache-2.0](https://huggingface.co/Dream-org/Dream-v0-Base-7B): same conditions; retain upstream and GGUF provenance. |
| LFM Base trial | [LFM Open License v1.0](https://huggingface.co/LiquidAI/LFM2.5-2.6B-Base/blob/c57bdaed1ef166fe3095dda07f4a5e789ad5321e/LICENSE): keep attribution, license and change notices; commercial use at $10M+ annual revenue requires a separate license. |
| Nano.Imp trial | [Llama 3.2 Community License](https://www.llama.com/llama3_2/license/): retain the agreement and attribution, display “Built with Llama”, comply with acceptable-use and derivative naming terms, and check the 700M-user threshold. |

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

**compare** is the blind taste test. Each nonblank line of `$TOT_HOME/compare.md` is a JSON settings patch, two to four in all, such as `{"temperature":0}` and `{"temperature":0.5}`. It sends the same text with each patch through the configured backend, prints the answers in shuffled order, asks for a pick by number and appends it to `$TOT_HOME/.train-o-thought/compare.jsonl`. For a local GGUF comparison, use a private `TOT_FAST_MANAGED_PORT` rather than a borrowed URL. Saved settings stay unchanged. For the worker of an engine started by `run.sh`, set `TOT_FAST_URL='http://[::1]:8765/v1/completions'`.

**stats** summarizes the event log for the last N hours (default 8,760). Its "per 1000 written ≈" denominator is an estimate: the range of generated document lengths in the window, not a count of edits.

The event log is `$TOT_HOME/.train-o-thought/events.jsonl`: generation, display and feedback rows that share the suggestion id. Generated rows hold the suggestion and context flags, never the prompt or document text. Confidence fields appear only when the worker returns token log-probabilities.

## Configuration

Environment variables are read at startup. Model installations and deletions are visible without restarting.

| Variable | Default | Meaning |
|---|---|---|
| `TOT_HOME` | `~/Documents/Train of Thought` | `prompt.md` (created if missing), `samples/`, `.train-o-thought/` |
| `TOT_SAMPLES` | `$TOT_HOME/samples` | Texts, read recursively; symlinks are skipped |
| `TOT_ENGINE_PORT` | `8765` | App API on IPv4 loopback |
| `TOT_MODELS_DIR` | `models/` in the main checkout | Shared by all worktrees. Registry-managed GGUF and MLX checkpoints, plus local MLX checkpoints |
| `TOT_FAST_MODEL` | `gemma-4-E2B-4bit` | Default completion model id |
| `TOT_FAST_MODEL_DIR` | unset | Explicit local override, not removable through the registry |
| `TOT_FAST_MANAGED_PORT` | the engine port, set by `run.sh` | IPv6 loopback port of the managed worker |
| `TOT_FAST_URL` | `http://127.0.0.1:8081/v1/completions` | Borrowed completion server; literal loopback HTTP only |
| `TOT_FAST_EXECUTABLE` | `engine/fast_worker` | Worker entry point, for fixtures or relocated installs |
| `TOT_FAST_PYTHON` | `engine/.venv/bin/python` | Python used by the managed entry point |
| `TOT_WORDS_PYTHON` | set by `run.sh` | Interpreter for legacy MLX words. Empty disables word tools unless the GGUF is explicitly selected |
| `TOT_WORDS_MODEL` | installed words GGUF, otherwise `words-gemma-4-E2B-4bit` | Override the word-tools model, independent of Tab. Set `words-gemma-4-E2B-4bit` to keep using MLX |
| `TOT_WORDS_SCRIPT` | `engine/words_worker.py` | Words worker script, for relocated installs |
| `TOT_DIFFUSE_PYTHON` | set by `run.sh` | Python that runs the diffusion worker; empty disables `/diffuse` |
| `TOT_DIFFUSE_MODEL_DIR` | unset | Optional local Dream directory override; otherwise use the registry |
| `TOT_DIFFUSE_SCRIPT` | `engine/diffuse_worker.py` | Diffusion worker script, for relocated installs |
| `TOT_DIFFUSE_IDLE_SECS` | `300` | Seconds of no `/diffuse` use before the worker and its 5 GB are released |
| `TOT_MODEL_PREPARE_SCRIPT` | `prepare_model.py` beside the configured diffusion/words script (dev: `engine/`) | Local converter for verified non-MLX snapshots |
| `TOT_MODEL_PYTHON` | configured diffusion/words Python, or `engine/.venv/bin/python` in dev | Interpreter for local conversion |

Add routes through `router(state)`. Snapshot model and text choices before inference; never hold a state lock across worker I/O. The request body limit is 8 MiB.

## Word tools

Install `words-gemma-4-E2B-Q4_K_M` via `POST /models/download` with that `id`. When installed, the engine uses the GGUF automatically unless overridden. The native lane loads on first use, owns its own llama.cpp context and KV separate from Tab, and does not spawn a Python child. The legacy MLX checkpoint is still selectable through `TOT_WORDS_MODEL`.

One request uses the words lane at a time; an overlapping request returns an empty list, as does every request when word tools are disabled. `/alternatives` uses the word and English/German language hints, not the sentence. `/surprise` scores only the last 6,000 scalars, omits the document's first word and any clipped word, and reports byte ranges into the original document.

## Diffusion

Install `dream-v0-base-7b-Q4_K_M` with `POST /models/download`. Each request resolves the installed checkpoint under a registry lease. With no GGUF the engine uses the configured MLX worker, if available. An explicit `TOT_DIFFUSE_MODEL_DIR` selects MLX; an empty `TOT_DIFFUSE_PYTHON` disables both. Installation doesn't load a model. One request holds admission through its last native operation; disconnect cancels between passes. Idle expiry and shutdown drop the context and mapped weights off the async executor.

Model code belongs in `src/inference/`: completion owns Gemma's generate/prefix-cache contract; `rewrite::RewriteModel` resolves, loads and rewrites with frame and cancellation callbacks. Today it is just Dream. Extend this model boundary (not HTTP) for another native diffusion implementation. The router owns admission, leases and transport, not tokenization or sampling.

Dream uses a bidirectional dual cache. Longer selections reveal the first greedy step from nearby context, then all remaining steps and both sampled alternatives use the full 192/96-token window. At most 11 passes per alternative; greedy positions rank by the gap between the top two logits, sampled positions use temperature 0.8 and top-p 0.95 over the best 64 candidates. See [measurements](../docs/research/2026-11-30-dream-hill-climb.md) and [native patch maintenance](native/README.md).
