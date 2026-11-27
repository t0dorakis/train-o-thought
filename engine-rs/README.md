# Rust engine

The Python engine remains the default launcher (`engine/run.sh`). This binary is a separate
Cargo root with no Rune or MLX dependency. It can borrow a stock `mlx_lm.server`
(tested with 0.32.2) or launch and manage its own.

## Run on a private port

With an MLX environment already installed and a local model directory:

```sh
# Terminal 1: stock worker, with its default model and warm prefix cache.
mlx_lm.server --host ::1 --port 8798 --model "$GEMMA_DIR" --prompt-cache-size 4

# Terminal 2, in engine-rs/: both listeners use port 8798, on different loopback addresses.
TOT_ENGINE_PORT=8798 TOT_FAST_URL='http://[::1]:8798/v1/completions' cargo run --release --locked
curl -fsS http://127.0.0.1:8798/health
curl -fsS http://127.0.0.1:8798/suggest -H 'Content-Type: application/json' \
  -d '{"text":"On the other side of the river, we could see","tier":"fast"}'
# Point the editor at http://127.0.0.1:8798 with TOT_ENGINE_URL.
```

`GET /health` returns the full `/models` state plus `"ok":true` (200) if the base
worker is ready and its health endpoint returns 2xx, otherwise `"ok":false` (503).
The model menu
remains available even when the worker is offline. Both tiers can select any
advertised model and keep separate budgets (12/48 tokens, one/two sentences).
`POST /suggest` failures return empty suggestion/model and zero ms with a new ID.
Blank successful generations keep the selected model ID.

`GET /models` lists models and voices along with the current selections. A single
`POST /models` can update `fast`, `slow`, and `voice`; an invalid mixed update
returns 400 with the unchanged selections. Choices take effect on the next
request; an in-flight request keeps its original choices.

## Optional managed fast worker

After `cd engine && uv sync --locked`, run from `engine-rs/` with `TOT_FAST_URL`
unset and a free IPv6 loopback port (the app-facing IPv4 port can have the same number):

```sh
TOT_ENGINE_PORT=8801 TOT_FAST_MANAGED_PORT=8801 TOT_FAST_MODEL_DIR="$GEMMA_DIR" \
  cargo run --release --locked
```

The engine launches `engine/.venv/bin/mlx_lm.server` directly; set
`TOT_FAST_EXECUTABLE` to an absolute path to that entry point for a relocated uv
environment. `TOT_FAST_MODEL_DIR` must point to a local model with `config.json`.
Without a managed port, the default upstream or an explicit `TOT_FAST_URL` is
borrowed: no spawn, retry, or kill. Setting both URL and managed port is an error.

Managed `/health` stays unavailable until a synthetic one-token completion
succeeds. Startup is capped at 120 s. When a request discovers a dead process,
unhealthy generation loop, or inference timeout, only the admitted request can
replace the worker; if the first generation attempt failed it is retried at most
once after replacement. An HTTP error with healthy `/health` alone does not
trigger a restart. Failed startups or failed replacements that must be retired
back off for 1 s. Overlap returns empty rather than queuing. Ctrl+C or SIGTERM
cancels managed inference and kills and reaps only the owned fast child.

## Optional Inkling worker

Set `TOT_SLOW_MODEL` to a local Inkling MLX directory containing `config.json`.
If set, Inkling is advertised and is the default for the slow tier. Otherwise
both tiers default to the configured base model. The first request selecting
Inkling (in either tier) or asking for metaphors starts one `engine/inkling_worker.py`
child. It uses the Python from `cd engine && uv sync --locked`
(`engine/.venv/bin/python`), overridable via `TOT_INKLING_PYTHON`.

Rust builds the raw open-turn prompts and strips Inkling's end marker before
shaping. `/metaphors` always uses Inkling, regardless of tier selection, and
returns an empty list if disabled. The child loads and generates on the same
thread; concurrent requests return empty rather than queue. A bad frame, EOF or
timeout retires the child so the next request can start a fresh one. Limits are
120 s for readiness and 60 s per exchange. `/health` probes only the base worker.

## Measurement

The engine appends generation, display, and feedback events to
`$TOT_HOME/.train-o-thought/events.jsonl` (`TOT_HOME` defaults to
`~/Documents/Train of Thought`). Rows share the suggestion ID; the editor, not the
engine, decides when a suggestion was displayed. Generated rows contain the
suggestion and context flags, not the prompt or document text. Confidence fields
are present only when token log probabilities are available.

From `engine-rs/`, run `cargo run --release --locked -- stats --since 24` to
summarize the last 24 hours (default: 8,760 hours). The denominator for “per 1000
written ≈” is an **estimate**: the range of generated document lengths in the
window, with a minimum of one character. It is not a count of edits.

## Wiring for B–F

- `Config::from_env()` reads typed settings at startup. `TOT_ENGINE_PORT` defaults to
  8765 on IPv4 loopback; `TOT_FAST_URL` defaults to
  `http://127.0.0.1:8081/v1/completions`. Only literal loopback HTTP endpoints are
  accepted; no proxies or redirects. `TOT_FAST_MODEL` is the
  app-facing ID (default `gemma-4-E2B-4bit`). `TOT_FAST_MODEL_DIR`, if set, must
  resolve to a local directory with `config.json`; otherwise omit `model` upstream
  and use the worker default for that ID. Additional IDs are the immediate
  subdirectories of `TOT_MODELS_DIR` (default: repo `models/`) with `config.json`,
  discovered at startup. Restart to discover new model directories.
- `TOT_SAMPLES` defaults to `samples/` under `TOT_HOME` (default:
  `~/Documents/Train of Thought`). `TOT_VOICE` selects `none`, `default` (loose
  `.md`/`.txt` files) or a named directory (read recursively). Without a setting,
  the first non-`none` voice is used if available; an unknown startup voice falls
  back to `none`. Voice listings and sample content are read on request. Samples
  are newest first and capped at `TOT_SAMPLE_CHARS` Unicode scalars (default
  12,000), excluding separators. Symlink entries are not read as samples.
- `State::new(config)` builds the shared state and one reusable client;
  `router(state)` mounts the app-facing routes. Add routes through this router;
  snapshot model and voice choices before inference, never holding a state lock
  across worker I/O. The HTTP request body limit is 8 MiB.
- `fast::FastWorker::generate(GenerationRequest { prompt, model, max_tokens, stop })`
  takes a ready-to-send raw prompt and an optional vetted local model path,
  not an app model ID. It returns `Result<GenerationResult, GenerationError>`:
  raw text, finish reason, completion token count and optional request-local
  MLX token logprobs. The first top-N entry's logprob is not necessarily that
  of a sampled token. Use this result for shaping and measurement, not
  shared mutable metadata. The adapter sends greedy non-streaming completions,
  bounds response size to 256 KiB and applies a 60 s request deadline. One
  inference is admitted at a time, with no queue; overlap falls back empty.
  Health is a separate probe with a 1 s deadline.
- `prompt::base_prompt(samples, text)` joins the sample block with a 6,000-scalar
  document tail with trailing ASCII spaces/tabs removed. `suggest.rs` sets the
  tier-specific stop (`\n` for fast, `\n\n` for slow) and sentence limit. On a token
  cap it drops an incomplete final word when a whole word precedes it, matching
  Python's heuristic rather than promising a linguistic parse.

Tests use loopback fixtures, need no model, and run with `cargo test --locked`.

## Word tools

Set `TOT_WORDS_PYTHON` to the engine uv environment's Python executable
(e.g. `../engine/.venv/bin/python` from `engine-rs/`). The Rust engine starts
`engine/words_worker.py` on first use and reuses that child. `TOT_WORDS_MODEL`
selects the independent word model (default `gemma-4-E2B-4bit`) from
`TOT_MODELS_DIR` (default `models/` beside the Cargo root). `TOT_WORDS_SCRIPT`
can override the script for relocated installs. Without the opt-in executable,
the routes return empty lists. Only one request uses this child at a time;
overlapping requests fall back empty rather than queuing. Ctrl+C stops it.

`/alternatives` uses the selected word and English/German language hints, not
the surrounding sentence as generation context. `/surprise` scores only the last
6,000 Unicode scalars, omits the document's first word and any clipped word,
and reports byte ranges into the original document. The child handles only
tokenization, token probability and KV caching. For the cache/offset fixtures:
`cd engine && uv run --locked python -m unittest discover -s fixtures -p test_words_worker.py`.
