# White view

Cmd+I or the 8 px dot opens the white settings view: token budget, a graph of text nodes wired into `prompt.md` and the model, a live trial line, and the grammar, sound and surprise switches. The draft stays intact underneath.

## Sub-features

- `open`: `context-view` replaces `editor`; `context-mark` turns black.
- `budget`: `budget-total`, `budget-voice`, `budget-draft`, and `budget-note` when the voice outweighs the draft.
- `texts`: `node-text:<path>` with `text-on-N`, `text-share-N`, `open-text-N`, `delete-text-N`, and `add-text`.
- `model`: `model-N`, `model-progress-N`, `model-cancel-N`, `model-delete-N`, `model-error`, `temperature-N`, `tokens-N`.
- `switches`: `grammar-0/1`, `sound-0/1`, `surprise-0/1`.

## How to get to it (user POV)

- Cmd+I, or click the dot at the top right. The dot or Cmd+I returns to the draft.

## Driving it with look

Preconditions: baseline; the view needs `/settings` and `/context`, so use `--context-fixture` (two stub texts, `ferry.md` and `winter.txt`) or a private real engine.

- **Open:** Cmd+I.
  `.agents/skills/verify/scripts/look white 'Rain falls across the tracks.' '[{"t":0.2,"type":"key","name":"i","cmd":true}]' 1 --context-fixture`
  Proof: `budget-total` reads `18 tokens`, `node-text:ferry.md` and `model-0` present; look at `app/proof/work/look/white.png`.
- **Full journey:** `scripts/check app --replay` drives settings, text edits and restore at both widths; `scripts/snap` renders `white-1080.png` and `white-390.png`.

- **Model install/remove:** `cd app && cargo run --release --locked --example tot-proof -- check` (after a locked release build). The fake registry drives missing → progress → installed, explicit selection, two-press deletion, and failure/retry of a download. The `installs` proof additionally shows automatic E2B progress, `···` for queued Dream, cancellation via `model-cancel-N`, and the inline action after installation. Inspect `app/proof/work/models-{1080x720,390x720}-*.png` and the associated `.tree` and `.json` files.

## Gotchas

- With `--fake-suggest` the view opens but reads `context unavailable` and shows no graph.
- The default `--context-fixture` has fixed counts and deliberately omits `/models`; the model replay enables the full registry fixture. For an actual download, use a private `TOT_MODELS_DIR`, `TOT_HOME` and engine port; do not write to shared models.
- At 390 px the nodes stack in one column; scroll with a `wheel` event before clicking keys below the fold.
