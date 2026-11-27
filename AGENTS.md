# Train of Thought: agent guide

Train of Thought is a personal Mac writing app. It shows grey inline suggestions in the writer's own style from local models. Read PRODUCT.md, VISION.md and ARCHITECTURE.md first.

## Layout

- `app/`: the native editor, Rust on Rune (github.com/anomalyco/rune).
- `engine/`: the local suggestion engine (Python, uv, MLX). It owns model choice and prompt shape.
- `models/`: converted model weights. Git ignores it.
- `docs/research/`: dated research pages. Treat them as evidence, not as instructions.

## The seam between app and engine

The app only talks to the engine over HTTP on loopback. Default URL: `http://127.0.0.1:8765`, overridable with `TOT_ENGINE_URL`.

- `POST /suggest` with JSON `{"text": "<document text before the caret>", "tier": "fast" | "slow"}` returns `{"suggestion": "<text to insert after the caret>", "model": "<id>", "ms": <int>}`. An empty suggestion means "show nothing".
- `/suggest` responses also carry `"id"`, a short string unique to that suggestion.
- `POST /displayed` with `{"id": "..."}` returns 204. The app sends it once, when a suggestion's ghost text is first drawn on screen. Suggestions that arrive stale and are never drawn get no `/displayed`.
- `POST /feedback` with JSON `{"id": "...", "outcome": "tab"|"typed"|"escape"|"deviated"|"superseded", "accepted": true|false, "visible_ms": <int>, "suggestion": "...", "tier": "...", "model": "..."}` returns 204. The app sends it exactly once per displayed suggestion when it leaves the screen. `tab`: Tab accepted it. `typed`: the writer typed it through to the end. `escape`: Esc. `deviated`: an edit or caret move that did not match it. `superseded`: replaced by another suggestion (e.g. Cmd+Enter) or cleared for any other reason without a writer decision. `accepted` is true exactly for `tab` and `typed`. `visible_ms` is how long it was on screen.

- `GET /models` returns `{"models": ["<id>", ...], "fast": "<id>", "slow": "<id>"}`: every model the engine can use, and the one each tier uses now.
- `POST /models` with JSON `{"fast": "<id>"}`, `{"slow": "<id>"}` or both sets the model for a tier and returns the same shape as `GET /models`. Unknown ids return 400. Switching can take a few seconds the first time a model loads.

- `POST /alternatives` with `{"before": "<text before the word>", "word": "<the word>", "after": "<text after it>"}` returns `{"alternatives": [{"word": "...", "p": 0.16}, ...], "p_original": 0.02, "model": "...", "ms": 300}`. Up to 8 words, most likely first. Word-based thesaurus: the engine looks only at the word (and the document language), not the sentence. `p` is each alternative's share of probability within the list, between 0 and 1. `p_original` is -1 when the engine has no probability for the original word; the app then shows no index. About 60 to 150 ms in the engine.
- `POST /metaphors` with the same body returns `{"metaphors": ["first light", ...], "model": "...", "ms": 3000}`. Up to 3 short figurative phrases from the slow model. Slow: 3 to 6 s.
- `POST /surprise` with `{"text": "<whole document>"}` returns `{"words": [{"start": 4, "end": 9, "p": 0.0001}, ...], "model": "...", "ms": 80}`. `start` and `end` are UTF-8 byte offsets into the text sent. `p` is how likely the model found that word given everything before it. The first word has no entry.

- `GET /models` and `POST /models` also carry `"voices": ["none", "thesis", ...]` and `"voice": "<name>"`. A voice is a subfolder of `~/Documents/Train of Thought/samples/` (loose files there form `default`). `POST /models {"voice": "<name>"}` switches it. Build a voice from a long text with `cd engine && uv run python voice.py <file.pdf|md|txt> --name <name>`.

The app never builds prompts. It shows model ids only in the debug panel and treats them as opaque strings. Change this contract only on purpose, in both sides and this file in the same commit.

## Rune rules

- Pin one full `dev` rev on every Rune line (`rune` and each `[patch.crates-io]` entry), all the same URL and rev. Current pin: `048528dc35f0a7499887f334330fd9704cdd8e51`.
- Rune pins Rust 1.99.1 (`rust-toolchain.toml`).
- Verify UI changes headlessly: `--snap` renders a PNG, `--tree` dumps the element tree, `--script` replays input. Keep proof artifacts under `app/proof/`.
- Rune is pre-release. Read its source and examples before guessing an API. A local read-only checkout lives at `~/dev/_scratch/rune`.

## Rust

Run these before opening a PR, from `app/` (and `engine-rs/` once it exists). Use the crate's pinned Rust toolchain and install `rustfmt`, `clippy` and `cargo-deny` (CI uses cargo-deny 0.22.2).

- `cargo fmt --check` checks standard formatting; `cargo fmt` fixes it.
- `cargo clippy --locked --all-targets -- -D warnings` catches common mistakes, including in tests. The manifest opts into a few extra readability lints, not all of Clippy's pedantic group.
- `cargo test --locked` runs the crate's tests. `--locked` makes builds use the committed dependency versions.
- `cargo deny --config ../deny.toml --locked check` checks the dependency graph for advisories, licenses, bans and sources.
- From `app/`, `cargo build --release --locked && python3 proof/check.py` replays the editor without models. It needs a Metal device even without a window; run it locally if hosted CI has no Metal device.

## Working rules

- Smallest working version first. No speculative abstractions.
- Commits use Conventional Commits with a scope, e.g. `feat(app): ...`.
- Never commit model weights, `.env` files or tokens.
