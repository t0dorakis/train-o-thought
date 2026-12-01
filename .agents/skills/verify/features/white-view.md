# White view

Cmd+I or the 8 px dot opens the features-first settings sheet. The dot or Cmd+I returns to the intact draft. The fixed ←, Esc or Cmd+[ goes back one level: graph → sheet, sheet → draft, or a settings-opened file → its source page and scroll position. Open a sample, a new text or `prompt.md` to see the same arrow in black; returning saves the file.

## Sub-features

- `context-view` replaces `editor`; `context-mark` turns black. Look for `back` and `back-glyph` in both themes; neither should appear in the main draft.
- `download-queue`: `transfer-<id>` with `progress-<id>` while active, and `cancel-<id>` to stop or cancel. A shared Words/E2B transfer appears only once.
- `feature-tab`, `feature-words`, `feature-rewrite`: `get-<id>` for a Tab checkpoint, `get-words` or `get-rewrite` for a missing feature. `use-<id>` selects an installed Tab model; `remove-<id>` opens `remove-yes-<id>` / `remove-keep-<id>`.
- `your-voice`: `sample:<path>` with `text-on-N`, `text-share-N`, `open-text-N`, `delete-text-N`; `add-text`, `open-prompt`, `trial-seed`, `trial-text`.
- A `tot`-written sample has `text-seal-N` (`A`) and starts off, including on update. See [Agent seals](./agent-seal.md) for the real CLI replay.
- `fine-tune`: `temperature-N`, `tokens-N`, `grammar-toggle`, `sound-toggle`, `surprise-toggle` (or `get-surprise`), and the default-off `agent-draft-read-toggle`.
- `budget-total`, `budget-voice`, `budget-draft` and `budget-note` below the tuning columns. `show-graph` switches to `context-graph` and back.

## Drive and inspect

- `.agents/skills/verify/scripts/look white 'Rain falls across the tracks.' '[{"t":0.2,"type":"key","name":"i","cmd":true}]' 1 --context-fixture` opens the sheet with two samples and budget `18 / 131,072 tokens`. The lightweight fixture omits `/models`; use the replay for registry interactions.
- `(cd app && cargo build --release --locked && cargo run --release --locked --example tot-proof -- settings)` runs the fake-engine settings proof at 1080×720 and 390×720. Inspect `settings-*.png`, `.tree`, `.json`, and `.md` in the proof directory. The replay covers download progress, first launch, queue cancellation, selection, remove/keep/confirm, missing-model Get, tuning and graph round trip. `scripts/check all --replay` also runs this proof plus the existing graph, file-edit and inline-install journeys.
- `(cd app && cargo run --release --locked --example tot-proof -- navigation)` replays each return by click, Esc and Cmd+[ at both widths. Inspect `navigation/*.png` and the matching script and tree. Check the identical arrow position and its contrasting monochrome ink, the preserved scroll for graph/file returns, saved Markdown, and the restored draft/undo history. The replay asserts the `Back` sound cue and the full replay verifies Esc keeps its existing ghost, rewrite and word-menu actions. Set `TOT_PROOF_VIDEO=1` to capture the whole graph → file → graph → sheet → writing journey as MP4.
- `scripts/snap` renders `snap/white-1080.png` and `snap/white-390.png`. Compare against [variant C](../../../../design/sketches/settings.html) in both scenarios. At 390 px the cards stack; wheel down before clicking controls below the fold.
- For a real download, use a private engine port and temporary `TOT_MODELS_DIR` and `TOT_HOME`; never write to shared model weights.
