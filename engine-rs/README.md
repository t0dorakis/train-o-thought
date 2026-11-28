# Rust engine

`engine/run.sh` execs the release binary, with the app API on `127.0.0.1:8765`.
Build with `cargo build --release --locked` here and install the Python inference
adapters with `cd ../engine && uv sync --locked`. The Cargo root has no Rune or MLX
dependency. The launcher starts the managed MLX-LM worker on IPv6 loopback
(same port by default) and enables the lazy words child. Set `TOT_WORDS_PYTHON=` to disable
word tools. An explicit
`TOT_FAST_URL` borrows a base server instead; do not also set `TOT_FAST_MANAGED_PORT`.
See [the project README](../README.md#run-it) for first-time setup.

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
remains available even when the worker is offline. Suggestions use the selected
token budget (12 by default) and return at most one sentence.
`POST /suggest` failures return empty suggestion/model and zero ms with a new ID.
Blank successful generations keep the selected model ID.

`GET /models` lists models and voices along with the current selections. A single
`POST /models` can update `fast` and `voice`; an invalid mixed update
returns 400 with the unchanged selections. Choices take effect on the next
request; an in-flight request keeps its original choices. These legacy voice
controls remain until the editor switches over to the text-node settings.

## Context settings

`GET /settings` lists the selected model, temperature, token budget, prompt
path, and all Markdown/text nodes under `samples/` (recursive, in relative-path
order). New nodes default to on and full share. `POST /settings` can update a
subset of `model`, `temperature` (0 to 1.2), `tokens` (4, 8, 12, 24) and `texts`
(`path` plus `on` and/or `share` in 0.05 to 1). A bad field rejects the whole
update; successful updates are atomically saved in
`$TOT_HOME/.train-o-thought/settings.json` and restored at startup.

`prompt.md` under `TOT_HOME` is created if missing. It's plain Markdown; edit
`{{voice}}` and `{{draft}}` into any positions. The voice contains the enabled
texts, each cut to its share at a word boundary, joined by `\n\n* * *\n\n`. When
there's no voice, an immediately following default separator is omitted. Call
`POST /rescan` after editing it or adding, deleting, or editing a sample.
`POST /context` previews exactly the rendered `/suggest` input and settings.
Its ordered `parts` carry `kind` (`text`, `separator`, `draft`), `text`, `chars`,
`tokens` and (for text nodes) a relative `path`. `/settings` counts each share-cut
text independently, even when off; `/context` counts the joined prompt once and
assigns tokens crossing pieces to the piece where they start. Added specials
count separately towards the total; counts are null without a local tokenizer.

## Optional managed fast worker

After `cd engine && uv sync --locked`, run from `engine-rs/` with `TOT_FAST_URL`
unset and a free IPv6 loopback port (the app-facing IPv4 port can have the same number):

```sh
TOT_ENGINE_PORT=8801 TOT_FAST_MANAGED_PORT=8801 TOT_FAST_MODEL_DIR="$GEMMA_DIR" \
  cargo run --release --locked
```

The engine launches `engine/fast_worker`, a thin wrapper around the locked
`mlx_lm.server` preserving exact leading spaces for byte-level BPE raw
completions. `TOT_FAST_EXECUTABLE` can override the entry point (e.g. for a
fixture); the stock server alone still trims BPE leading spaces.
`TOT_FAST_MODEL_DIR` must point to a local model with `config.json`.
Without a managed port, the default upstream or an explicit `TOT_FAST_URL` is
borrowed: no spawn, retry, or kill. Setting both URL and managed port is an error.

Managed `/health` stays unavailable until a synthetic one-token completion
succeeds. Startup is capped at 120 s. Changing the selection doesn't start a
worker. The first generation using a different model reaps the previous child
before launching the next, so only one completion model is resident. When a
request discovers a dead process,
unhealthy generation loop, or inference timeout, only the admitted request can
replace the worker; if the first generation attempt failed it is retried at most
once after replacement. An HTTP error with healthy `/health` alone does not
trigger a restart. Failed startups or failed replacements that must be retired
back off for 1 s. Overlap returns empty rather than queuing. Ctrl+C or SIGTERM
cancels managed inference and kills and reaps only the owned fast child.

### Trial models

`lfm2.5-2.6b-base-4bit` (LFM2.5-2.6B Base) and `nano-imp-1b-4bit`
(Nano.Imp Creative Writing Heretic 1B) are marked `trial` when installed and do
not change the E2B default. Use the pinned source revisions and Nano RoPE
translation in [the #24 model bake-off](../experiments/models/README.md) and
convert to MLX affine 4-bit using the locked engine environment. Keep source
snapshots outside the immediate model menu, e.g. under `models/.conversion/`.
Model weights are local and never committed. For the real settings/switching
smoke, run `python3 engine-rs/tests/real_settings.py` with the three models in
`models/` and the release binary built. It owns loopback 8850 and holds the shared
model slot for the entire run. The BPE boundary regression needs no weights:
`cd engine && uv run --locked python -m unittest discover -s fixtures -p test_fast_worker.py`.

## Tools

From `engine-rs/`:

```sh
cargo run --release --locked -- voice ~/Downloads/thesis.pdf --name thesis
cargo run --release --locked -- stats --since 24
cargo run --release --locked -- bench --port 8804 essay.md > essay-bench.md
```

Voice import accepts PDF (`pdftotext`, from Poppler), Markdown and plain text. It
filters page furniture and selects prose from across the source into
`$TOT_SAMPLES/<name>/<name>.md` (or `samples/` under `TOT_HOME`). The character
budget defaults to 10,000 (`--budget`), with up to 5% slack for whole paragraphs.
Re-importing the same name replaces that sample atomically.

Bench drives `/suggest` on a running engine. Use an isolated engine and `TOT_HOME`
because the requests create generated rows but are never shown. With no files it
uses the bundled ferry fixture. Compare models by selecting a model via `/models`
(or starting it as the default) and running again with the same files.
It uses up to 20 fixed cuts per text, primes each cut with the prefix 40 characters
shorter, and reports HTTP wall time, engine time, and first-word/first-three-word
matches separately. The first unprimed call is reported separately; for a cold
measurement start a fresh worker before the run (`/health` on managed base
already warms a synthetic one-token completion). These are request times, not
editor key-to-ghost latency.

### Event log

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

## Configuration and wiring

- `Config::from_env()` reads typed settings at startup. `TOT_ENGINE_PORT` defaults to
  8765 on IPv4 loopback; `TOT_FAST_URL` defaults to
  `http://127.0.0.1:8081/v1/completions`. Only literal loopback HTTP endpoints are
  accepted; no proxies or redirects. `TOT_FAST_MODEL` is the
  app-facing ID (default `gemma-4-E2B-4bit`). `TOT_FAST_MODEL_DIR`, if set, must
  resolve to a local directory with `config.json`; otherwise omit `model` upstream
  and use the worker default for that ID. Additional IDs are the immediate
  subdirectories of `TOT_MODELS_DIR` (default: repo `models/`) with a base MLX
  `config.json`, discovered at startup. Restart to discover new model directories.
- For legacy voice clients, `TOT_SAMPLES` defaults to `samples/` under `TOT_HOME` (default:
  `~/Documents/Train of Thought`). `TOT_VOICE` selects `none`, `default` (loose
  `.md`/`.txt` files) or a named directory (read recursively). Without a setting,
  the first non-`none` voice is listed if available, without opting into legacy
  rendering. Setting `TOT_VOICE` or posting `voice` on `/models` opts into legacy
  rendering until the first `/settings` text edit. Unknown startup voices fall
  back to `none`. Legacy samples are re-read, newest first and capped at
  `TOT_SAMPLE_CHARS` Unicode scalars (default 12,000), excluding separators.
  Symlink entries are not read as samples.
- `State::new(config)` builds the shared state and one reusable client;
  `router(state)` mounts the app-facing routes. Add routes through this router;
  snapshot model and voice choices before inference, never holding a state lock
  across worker I/O. The HTTP request body limit is 8 MiB.
- `fast::FastWorker::generate(GenerationRequest { prompt, model, max_tokens, temperature, stop })`
  takes a ready-to-send raw prompt and an optional vetted local model path,
  not an app model ID. It returns `Result<GenerationResult, GenerationError>`:
  raw text, finish reason, completion token count and optional request-local
  MLX token logprobs. The first top-N entry's logprob is not necessarily that
  of a sampled token. Use this result for shaping and measurement, not
  shared mutable metadata. The adapter sends non-streaming completions,
  bounds response size to 256 KiB and applies a 60 s request deadline. One
  inference is admitted at a time, with no queue; overlap falls back empty.
  Health is a separate probe with a 1 s deadline.
- The renderer substitutes a 6,000-scalar draft tail with trailing ASCII
  spaces/tabs removed. `suggest.rs` shapes the first nonblank line locally (a
  worker newline stop could swallow it) and limits output to one sentence. On a token
  cap it drops an incomplete final word when a whole word precedes it, matching
  Python's heuristic rather than promising a linguistic parse.

Tests use loopback fixtures, need no model, and run with `cargo test --locked`.

## Word tools

The launcher sets `TOT_WORDS_PYTHON` to the engine uv environment's Python
executable. Set it yourself when running the binary directly. The Rust engine starts
`engine/words_worker.py` on first use and reuses that child. `TOT_WORDS_MODEL`
selects the independent word model (default `gemma-4-E2B-4bit`) from
`TOT_MODELS_DIR` (default `models/` beside the Cargo root). `TOT_WORDS_SCRIPT`
can override the script for relocated installs. Without the opt-in executable,
the routes return empty lists. Only one request uses this child at a time;
overlapping requests fall back empty rather than queuing. The engine reaps the
words worker after draining HTTP requests on shutdown.

To rehearse the cutover against fake workers, build both release binaries and
run `python3 app/proof/engine_journey.py fake` from the repo root. This runs Rune
with a synthetic draft, starts the actual launcher on private port 8804, and
stores snapshots, trees, video, JSONL and logs under `.mephisto-proof/`.

`/alternatives` uses the selected word and English/German language hints, not
the surrounding sentence as generation context. `/surprise` scores only the last
6,000 Unicode scalars, omits the document's first word and any clipped word,
and reports byte ranges into the original document. The child handles only
tokenization, token probability and KV caching. For the cache/offset fixtures:
`cd engine && uv run --locked python -m unittest discover -s fixtures -p test_words_worker.py`.
