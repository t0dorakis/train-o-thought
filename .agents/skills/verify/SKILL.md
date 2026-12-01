---
name: verify
description: "Prove a change to Train of Thought, the Mac writing app: which checks a changed path needs, how to drive the editor headless with Rune --script and --snap, and how to smoke-test the engine with a real model on a private port. Use before committing or pushing, and when asked to verify, prove, snapshot or smoke-test a change."
---

# Verify

The writer touches one surface: the Rune editor window (`app/`). It talks over HTTP to the engine (`engine-rs/`), which runs GGUF completion, word tools and Dream rewrites in process. Every app run here is headless: a scripted input run that writes a tree dump and a PNG, opens no window and plays no sound. `create-verification-skill` and `maintain-verification-skill` target this skill and its `features/` map.

Run everything from the repo root, on the head you will push. Done means every check your rows name ran green on that head, and you looked at every image a row told you to look at. Report each command with its result. Name any check you skipped and why.

## What a change needs

| Changed | Checks |
|---|---|
| Markdown only | none |
| `app/` | `scripts/check app --replay` |
| ...and something the writer sees | + `scripts/snap`, then look at each PNG in `app/proof/work/snap/` against `DESIGN.md`, + drive the matching [feature](features/README.md) |
| ...and `app/src/sound.rs` | + a listen file |
| `engine-rs/` | `scripts/check engine` |
| ...and prompt, shaping or worker code | + a real-model smoke |
| `engine/` launcher | real-model smoke |
| `engine/models.json` or registry transfer/preparation | + download the smallest catalog checkpoint via `/models/download` on a private port and temporary `TOT_MODELS_DIR`, then remove via `/models/delete` |
| `docs/seam.md`, or a route on either side | the `app/` and `engine-rs/` rows + `scripts/engine-journey fake` (models stubbed, ephemeral port by default) |
| `deny.toml`, `scripts/` | `scripts/check all --replay` |
| `.agents/skills/verify/scripts/` | run the changed helper once as this page shows it |

`scripts/check` runs fmt, clippy, tests and `cargo deny` per crate, and stops at the first failure. `scripts/check app --replay-only` builds the app and proof engine and replays without repeating the Rust gates. When `cargo-deny` is missing it stops at the first crate: run `cargo fmt --check`, `cargo clippy --locked --all-targets -- -D warnings` and `cargo test --locked` in each crate it names, then `scripts/check app --replay-only` for `--replay`, and report `cargo deny` as not run.

## Launch

Build both release binaries at the head under test:

```sh
(cd app && cargo build --release --locked)
(cd engine-rs && cargo build --release --locked)
```

With replay enabled, `scripts/check` builds the release app and a separate fixture engine under `engine-rs/target/proof`; it does not rebuild the normal release engine. The journey and the smoke run `engine-rs/target/release/tot-engine`; without a rebuild they test the old engine. Headless app runs need a Metal device. Nothing stays running: each app run exits at its `--at` time.

## Doctor

```sh
.agents/skills/verify/scripts/doctor 8791
```

Read-only. It checks that both binaries are newer than their sources, that the shared `models/` (next to the main checkout's `.git`) holds the default model, that the private port is free on both loopbacks, and who holds the model slot. Run it first, and again after any run that surprised you. A `FAIL` line means rebuild or pick another port before driving.

## Drive

`look` runs the release app once against a scripted input and prints the draft afterwards, every keyed element of the tree and the `tot-event` lines:

```sh
.agents/skills/verify/scripts/look tab 'Rain falls' '[{"t":0.1,"type":"type","text":" on the","every":0.02},{"t":0.8,"type":"key","name":"Tab"}]' 1.2 --fake-suggest ' river'
```

- Arguments: a name, the draft before the run, the events as JSON, and the moment in seconds that the tree and PNG show.
- Engine: `--fake-suggest TEXT` stubs every model answer (and turns diffusion off); `--context-fixture` serves a loopback stub for the white view; `--diffuse-fixture` streams canned `/diffuse` states; `TOT_ENGINE_URL=http://127.0.0.1:<port>` uses a private real engine (`scripts/smoke <port> --hold`). The source default port is refused to prevent accidental tests against a non-private engine.
- Events: `type` (`text`, `every`), `key` (`name`, `"cmd": true` for shortcuts), `click` and `move` (a tree `key`, or `x` and `y`), `drag` (`x`, `y`, `dx`, `dy`, `dur`), `wheel` and `mark`.
- Handles: element keys from the tree (`editor`, `ghost`, `context-dot`, `word-list`, `label-0`). Each word is keyed by its byte range (`8:15`); click the centre of its `rect`.
- Options: `--size 390x720` for the narrow layout, `--video` for an MP4 when the change moves.

`look` gives the app a temporary `TOT_HOME`, so the owner's settings and `draft.md` stay untouched. To make a journey permanent, add a case to `app/proof/checks.rs` (helpers in `app/proof/replay.rs`).

### A listen file

```sh
mkdir -p app/proof/work && printf 'A train of\tthought.\n' > app/proof/work/typing.txt
app/target/release/train-o-thought --render-sound app/proof/work/typing.txt app/proof/work/sound.wav
```

A Tab in the script accepts the rest of its line; `DESIGN.md` under Sound has the format. Hand the owner the WAV path (`afplay` plays it). You rendered it; only the owner can judge it.

### A real-model smoke

```sh
.agents/skills/verify/scripts/smoke 8791
```

It takes the model slot (`~/dev/_scratch/mephisto/model-slot`, waiting while another agent holds it), starts `engine/run.sh` on the port with a temporary `TOT_HOME` and the words lane off, waits for `/health`, posts three sentences to `/suggest`, then stops the engine, frees the slot and checks the port is free. Read every answer: a few words, at most one sentence, correct leading space, plausible as the next words. Add `--hold` after the port to keep the engine up for `look`. It prints its own process id; stop it with `kill -TERM <pid>` (or Ctrl+C) as soon as you are done, since it holds the model slot. Exit 130 after that stop is expected. `/alternatives` and `/surprise` load a second model; the machine has room for one extra model, so test them only on `scripts/engine-journey fake` unless the owner grants a window, or run them separately from Tab with only the words lane loaded.

## Evidence

By default evidence lands in the ignored `app/proof/work/`; `TOT_PROOF_DIR` overrides the Rust proof output and smoke output root: `look/<name>.{md,json,tree,png,log}`, `snap/*.png`, `smoke/{suggest.txt,engine.log}`, `fake/` for the journey. Proof standards:

- Drive the writer's path: keys, clicks and the real engine routes. `--fake-suggest` stands in for the model only.
- Keep the action and the result: the events JSON, the tree after, and the draft file after (the app saves it).
- Open each PNG and compare it with `DESIGN.md`. A passing tree assertion says nothing about how it looks.
- Check side effects: the draft text, `tot-event` feedback lines, and the files the white view writes.

## Cleanup

App runs and `look` exit by themselves and delete their temporary home. `smoke` stops its own engine by process id and frees the slot, also on Ctrl+C. After a crash, stop only a process you started (`kill -TERM <pid>`), `rmdir ~/dev/_scratch/mephisto/model-slot` if you took it, and rerun the doctor. Never stop the installed app’s sidecar or any process you did not start. Cleanup never deletes `app/proof/work/`; that is the evidence.
