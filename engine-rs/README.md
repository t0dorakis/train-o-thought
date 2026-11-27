# Rust engine: slice A

The Python engine remains the default launcher (`engine/run.sh`). This binary is a separate
Cargo root with no Rune or MLX dependency. It borrows an already running stock
`mlx_lm.server` (tested with 0.32.2) and never starts, restarts or stops it.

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

`GET /health` returns `{"ok":true}` (200) if the worker's health endpoint returns
2xx, otherwise `{"ok":false}` (503). This is worker readiness, not a claim that all
engine routes are implemented. `POST /suggest` has the existing app response
fields; failures return empty suggestion/model and zero ms with a new ID. Blank
successful generations keep the configured model ID. Without a configured Inkling worker,
slow requests give no offer and `/metaphors` returns an empty list. See below for the word routes.

## Optional Inkling worker

Set `TOT_SLOW_MODEL` to a local Inkling MLX directory containing `config.json`.
The first slow or metaphor request starts one `engine/inkling_worker.py` child
and loads the model. It uses the Python from `cd engine && uv sync --locked`
(`engine/.venv/bin/python`), overridable via `TOT_INKLING_PYTHON`. Leave
`TOT_SLOW_MODEL` unset to avoid loading an additional model. With Inkling configured,
slow defaults to Inkling; explicitly setting `TOT_FAST_MODEL=inkling-2-mini-4bit`
also sends fast requests to the same child, with the fast budget and shaping.

The JSON Lines child loads and generates on the same thread and sends untrimmed text and
its generated token count. Rust builds the raw open-turn prompts and strips Inkling's
end marker before shaping. `/metaphors` always uses Inkling, not the tier's model.
Slow suggestions and metaphors share one in-flight slot; if occupied, the next
request returns an empty result. A bad frame, EOF or timeout retires the child;
the next request can start a fresh one. Timeout limits are 120 s for readiness
and 60 s per exchange. This does not change the fast worker's `/health` semantics.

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
  accepted; no proxies, redirects or automatic retries. `TOT_FAST_MODEL` is the
  app-facing ID (default `gemma-4-E2B-4bit`). `TOT_FAST_MODEL_DIR`, if set, must
  resolve to a local directory with `config.json`; otherwise omit `model` upstream
  and use the worker default. Samples and other Python settings are deferred.
- `State::new(config)` builds the shared state and one reusable client;
  `router(state)` mounts the app-facing routes. Add routes through this router;
  snapshot model and voice choices before inference, never holding a state lock
  across worker I/O. The HTTP request body limit is 8 MiB.
- `fast::FastWorker::generate(GenerationRequest { prompt, model, max_tokens, stop })`
  takes a ready-to-send raw prompt and an optional vetted local model path,
  not an app model ID. It returns `Result<GenerationResult, GenerationError>`:
  raw text, finish reason, completion token count and optional request-local
  MLX token logprobs. The first top-N entry's logprob is not necessarily that
  of a sampled token. Use this result for shaping and future measurement, not
  shared mutable metadata. The adapter sends greedy non-streaming completions,
  bounds response size to 256 KiB and applies a 60 s request deadline. One
  inference is admitted at a time, with no queue; overlap falls back empty.
  Health is a separate probe with a 1 s deadline. D owns lifecycle and restart.
- `prompt::base_prompt(samples, text)` takes an already joined sample block (empty
  in A) and a 6,000-scalar document tail with trailing ASCII spaces/tabs removed.
  `suggest.rs` sets the 12-token fast budget, newline stop and one-sentence shaping;
  on a token cap it drops an incomplete final word when a whole word precedes it,
  matching Python's heuristic rather than promising a linguistic parse.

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
