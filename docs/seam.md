# The seam between app and engine

The app talks to the engine only over HTTP on loopback: `http://127.0.0.1:8765`, or `TOT_ENGINE_URL`. The app never builds prompts and treats model ids as opaque strings. Change this contract only on purpose, in both sides and this file in the same commit.

## Suggestions

- `POST /suggest` with JSON `{"text": "<document text before the caret>", "tier": "fast"}` returns `{"suggestion": "<text to insert after the caret>", "model": "<id>", "ms": <int>}`. An empty suggestion means "show nothing". A failed generation returns an empty suggestion and model and `"ms": 0`.
- `/suggest` responses also carry `"id"`, a short string unique to that suggestion.
- `POST /displayed` with `{"id": "..."}` returns 204. The app sends it once, when a suggestion's ghost text is first drawn on screen. Suggestions that arrive stale and are never drawn get no `/displayed`.
- `POST /feedback` with JSON `{"id": "...", "outcome": "tab"|"typed"|"escape"|"deviated"|"superseded", "accepted": true|false, "visible_ms": <int>, "suggestion": "...", "tier": "fast", "model": "..."}` returns 204. The app sends it exactly once per displayed suggestion when it leaves the screen. `tab`: Tab accepted it. `typed`: the writer typed it through to the end. `escape`: Esc. `deviated`: an edit or caret move that did not match it. `superseded`: cleared without a writer decision (for example, when the editor loses focus). `accepted` is true exactly for `tab` and `typed`. `visible_ms` is how long it was on screen.
- `GET /health` returns `{"ok": true}` with 200 when the completion worker is ready, otherwise `{"ok": false}` with 503. The app does not call it.

## Context and settings

- `GET /settings` returns `{model, models: [{id, trial}], temperature, tokens, texts: [{path, name, on, share, chars, tokens}], prompt_path}`. Text paths are relative to `samples/`; prompt_path is absolute. Each Markdown or plain-text file under `samples/` is a text node, including files in existing nested voice folders. Text counts describe the share-cut text even if disabled. A text the engine sees for the first time starts off; the app switches on the texts it creates with `+ text`.
- `POST /settings` accepts any subset of `{model, temperature, tokens, texts: [{path, on?, share?}]}`. Temperature is 0–1.2, completion length is one of 4/8/12/24, and share is 0.05–1. All fields are validated before committing; invalid updates return 400 without changes. Response matches GET. The engine persists these settings in `.train-o-thought/settings.json`.
- `POST /rescan` with `{}` rereads `samples/` and `prompt.md` and returns the current settings. Call after creating or saving a context file. The app stores switches, node offsets and the trial line separately in `.train-o-thought/app.json`.
- `POST /texts/delete` with `{"path": "<path relative to samples/>"}` permanently removes one scanned text file (no Trash), forgets its switch and share, and returns the settings view. A path that is not in the last scan returns 404; a body other than `{path}` returns 400.
- `prompt.md` (in `~/Documents/Train of Thought/` by default) starts with `{{voice}}\n\n* * *\n\n{{draft}}`. The engine assembles enabled texts in list order, cuts each to its share at a word boundary, and joins them with the same separator. With no enabled text, the voice and its following separator disappear.
- `POST /context` with `{"text":"<document text before the caret>"}` previews the exact next prompt. It returns the model and generation settings, aggregate counts, and ordered `parts` with `kind` (`text`, `separator`, `draft`), `text`, `chars`, `tokens` and `path` (text parts only). Counts use Unicode scalar values and the selected local tokenizer, or null for unavailable token counts. It also returns `context_window`: the selected model's own context length (`max_position_embeddings` from its `config.json`, top level or under `text_config`), or null when unknown. The engine does not cut the prompt to it. The graph's trial card sends its seed line (default "I hate Terrance Malick.") as `text` to `/suggest` with the current settings; it sends no inline display or feedback events. `/context` counts the joined prompt once: a token crossing two parts belongs to the part where it starts, and added special tokens count only towards the total.

## Word tools

- `POST /alternatives` with `{"before": "<text before the word>", "word": "<the word>", "after": "<text after it>"}` returns `{"alternatives": [{"word": "...", "p": 0.16}, ...], "p_original": 0.02, "model": "...", "ms": 300}`. Up to 8 words, most likely first. Word-based thesaurus: the engine looks only at the word (and the document language), not the sentence. `p` is each alternative's share of probability within the list, between 0 and 1. `p_original` is -1 when the engine has no probability for the original word; the app then shows no index. About 60 to 150 ms in the engine.
- `POST /surprise` with `{"text": "<whole document>"}` returns `{"words": [{"start": 4, "end": 9, "p": 0.0001}, ...], "model": "...", "ms": 80}`. `start` and `end` are UTF-8 byte offsets into the text sent. `p` is how likely the model found that word given everything before it. The first word has no entry.

## Rewrite (diffusion)

- `POST /diffuse` with `{"before": "<text before the span>", "span": "<selected text>", "after": "<text after it>"}` rewrites the span so it fits both sides. The span holds 1 to 300 characters; anything else returns 400. A span over 64 tokens ends the stream with the error frame. The engine keeps a window around the span (the last 3,000 characters before and the first 1,500 after, then 192 tokens before and 96 after in the worker).
- Success is 200 with `Content-Type: application/x-ndjson`, one JSON object per line, in this order:
  - `{"alts": 3, "tokens": 12, "steps": 12}` once: how many alternatives follow, the span length in tokens and the number of denoising steps (one per token, at most 16).
  - `{"alt": 0, "step": 1, "state": [" When", 3, " fell", 2]}` per step: the alternative's current state. Strings are settled text; integers count tokens that are still noise. States cover the span without its leading and trailing whitespace. These lines are optional: a backend without intermediate states sends none, and the app reveals the final text itself.
  - `{"alt": 0, "text": "<replacement>", "keep": true}` per alternative: the exact text that replaces `span`, including its leading and trailing whitespace. `keep` is false for a repeat of an earlier alternative or of the original; the app drops it.
  - `{"done": true, "model": "dream-v0-base-7b-4bit", "ms": 980}` last. A cancelled run ends with `{"done": true, "cancelled": true}` and a failed one with `{"done": true, "error": "diffusion failed"}`.
- `{"available": false, "error": "..."}` with 503 means no diffusion model is installed or configured, or another rewrite held the worker for more than 5 s. The response headers come back before the worker loads, so the app can start its dissolve at once; a worker that fails to start ends the stream with the error frame. In every such case the app shows nothing more.
- Closing the connection cancels the run between two steps. The app closes it when the writer leaves the mode.
- The contract is backend-neutral: alternatives plus optional states. Only the Dream worker exists today; it is English-first.
