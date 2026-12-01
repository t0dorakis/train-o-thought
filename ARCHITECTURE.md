# Train of Thought: Architecture

## Shape

```
+-----------------------------+   docs/seam.md    +------------------------------+
| app/  (Rust, Rune)          | ----------------> | engine-rs/  (Rust)           |
| editor, ghost text, white   | <---------------- | IPv4 loopback                |
| view, grammar, sound        |   HTTP, loopback  | prompt, shaping, event log   |
+-----------------------------+                   +------------------------------+
                                                     llama.cpp / Metal
                                                 completion, word and Dream lanes
```

## Parts

**Editor (`app/`).** Native Mac app in Rust on [Rune](https://github.com/anomalyco/rune), pinned to one `dev` revision. It edits one Markdown file, autosaves it, and draws the suggestion as grey text at the caret. The white view edits the texts, the prompt and all settings. Grammar marks (Harper) and key sounds (CPAL) run inside the app. It never builds prompts and never interprets model ids. [DESIGN.md](DESIGN.md) specifies its behaviour.

**Engine (`engine-rs/`).** `engine/run.sh` execs the Rust service on IPv4 loopback. Rust owns the prompt, model and text selection, response shaping and the JSONL event log. Native GGUF completion, word tools and Dream rewrites run in independent llama.cpp contexts. A completion server named by an explicit URL is borrowed: never restarted or stopped.

**Installed app.** The ad-hoc signed DMG contains the editor, engine and notices, not weights or an interpreter. The engine binds an ephemeral loopback port and reports it to the editor after binding. It shuts down on EOF of its parent pipe. App-owned HTTP routes require a fresh bearer token; the app publishes the port and token in a private discovery file. The bundled Rust `tot` CLI shares that engine and never starts another one. `TOT_APP_SUPPORT_DIR` overrides application support; `TOT_HOME` still controls documents and `TOT_MODELS_DIR` can override the installed models directory. `TOT_ENGINE_URL` opts out of sidecar ownership.

**Completion.** Gemma 4 E2B is the pre-trained base model, not the chat model. llama.cpp/ggml runs on Metal inside `tot-engine`, reusing KV for the exact common token prefix across edits. One completion model is resident at a time; the white view installs and selects models through the registry.

**Voice.** No training. The engine renders `prompt.md` with the enabled texts and the draft; each text contributes its chosen share. Word alternatives and surprise use a separate Gemma context and no voice texts.

## Measuring

Measure current completion latency and first-word match with `tot-engine bench` ([engine-rs/README.md](engine-rs/README.md#tools)). Compare rewrite measurements with the [native Dream experiments](docs/research/2026-11-30-dream-hill-climb.md).

## Decisions

- **Models are downloaded once per artifact.** The engine embeds the pinned catalog in `engine/models.json`, not the weights. The registry verifies each pinned file and publishes the ready-to-use GGUF directory atomically. The words preset reuses its matching completion file; separate contexts preserve independent completion and word-tool state.
- **Native completion.** [Recon #36](docs/research/2026-11-29-no-python.md) qualified llama.cpp/Metal for E2B Tab; incremental token-prefix reuse was essential.
- **Engine as a sidecar.** Models change weekly; the app should not. The sidecar also lets the bench use the exact production prompt.

## Open questions

- Show fewer, better suggestions: gate on the model's own token log-probabilities, which the event log already records as confidence fields. Evidence and build order: [docs/research/2026-11-27-fast-decision-models.md](docs/research/2026-11-27-fast-decision-models.md).
- Retrieve similar passages from the writer's archive instead of fixed texts.
