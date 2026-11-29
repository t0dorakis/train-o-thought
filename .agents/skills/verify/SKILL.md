---
name: verify
description: Which checks prove a change in this repo, keyed by the paths it touches. Use before committing or pushing, and when asked to verify, prove, snapshot or smoke-test a change.
---

# Verify

Find every row your change touches. Run its checks from the repo root, on the head you will push. Done means every named check ran green on that head and you looked at every image a row told you to look at. Report each command with its result, and name any check you skipped with the reason.

| Changed | Checks |
|---|---|
| Markdown only | none |
| `app/` | `scripts/check app --replay` |
| ...and something the writer sees | + `scripts/snap`, then look at each PNG in `app/proof/work/snap/` against `DESIGN.md` |
| ...and `app/src/sound.rs` | + a listen file |
| `engine-rs/` | `scripts/check engine` |
| ...and prompt, shaping or worker code | + a real-model smoke |
| `engine/` | `(cd engine && uv run --locked python -m unittest discover -s fixtures)` + a real-model smoke |
| `docs/seam.md`, or a route on either side | the `app/` and `engine-rs/` rows + `python3 app/proof/engine_journey.py fake` (models stubbed) |
| `experiments/` | `scripts/check experiments` |
| `deny.toml`, `scripts/` | `scripts/check all --replay` |

`scripts/check` needs `cargo-deny` installed. `--replay`, `scripts/snap` and every headless app run need a Metal device; they open no window and play no sound. All of them write only into the ignored `app/proof/work/`.

`scripts/check` builds only the app's release binary, and only with `--replay`. The journey and the smoke run `engine-rs/target/release/tot-engine`: rebuild it first with `(cd engine-rs && cargo build --release --locked)`, or they test the old engine.

## A new app behaviour

`--replay` proves only the journeys written in `app/proof/check.py`. Give a new behaviour its own `run(...)` case there (the helper is `app/proof/replay.py`): timed input events, the expected draft text, and assertions on element keys from the tree dump. To look at one state by hand:

```sh
mkdir -p app/proof/work && cd app/proof/work
printf 'Rain falls' > look.md
echo '{"events":[{"t":0.1,"type":"type","text":" on the","every":0.02},{"t":0.8,"type":"key","name":"Tab"}]}' > look.json
TOT_HOME="$(mktemp -d)" ../../target/release/train-o-thought look.md --fake-suggest ' river' \
  --script look.json --at 1.2 --tree look.tree --snap look.png --size 1080x720
```

`--fake-suggest` stands in for the engine. Events are `type`, `key` (with `"cmd": true` for shortcuts), `click` (a `key` from the tree, or `x` and `y`), `move` and `drag`. `look.tree` is JSON: `elements`, each with `key`, `text`, `rect`, `color` and `fill`. Add `--video look.mp4 --fps 24 --duration 1.2` when the change moves. A private `TOT_HOME` keeps the owner's settings untouched.

## A listen file

```sh
printf 'A train of\tthought.\n' > app/proof/work/typing.txt
app/target/release/train-o-thought --render-sound app/proof/work/typing.txt app/proof/work/sound.wav
```

A Tab in the script accepts the rest of its line; `DESIGN.md` under Sound has the full format. Hand the owner the WAV path (`afplay` plays it). You rendered it; only the owner can judge it.

## A real-model smoke

Start a private engine as `engine-rs/README.md` shows under "Run on a private port": your own port, a temporary `TOT_HOME`. Wait for `/health` to return 200, then post two or three real sentences to `/suggest` and read the answers: a few words, at most one sentence, correct leading space, plausible as the next words. Only for word code, post to `/alternatives` and `/surprise` as well: the first call loads a second model and takes about 15 s.

The machine has room for one private engine at a time. Agents share that room through a lock: `mkdir ~/dev/_scratch/mephisto/model-slot` before you start a real model, wait while it exists, `rmdir` it after. Stop the engine you started by its process id and confirm the port is free. The engine on 8765 and every process you did not start belong to the owner.
