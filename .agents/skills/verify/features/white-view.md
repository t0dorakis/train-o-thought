# White view

Cmd+I or the 8 px dot opens the white settings view: token budget, a graph of text nodes wired into `prompt.md` and the model, a live trial line, and the grammar, sound and surprise switches. The draft stays intact underneath.

## Sub-features

- `open`: `context-view` replaces `editor`; `context-mark` turns black.
- `budget`: `budget-total`, `budget-voice`, `budget-draft`, and `budget-note` when the voice outweighs the draft.
- `texts`: `node-text:<path>` with `text-on-N`, `text-share-N`, `open-text-N`, `delete-text-N`, and `add-text`.
- `model`: `model-N`, `temperature-N`, `tokens-N`.
- `switches`: `grammar-0/1`, `sound-0/1`, `surprise-0/1`.

## How to get to it (user POV)

- Cmd+I, or click the dot at the top right. The dot or Cmd+I returns to the draft.

## Driving it with look

Preconditions: baseline; the view needs `/settings` and `/context`, so use `--context-fixture` (two stub texts, `ferry.md` and `winter.txt`) or a private real engine.

- **Open:** Cmd+I.
  `.agents/skills/verify/scripts/look white 'Rain falls across the tracks.' '[{"t":0.2,"type":"key","name":"i","cmd":true}]' 1 --context-fixture`
  Proof: `budget-total` reads `18 tokens`, `node-text:ferry.md` and `model-0` present; look at `app/proof/work/look/white.png`.
- **Full journey:** `scripts/check app --replay` drives settings, text edits and restore at both widths; `scripts/snap` renders `white-1080.png` and `white-390.png`.

## Gotchas

- With `--fake-suggest` the view opens but reads `context unavailable` and shows no graph.
- The fixture prints fixed counts; real token counts need a private engine.
- At 390 px the nodes stack in one column; scroll with a `wheel` event before clicking keys below the fold.
