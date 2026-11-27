# Train of Thought: Architecture

Status: draft. Most of this is a plan and needs proof. The section "First experiments" lists what we must test before we build.

## Shape

```
+--------------------------+        +------------------------------+
| Editor app (Rust, Rune)  |  text  | Completion engine (local)    |
| - plain Markdown editor  | -----> | - Inkling 2 Mini on MLX      |
| - grey suggestion inline | <----- | - my style examples in the   |
| - Tab to accept          | words  |   prompt                     |
+--------------------------+        +------------------------------+
            |                                     ^
            v                                     |
+--------------------------+        +------------------------------+
| My texts (Markdown files)| -----> | Style memory                 |
| in a folder I choose     |        | - accepted / rejected words  |
+--------------------------+        | - examples of my writing     |
                                    +------------------------------+
```

## Parts

**Editor app.** A native Mac app in Rust, built on [Rune](https://github.com/anomalyco/rune). Rune is a GPU-rendered UI framework from Anomaly, the team behind OpenCode. It is a framework, not a language. It started in October 2026, uses the MIT license, and is pre-release. We pin one `dev` revision and bump it on purpose. Rune has a text editing crate (`rune-edit`) with undo, IME, and a textarea. Every Rune app can also run headless. It can render to PNG, dump its element tree, and replay scripted input. That gives us real end-to-end tests of the editor.

**Completion engine.** A local process that serves [Inkling 2 Mini](https://huggingface.co/thinkingmachines/Inkling-2-Mini) from Thinking Machines. The model was released on 20 November 2026 under Apache 2.0. It is a mixture-of-experts model with 26.4B parameters, and about 3.4B are active per token. Thinking Machines supports Apple silicon with 32 GB or more. On my 36 GB Mac the 4-bit build (16.5 GB) or the 3-bit build (14.1 GB) fits. The larger 4/8-bit build is meant for 48 GB and more.

**Style memory.** A small local store next to my texts. It keeps examples of my writing and a log of accepted and rejected suggestions. The engine uses it to choose which of my own passages go into the prompt.

**My texts.** Plain Markdown files in a folder I choose. No database owns my writing.

## First experiments

Each experiment answers one question. We build the app only after the first two pass.

1. **Speed.** How fast is Inkling 2 Mini on my M4 Max? We measure time to first token and tokens per second for a short continuation with a long prompt. Inkling 2 Mini is a chat model and runs 48 layer passes per token, so this is the biggest risk. If it is too slow, we compare a smaller model as a fallback.
2. **Voice.** Does the model continue my text in my style when we give it raw text instead of a chat prompt? We run a blind test: I judge suggestions with and without my style examples in the prompt.
3. **Ghost text in Rune.** Can Rune show grey suggestion text after the cursor and accept it with Tab? I found no ready-made hook for this yet. Rune has text decorations and marks, so we may build it on those. Unverified.
4. **Learning.** Is a personal fine-tune worth it later? Thinking Machines lists Tinker, Miles, and SkyRL for training. Tinker runs in the cloud and breaks the privacy law in PRODUCT.md. So we start with prompt examples only and revisit training after experiment 2.

## Open questions

- **Model runtime.** The "younger than five months" rule fits Rune and Inkling 2 Mini. The tools that run the model do not fit. MLX, Ollama, and llama.cpp are all older. Does the rule cover the model runtime too?
- **One app or two processes?** We can embed the model in the Rust app or run it as a local server next to it. A separate server is easier to swap and test. Embedding is simpler to ship.
