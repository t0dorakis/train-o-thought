# Sound

Typing plays quiet pitched clicks, Tab plays Ratchet (a three-tick clack), and the first frame plays Motor. Diffusion and controls use short, rough mechanical cues from the same synth. The Typing sound switch in the white view mutes them all; the editor never waits for audio.

## Sub-features

- `render`: `--render-sound` writes a WAV of a typing script; `--render-cues` writes the indexed cue palette and a diffusion example.
- `switch`: `sound-toggle` in the white sheet (or `sound-0` and `sound-1` in advanced graph mode).
- `no-device`: typing and Tab work without an output device.

## How to get to it (user POV)

- Typing and Tab in the editor; Cmd+I, then `sound off` or `on`.

## Driving it with look

Preconditions: release app built. Headless runs play no sound, so judge sound only from the listen file.

- **Listen file:** `mkdir -p app/proof/work && app/target/release/train-o-thought --render-cues app/proof/work/cues.wav app/proof/work/cues.txt`
  Proof: hand the owner both paths. Motor and Ratchet are first, followed by every new cue at app level (no normalization).
- **Cue order:** run `scripts/check app --replay`. The headless `TOT_PROOF_SOUND=trace` probe logs requested cues without opening audio. Replay checks mute/re-enable, word open/pick/keep, and the [diffusion](diffusion.md) fixture's dissolve, decreasing grain counts, final landing, keep and early restore. Unit tests check bounded duration/peak, distinct envelopes and pitch signatures, and audio cancellation.
- **Switch off:** `.agents/skills/verify/scripts/look sound-off 'A' '[{"t":0.1,"type":"key","name":"i","cmd":true},{"t":0.15,"type":"wheel","x":180,"y":540,"dy":-3000},{"t":0.2,"type":"click","key":"sound-toggle"},{"t":0.35,"type":"click","key":"context-dot"},{"t":0.5,"type":"type","text":" train","every":0.02}]' 0.9 --fake-suggest ''`
  Proof: `draft after: 'A train'`; `scripts/check app --replay` asserts the saved setting.

## Gotchas

- Only the owner can judge how it sounds; report the WAV path, not a verdict.
- `TOT_PROOF_TAB_LATENCY=1 cargo run --release --locked --example tot-proof -- check` (from `app/`) needs a real audio device and plays sound.
