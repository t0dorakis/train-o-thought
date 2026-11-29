# Rust engine

`engine/run.sh` execs the release binary: the app API on `127.0.0.1:8765`, a managed completion worker on IPv6 loopback (same port number), and a words worker and a diffusion worker, each started on first use. Build with `cargo build --release --locked` here and install the Python workers with `(cd ../engine && uv sync --locked)`. First-time setup is in [the project README](../README.md#run-from-source); the HTTP contract is [docs/seam.md](../docs/seam.md). Tests use loopback fixtures and need no model.

## Run on a private port

```sh
TOT_HOME="$(mktemp -d)" TOT_ENGINE_PORT=8798 engine/run.sh    # from the repo root
curl -fsS http://127.0.0.1:8798/health
curl -fsS http://127.0.0.1:8798/suggest -H 'Content-Type: application/json' \
  -d '{"text":"On the other side of the river, we could see","tier":"fast"}'
```

A private `TOT_HOME` keeps the owner's settings, texts and event log untouched. Point an editor at the engine with `TOT_ENGINE_URL`. Ctrl+C or SIGTERM stops the engine and the workers it started.

To borrow a completion server that already runs, set `TOT_FAST_URL='http://[::1]:<port>/v1/completions'`. A borrowed server is never spawned, retried or killed. Setting both `TOT_FAST_URL` and `TOT_FAST_MANAGED_PORT` is an error. Stock `mlx_lm.server` trims the leading space of byte-level BPE completions; the managed `engine/fast_worker` wrapper preserves it.

## Completion worker

- `/health` stays 503 until a synthetic one-token completion succeeds. Startup is capped at 120 s. With no installed default checkpoint, the managed API still starts but waits for a local model selection before spawning a worker.
- One completion model is resident. Selecting another model starts nothing; the first generation with it reaps the old worker, then launches the new one.
- One inference is admitted at a time, with no queue: an overlapping request returns an empty suggestion.
- A dead process, an unhealthy generation loop or an inference timeout replaces the worker, and the request that found it retries once. An HTTP error with a healthy `/health` restarts nothing. Failed startups back off for 1 s.
- Completions are non-streaming, capped at 256 KiB and 60 s. Health is a separate probe with a 1 s deadline.
- The prompt takes the last 6,000 scalars of the draft, with trailing spaces and tabs removed. `suggest.rs` shapes the first nonblank line locally, returns at most one sentence, and on a token cap drops an incomplete final word when a whole word precedes it.

### Trial models

`lfm2.5-2.6b-base-4bit` and `nano-imp-1b-4bit` are marked `trial` when installed and never become the default. Issue #24 has the pinned source revisions and the Nano RoPE translation; convert to MLX affine 4-bit with the locked engine environment and keep source snapshots outside the model menu, for example under `models/.conversion/`.

## Tools

From `engine-rs/`:

```sh
cargo run --release --locked -- voice ~/Downloads/thesis.pdf --name thesis
cargo run --release --locked -- stats --since 24
cargo run --release --locked -- bench --port 8804 essay.md > essay-bench.md
cargo run --release --locked -- compare "The last ferry cast off"
```

**voice** imports Markdown or plain text. PDF is optional: install Poppler for `pdftotext`, or export as plain text and import that instead. It filters page furniture and selects prose from across the source into `samples/<name>/<name>.md`. The budget defaults to 10,000 characters (`--budget`), with up to 5% slack for whole paragraphs. Re-importing a name replaces that text atomically.

**bench** drives `/suggest` on a running engine. Use a private engine and `TOT_HOME`, because its requests write generated rows that are never shown. With no files it uses the bundled ferry fixture. It takes up to 20 fixed cuts per text, primes each cut with the prefix 40 characters shorter, and reports HTTP wall time, engine time and first-word and first-three-word matches. The first unprimed call is reported separately. These are request times, not key-to-ghost latency. Compare models by selecting one through `/settings` and running again with the same files.

**compare** is the blind taste test. Each nonblank line of `$TOT_HOME/compare.md` is a JSON settings patch, two to four in all, such as `{"temperature":0}` and `{"temperature":0.5}`. It sends the same text with each patch straight to the completion server at `TOT_FAST_URL`, prints the answers in shuffled order, asks for a pick by number and appends it to `$TOT_HOME/.train-o-thought/compare.jsonl`. Saved settings stay unchanged. For the worker of an engine started by `run.sh`, set `TOT_FAST_URL='http://[::1]:8765/v1/completions'`.

**stats** summarizes the event log for the last N hours (default 8,760). Its "per 1000 written ≈" denominator is an estimate: the range of generated document lengths in the window, not a count of edits.

The event log is `$TOT_HOME/.train-o-thought/events.jsonl`: generation, display and feedback rows that share the suggestion id. Generated rows hold the suggestion and context flags, never the prompt or document text. Confidence fields appear only when the worker returns token log-probabilities.

## Configuration

Read once at startup; restart to pick up changes, including new model directories.

| Variable | Default | Meaning |
|---|---|---|
| `TOT_HOME` | `~/Documents/Train of Thought` | `prompt.md` (created if missing), `samples/`, `.train-o-thought/` |
| `TOT_SAMPLES` | `$TOT_HOME/samples` | Texts, read recursively; symlinks are skipped |
| `TOT_ENGINE_PORT` | `8765` | App API on IPv4 loopback |
| `TOT_MODELS_DIR` | `models/` in the main checkout | Shared by all worktrees. Each subdirectory with a base MLX `config.json` is a model id |
| `TOT_FAST_MODEL` | `gemma-4-E2B-4bit` | Default completion model id |
| `TOT_FAST_MODEL_DIR` | `$TOT_MODELS_DIR/$TOT_FAST_MODEL` when managed | Local directory of the default model |
| `TOT_FAST_MANAGED_PORT` | the engine port, set by `run.sh` | IPv6 loopback port of the managed worker |
| `TOT_FAST_URL` | `http://127.0.0.1:8081/v1/completions` | Borrowed completion server; literal loopback HTTP only |
| `TOT_FAST_EXECUTABLE` | `engine/fast_worker` | Worker entry point, for fixtures or relocated installs |
| `TOT_FAST_PYTHON` | `engine/.venv/bin/python` | Python used by the managed entry point |
| `TOT_WORDS_PYTHON` | set by `run.sh` | Python that runs the words worker; empty disables word tools |
| `TOT_WORDS_MODEL` | `gemma-4-E2B-4bit` | Word-tools model, independent of the completion model |
| `TOT_WORDS_SCRIPT` | `engine/words_worker.py` | Words worker script, for relocated installs |
| `TOT_DIFFUSE_PYTHON` | set by `run.sh` | Python that runs the diffusion worker; empty disables `/diffuse` |
| `TOT_DIFFUSE_MODEL_DIR` | `$TOT_MODELS_DIR/.diffusion/dream-v0-base-7b-4bit` | Dream weights (MLX 4-bit, about 4 GB on disk, 5 GB resident). Missing weights turn `/diffuse` off; the engine still starts |
| `TOT_DIFFUSE_SCRIPT` | `engine/diffuse_worker.py` | Diffusion worker script, for relocated installs |
| `TOT_DIFFUSE_IDLE_SECS` | `300` | Seconds of no `/diffuse` use before the worker and its 5 GB are released |

Add routes through `router(state)`. Snapshot model and text choices before inference; never hold a state lock across worker I/O. The request body limit is 8 MiB.

## Word tools

The words worker handles only tokenization, token probability and KV caching. One request uses it at a time; an overlapping request returns an empty list, as does every request when word tools are disabled. `/alternatives` uses the word and English/German language hints, not the sentence. `/surprise` scores only the last 6,000 scalars, omits the document's first word and any clipped word, and reports byte ranges into the original document.

## Diffusion

`/diffuse` runs `engine/diffuse_worker.py` (Dream-v0-Base-7B, MLX 4-bit, built by `experiments/diffusion/prepare.py`). The worker starts on the first request, never at engine start, and loads in about 2.5 s from a warm disk. It is reaped after `TOT_DIFFUSE_IDLE_SECS` without use and on shutdown. One rewrite uses it at a time; a second request waits up to 5 s, then gets 503. Headers go out once the worker is free; loading happens inside the stream, and a failed start ends it with an error frame. When the client disconnects, the engine writes `{"op":"cancel"}` to the worker, which stops between steps, so the next selection starts at once. Frames are relayed as typed JSON, capped at 256 KiB each; text is never logged.

The worker computes the full sequence once with the span masked, keeps the keys and values of the context, and then recomputes only the span for each step (Fast-dLLM's dual cache, one block). The first alternative is greedy; the other two sample at temperature 0.8, top-p 0.95.
