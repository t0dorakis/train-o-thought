# Sound

Typing plays quiet pitched clicks, Tab plays a three-tick clack, and the first frame plays a startup cue. `sound off on` in the white view mutes it. The editor never waits for audio.

## Sub-features

- `render`: `--render-sound` writes a WAV of a typing script.
- `switch`: `sound-toggle` in the white sheet (or `sound-0` and `sound-1` in advanced graph mode).
- `no-device`: typing and Tab work without an output device.

## How to get to it (user POV)

- Typing and Tab in the editor; Cmd+I, then `sound off` or `on`.

## Driving it with look

Preconditions: release app built. Headless runs play no sound, so judge sound only from the listen file.

- **Listen file:** `printf 'A train of\tthought.\n' > app/proof/work/typing.txt && app/target/release/train-o-thought --render-sound app/proof/work/typing.txt app/proof/work/sound.wav`
  Proof: `app/proof/work/sound.wav` exists; hand its path to the owner (`afplay` plays it).
- **Switch off:** `.agents/skills/verify/scripts/look sound-off 'A' '[{"t":0.1,"type":"key","name":"i","cmd":true},{"t":0.15,"type":"wheel","x":180,"y":540,"dy":-3000},{"t":0.2,"type":"click","key":"sound-toggle"},{"t":0.35,"type":"click","key":"context-dot"},{"t":0.5,"type":"type","text":" train","every":0.02}]' 0.9 --fake-suggest ''`
  Proof: `draft after: 'A train'`; `scripts/check app --replay` asserts the saved setting.

## Gotchas

- Only the owner can judge how it sounds; report the WAV path, not a verdict.
- `TOT_PROOF_TAB_LATENCY=1 cargo run --release --locked --example tot-proof -- check` (from `app/`) needs a real audio device and plays sound.
