# Sound

Typing plays quiet pitched clicks; Tab, startup, diffusion and controls have their own cues. Fine-tune defaults to Warm, with Rough available for the original mechanical cues (including Ratchet and Motor). Typing sound mutes both palettes; the editor never waits for audio.

## Sub-features

- `render`: `--render-sound` writes a WAV of a typing script; `--render-cues` writes indexed Rough/Warm cue pairs, fuse-to-dissolve runs and cancelled fuses.
- `switch`: `sound-toggle` in the white sheet (or `sound-0` and `sound-1` in advanced graph mode).
- `palette`: `sound-warm` and `sound-rough` in Fine-tune. Replay checks the default, runtime routing and mute, and reopens the settings to check persistence at both window widths.
- `no-device`: typing and Tab work without an output device.

## How to get to it (user POV)

- Typing and Tab in the editor; Cmd+I, then `sound off` or `on`.

## Driving it with look

Preconditions: release app built. Headless runs play no sound, so judge sound only from the listen file.

- **Listen file:** `mkdir -p app/proof/work && app/target/release/train-o-thought --render-cues app/proof/work/cues.wav app/proof/work/cues.txt`
  Proof: hand the owner both paths. Every strike plays Rough then Warm at app level (no normalization).
- **Cue order:** run `scripts/check app --replay`. The headless `TOT_PROOF_SOUND=trace` probe logs requested cues without opening audio. Replay checks mute/re-enable, word open/pick/keep, and the [diffusion](diffusion.md) fixture's fuse-to-dissolve transition, decreasing mask counts, final landing, keep and early restore. Unit tests check bounded duration/peak, continuity, distinct envelopes and pitch signatures, and audio cancellation.
- **Live rewrite capture:** run the release app directly with Rune `--script --realtime --at … --tree …`, the private native Dream engine, and `TOT_PROOF_SOUND=capture TOT_PROOF_SOUND_WAV=/absolute/path/to/run.wav`. The app writes the same mixer buffers that would be sent to Core Audio, without opening a device. Compare the WAV with the logged mask counts and listen for a continuous texture through landing, or a clean stop on Esc.
- **Switch off:** `.agents/skills/verify/scripts/look sound-off 'A' '[{"t":0.1,"type":"key","name":"i","cmd":true},{"t":0.15,"type":"wheel","x":180,"y":540,"dy":-3000},{"t":0.2,"type":"click","key":"sound-toggle"},{"t":0.35,"type":"click","key":"context-dot"},{"t":0.5,"type":"type","text":" train","every":0.02}]' 0.9 --fake-suggest ''`
  Proof: `draft after: 'A train'`; `scripts/check app --replay` asserts the saved setting.

## Gotchas

- Only the owner can judge how it sounds; report the WAV path, not a verdict.
- `TOT_PROOF_TAB_LATENCY=1 cargo run --release --locked --example tot-proof -- check` (from `app/`) needs a real audio device and plays sound.
