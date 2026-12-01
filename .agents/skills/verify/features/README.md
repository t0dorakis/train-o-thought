# Train of Thought verification map

This directory is the maintained source for verifying what the writer sees and hears. Read the index, then use the matching feature file as the recipe. The harness is `look` (see `../SKILL.md`, Drive).

## Baseline preconditions

- Release binaries built at the head under test; `.agents/skills/verify/scripts/doctor 8791` shows no `FAIL`.
- Every drive runs through `look`, which uses a temporary `TOT_HOME` and a default size of 1080x720.
- Pick exactly one engine per drive: `--fake-suggest`, `--context-fixture`, `--diffuse-fixture`, or `TOT_ENGINE_URL` for a private engine from `smoke <port> --hold`. Never the installed app’s sidecar.

## Driving conventions

- Commands run from the repo root and are literal. Change only the name, the draft, the events and the time.
- Target elements by tree key. Words are keyed by byte range (`8:15`); click the centre of that `rect`, since positions change with the window size.
- Shortcuts are `key` events with `"cmd": true`.

## Proof and skip reporting

- Record the command, the `draft after` line, the keys that prove the state, and the PNG you opened.
- A white-view or real-model change is not proved by a `--fake-suggest` run.
- Report a feature you could not reach with the command you tried and the precondition that failed.

## Features

- [Tab completion](./tab-completion.md): the grey suggestion after the caret, Tab, Esc and typing through.
- [Word choice and surprise](./word-choice.md): hover, the click menu of alternatives, and the Cmd+P probability view.
- [Diffusion](./diffusion.md): select a sentence, pause, click the small `▒` mark (or Tab), and it crystallizes into rewrites; Up/Down, Enter, Esc.
- [Grammar](./grammar.md): Cmd+G, dotted marks and the fix menu.
- [Agent seals](./agent-seal.md): review, take ownership, restore or edit away a generic `A` from a `tot` write.
- [White view](./white-view.md): Cmd+I or the dot, the context graph, individual model installs and removal, and switches.
- [Sound](./sound.md): typing and Tab sounds, the on/off switch and the listen file.
- [Installed first launch](./first-launch.md): copy the app from the DMG, open the white view without dependencies or weights, and optionally install a model or exercise Retry.
