# Diffusion (rewrite a selected sentence)

Select at least three words (at most 300 characters). After a 0.35 s settle, a grainy underline burns left to right for 0.8 s, following the selection across wrapped visual lines. Click the selection or press Tab to start sooner, including during the settle. Otherwise the fuse starts the rewrite on its own. Up/Down pick, Enter keeps, and Esc restores. See `DESIGN.md` and the `/diffuse` route in `docs/seam.md`.

## Sub-features

- `settle`: no fuse or `/diffuse` request while dragging a selection or during the settle. One or two words keep regular selection and word choice.
- `burn`: `diffuse-fuse-0`, `diffuse-fuse-1`, etc. are two-point dithered underlines. A row fills before the next starts. `diffuse-hit-N` covers the selection on that row, including the unburned area.
- `cancel`: any other key (including Cmd+C), an outside mouse-down, a selection change, or leaving the editor cancels the fuse. A changed qualifying span can settle and light its own fuse. Esc from a rewrite restores the original with no re-arm (including Tab) until the selection changes.
- `dissolve` / `crystallize`: `editor` shows block glyphs in place of the span, then progressively settled text; `diffuse-list` shows up to three `diffuse-alt-N` rows. The [sound](sound.md) transitions from fuse to dissolve to a texture following the mask fraction, then lands once the rows settle.
- `placement`: on wide windows `diffuse-connector` links `diffuse-end` to `diffuse-list` outside the measure. On narrow windows `choice-space` reserves room below the entire paragraph, including trailing unselected text. `diffuse-score-N` is present only for alternatives with a probability.
- `pick` / `keep`: Down previews row 1 in Ink; Enter or a row click keeps a settled alternative as one undo step. The fuse and rewrite preview alone never save a change.
- `download`: if Dream is missing, a start queues it. `diffuse-download-glyph` shows `··· ×` while queued, a percent during transfer, or `↓ 4.7 GB` after cancel/failure. Installation resumes the action only while the original selection stays.
- `unavailable`: if the engine is busy or diffusion is disabled, starting removes the fuse and leaves the selection.

## Driving it with look

`--diffuse-fixture` streams canned states and returns surprise probabilities. The drag below selects bytes 11..40 in 1080x720 and releases at 0.5 s. `--fake-suggest` turns diffusion off and cannot drive the fuse. Use `TOT_PROOF_DIR` to retain the captures from these commands:

```sh
look=.agents/skills/verify/scripts/look
draft='Rain fell. We were walking at the river. Then night came.'
select='{"t":0.2,"type":"drag","x":293,"y":126,"dx":296,"dur":0.3}'
"$look" fuse-mid "$draft" "[$select]" 1.2 --diffuse-fixture
"$look" fuse-auto "$draft" "[$select]" 3.9 --diffuse-fixture --video
"$look" fuse-copy "$draft" "[$select,{\"t\":1.3,\"type\":\"key\",\"name\":\"c\",\"cmd\":true}]" 2.2 --diffuse-fixture
```

Compare the checkerboard and left-to-right motion with [variant 5](../../../../design/sketches/rewrite-trigger.html): the app burns at rest without a hover requirement. Mid-burn the selection and text are unchanged and only part of `diffuse-hit-0` is underlined. In the auto video the line fills and the original dissolves; after Copy the selection remains and neither underline nor alternatives appear. Try `{"t":0.7,"type":"click","x":350,"y":126}` or a Tab at the same time for a start before the underline appears.

- **Both widths:** `cd app && TOT_CHOICE_VIDEO=1 cargo run --release --locked --example tot-proof -- choices`. Inspect `choices-rewrite-{1080x720,390x720}.png` and the corresponding `-video.mp4`. The replay checks the wide rail, narrow paragraph fallback, Esc, and keyboard and mouse acceptance.
- **Download journey:** `cd app && TOT_PROOF_VIDEO=1 cargo run --release --locked --example tot-proof -- installs`; inspect `installs/dream-{queued,queue-cancel,progress,action}.png` and `installs/dream-action.mp4`.
- **Real model (only if needed):** take the verification model slot and use a private `engine/run.sh` with a temporary `TOT_HOME`, `TOT_WORDS_MODEL=` and `TOT_FAST_MODEL=disabled-for-dream-proof`. Use a `TOT_MODELS_DIR` with Dream installed but no completion model with that id. Drive the same `look` with `TOT_ENGINE_URL` pointing at that port instead of `--diffuse-fixture`, at 4–6 s. Use `TOT_PROOF_DIFFUSE_TIMING=1` for `tot-diffuse start/first-state/first-final/done` timings. Stop your engine and release the lock after the drive. Dream takes about 5 GB alone; don't use the completion smoke as its backend. Short selections are the honest demo: spans over 11 tokens receive fewer steps than tokens.
