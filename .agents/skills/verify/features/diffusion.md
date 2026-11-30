# Diffusion (rewrite a selected sentence)

Selecting three or more words and pausing 0.7 s shows one small grey `▒` mark above the selection's end. Clicking it, or Tab, dissolves the span into block glyphs; it crystallizes, using the model's real denoising states, into up to three rewrites that fit both sides. Up and Down pick, Enter keeps, Esc restores. `DESIGN.md` under Diffusion has the behaviour, `docs/seam.md` the `/diffuse` route.

## Sub-features

- `pause`: nothing is requested or drawn before 0.7 s of a still selection.
- `mark`: after the pause `diffuse-hint` (glyph `diffuse-hint-glyph`, `▒`, `#5c5c5cff`; Ink on hover) sits at the top right of the selection's first visual line: the last `diffuse-hint-at-<byte>` glyph on the top row (the selection's end when it fits on one line). No `/diffuse` request until a click or Tab, which also works during the pause.
- `mark-leaves`: Shift+arrows, a caret move, typing, Backspace, Esc and the white view remove it; Cmd+C keeps it. After Esc, Tab does not start that selection.
- `dissolve`: `editor` text shows `░▒▓█` in place of the span; `diffuse-list` with `diffuse-alt-N` rows appears.
- `placement`: on wide windows `diffuse-connector` links `diffuse-end` to `diffuse-list` outside the text measure. On narrow windows `choice-space` reserves room below the entire paragraph, including any trailing unselected text. `diffuse-score-N` is present only when the engine supplies a probability (the fixture does).
- `crystallize`: settled words replace glyphs step by step; the first rewrite previews inline. A [continuous texture](sound.md) tracks the remaining mask fraction across all three alternatives, then lands once the animation settles. `TOT_PROOF_SOUND=trace` traces the cues without playing them.
- `pick` / `keep`: Down previews row 1 inline (Ink), Enter writes it as one undo step.
- `escape` / `leave`: Esc restores and does not restart; typing, Shift+arrows or a click leave the mode.
- `download`: a missing Dream checkpoint automatically queues when starting a rewrite. The `diffuse-download-glyph` shows `··· ×` while queued, a percent during transfer, or `↓ 4.7 GB` after cancel/failure. The action resumes only while the original selection stays.
- `unavailable`: if disabled or busy, the mark still shows (the app does not ask first); after the click or Tab the mark goes and nothing else appears.

## How to get to it (user POV)

Drag across a sentence (or Shift+arrows over it), let go and wait for the small mark. Click it or press Tab. Up/Down, Enter or Esc.

## Driving it with look

Preconditions: baseline. `--diffuse-fixture` streams canned states for any span (alternatives "We wandered down to the river.", "We were sitting by the water.", "We walked along the dark river.") and answers `/surprise` with 5% for every word after the first. In 1080x720 the middle sentence of the draft below is bytes 11..40; the drag covers it and ends at 0.5 s, and the mark appears at 1.2 s. `--fake-suggest` turns diffusion off (no engine, no mark), so it cannot drive this feature.

- **Mark:** `.agents/skills/verify/scripts/look diffuse-mark 'Rain fell. We were walking at the river. Then night came.' '[{"t":0.2,"type":"drag","x":293,"y":126,"dx":296,"dur":0.3},{"t":1.4,"type":"move","key":"diffuse-hint"}]' 1.6 --diffuse-fixture`
  Proof: `diffuse-hint` in the tree, no `diffuse-list`, `look.log` has no `tot-diffuse start`; the PNG shows a tiny bright block just after "river.".

- **Mid-crystallize:** `.agents/skills/verify/scripts/look diffuse 'Rain fell. We were walking at the river. Then night came.' '[{"t":0.2,"type":"drag","x":293,"y":126,"dx":296,"dur":0.3},{"t":1.3,"type":"click","key":"diffuse-hint"}]' 2.35 --diffuse-fixture --video`
  Proof: `editor` reads the first rewrite inline, a `diffuse-alt-N` row still holds glyphs; look at `app/proof/work/look/diffuse.png` and the MP4.
- **Keep row 1:** add `{"t":3.5,"type":"key","name":"Down"},{"t":3.8,"type":"key","name":"Enter"}` and use 4.0 as the time (a `{"t":1.3,"type":"key","name":"Tab"}` start works the same as the click). Proof: `draft after` holds "We were sitting by the water.".
- **Download journey:** `cd app && TOT_PROOF_VIDEO=1 cargo run --release --locked --example tot-proof -- installs`; inspect `installs/dream-{queued,queue-cancel,progress,action}.png` and `installs/dream-action.mp4` under the proof directory.
- **Real model:** take the verification model slot and start `engine/run.sh` on a free private port with a temporary `TOT_HOME`, `TOT_WORDS_MODEL=` and `TOT_FAST_MODEL=disabled-for-dream-proof`. Use a `TOT_MODELS_DIR` with Dream installed but no completion model with that id. Drive the same `look` (with the click or Tab) with `TOT_ENGINE_URL` pointing at that port instead of `--diffuse-fixture`, at 4–6 s. Stop your engine and release the lock after the drive. The first selection loads Dream (about 2.5 s, 5 GB). `look.log` has `tot-diffuse start/first-state/first-final/done ms=` lines.

For both-width replay, run `cd app && TOT_CHOICE_VIDEO=1 cargo run --release --locked --example tot-proof -- choices`. Inspect `choices-rewrite-{1080x720,390x720}.png` and the corresponding `-video.mp4` under `TOT_PROOF_DIR`. The replay keeps text above and below the offered sentence and checks margin placement, paragraph fallback, Esc, and keyboard and mouse acceptance.

## Gotchas

- Dream uses about 5 GB on its own. Under the shared one-model limit, do not use the completion smoke as the backend for this drive.
- Spans over 11 tokens get fewer steps than tokens and can read worse; short sentences are the honest demo.
- Coordinates move with `--size`; read the selection from `editor.selection` in the tree.
- A `click` on `diffuse-hint` needs the mark in the tree at that moment (from 1.2 s here); earlier, use Tab.
