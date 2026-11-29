# Diffusion (rewrite a selected sentence)

Selecting three or more words and pausing 0.7 s dissolves the span into block glyphs; it crystallizes, using the model's real denoising states, into up to three rewrites that fit both sides. Up and Down pick, Enter keeps, Esc restores. `DESIGN.md` under Diffusion has the behaviour, `docs/seam.md` the `/diffuse` route.

## Sub-features

- `pause`: nothing is requested or drawn before 0.7 s of a still selection.
- `dissolve`: `editor` text shows `░▒▓█` in place of the span; `diffuse-list` with `diffuse-alt-N` rows appears.
- `crystallize`: settled words replace glyphs step by step; the first rewrite previews inline.
- `pick` / `keep`: Down previews row 1 inline (Ink), Enter writes it as one undo step.
- `escape` / `leave`: Esc restores and does not restart; typing, Shift+arrows or a click leave the mode.
- `unavailable`: no weights or a busy engine: nothing appears.

## How to get to it (user POV)

Drag across a sentence (or Shift+arrows over it), let go and wait. Up/Down, Enter or Esc.

## Driving it with look

Preconditions: baseline. `--diffuse-fixture` streams canned states for any span (alternatives "We wandered down to the river.", "We were sitting by the water.", "We walked along the dark river."). In 1080x720 the middle sentence of the draft below is bytes 11..40; the drag covers it and ends at 0.5 s. `--fake-suggest` turns diffusion off (no engine), so it cannot drive this feature.

- **Mid-crystallize:** `.agents/skills/verify/scripts/look diffuse 'Rain fell. We were walking at the river. Then night came.' '[{"t":0.2,"type":"drag","x":293,"y":126,"dx":296,"dur":0.3}]' 1.6 --diffuse-fixture --video`
  Proof: `editor` reads the first rewrite inline, a `diffuse-alt-N` row still holds glyphs; look at `app/proof/work/look/diffuse.png` and the MP4.
- **Keep row 1:** add `{"t":2.3,"type":"key","name":"Down"},{"t":2.6,"type":"key","name":"Enter"}` and use 2.8 as the time. Proof: `draft after` holds "We were sitting by the water.".
- **Real model:** start a private engine (`scripts/smoke 8791 --hold`; it takes the model slot), then the same `look` with `TOT_ENGINE_URL=http://127.0.0.1:8791` instead of `--diffuse-fixture`, at 4-6 s. The first selection loads Dream (about 2.5 s, 5 GB). `look.log` has `tot-diffuse start/first-state/first-final/done ms=` lines.

## Gotchas

- Dream adds about 5 GB beside the completion model; the smoke keeps words off, so the two still fit. Do not test against the owner's 8765.
- Spans over about 16 tokens get fewer steps than tokens and read worse; short sentences are the honest demo.
- Coordinates move with `--size`; read the selection from `editor.selection` in the tree.
