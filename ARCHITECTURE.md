# Train of Thought: Architecture

## Shape

```
+-----------------------------+   docs/seam.md    +------------------------------+
| app/  (Rust, Rune)          | ----------------> | engine-rs/  (Rust)           |
| editor, ghost text, white   | <---------------- | 127.0.0.1:8765               |
| view, grammar, sound        |   HTTP, loopback  | prompt, shaping, event log   |
+-----------------------------+                   +------------------------------+
                                                      |                    |
                                          engine/fast_worker      engine/words_worker.py
                                          mlx_lm.server on [::1]  JSON Lines, on demand
                                          completion              alternatives, surprise
```

## Parts

**Editor (`app/`).** Native Mac app in Rust on [Rune](https://github.com/anomalyco/rune), pinned to one `dev` revision. It edits one Markdown file, autosaves it, and draws the suggestion as grey text at the caret. The white view edits the texts, the prompt and all settings. Grammar marks (Harper) and key sounds (CPAL) run inside the app. It never builds prompts and never interprets model ids. [DESIGN.md](DESIGN.md) specifies its behaviour.

**Engine (`engine-rs/`).** `engine/run.sh` execs the Rust service on IPv4 loopback. Rust owns the prompt, model and text selection, response shaping and the JSONL event log. It spawns the completion worker on IPv6 loopback, and the words worker and the diffusion worker (Dream 7B, `/diffuse`) on first use, and reaps them on shutdown. A completion server named by an explicit URL is borrowed: never restarted or stopped.

**Installed app.** The unsigned DMG contains the editor, engine, Python worker sources and lockfile, and uv; never weights. The editor uses bundled uv to sync a private environment under `~/Library/Application Support/Train of Thought/python`, reusing it when its Python and lock fingerprint match. The engine runs from the bundle on a separate loopback port (8766 by default) and shuts down on EOF of its parent pipe. `TOT_APP_SUPPORT_DIR` overrides application support; `TOT_HOME` still controls documents and `TOT_MODELS_DIR` can override the installed models directory. `TOT_ENGINE_URL` opts out of setup and sidecar ownership.

**Completion.** Gemma 4 E2B, the pre-trained base model (not the chat model), converted to MLX 4-bit and served by `mlx_lm.server`. A base model continues text, which is what Tab completion needs. The server's prefix cache means a keystroke costs only the new tokens. One completion model is resident at a time; the white view installs models on request through the engine registry and switches between installed completion models.

**Voice.** No training. The engine renders `prompt.md` with the enabled texts and the draft; each text contributes its chosen share. Word alternatives and surprise use a separate Gemma worker and no voice texts.

## Measured

One Python-era run (2026-11-27, M4 Max 36 GB, 20 cuts of one test text, warm cache): Gemma 4 E2B base 113 ms p50 and 55% first-word match; E4B base 180 ms and 25%; Inkling 2 Mini 2.3 s and 65%. The slow second tier that used Inkling was removed in #18. Measure the current pipeline with `tot-engine bench` ([engine-rs/README.md](engine-rs/README.md#tools)).

## Decisions

- **Models are separate downloads.** The engine embeds the pinned catalog in `engine/models.json`, not the weights. A verified download can either contain ready-to-use MLX files or be transformed by a local preparation step before it becomes visible to any worker.
- **MLX over llama.cpp.** Apple-silicon work lands in MLX first, and `mlx_lm.server` has the token-level prefix cache Tab completion needs.
- **Engine as a sidecar.** Models change weekly; the app should not. The sidecar also lets the bench use the exact production prompt.
- **Python only as model workers.** llama.cpp from Rust was slower than MLX (148 vs 125 ms p50, #22), and PMetal cannot load Gemma 4 E2B yet (#31). [experiments/pmetal/README.md](experiments/pmetal/README.md) lists what must hold before the workers can go.

## Open questions

- Show fewer, better suggestions: gate on the model's own token log-probabilities, which the event log already records as confidence fields. Evidence and build order: [docs/research/2026-11-27-fast-decision-models.md](docs/research/2026-11-27-fast-decision-models.md).
- Retrieve similar passages from the writer's archive instead of fixed texts.
