# Train of Thought

Train of Thought is a personal writing app for the Mac. It suggests the next words as you type, in your own style. A local model makes every suggestion. Your text never leaves your Mac.

Status: first working version.

Pause while writing to see a grey inline completion. Press Tab to accept it or Esc to dismiss it. Click a word for thesaurus choices, use Cmd+P for the surprise view, or use Cmd+G to toggle grammar checking. Cmd+D opens the debug panel with one completion model selector.

## Run it

On Apple silicon, install the pinned Rust toolchain and `uv`. Put local MLX Gemma weights in `models/gemma-4-E2B-4bit/` (or set `TOT_MODELS_DIR` to their parent). For the slow tier and metaphors, install the VisualInference Inkling 2 Mini MLX 4-bit snapshot in the local Hugging Face cache, or set `TOT_SLOW_MODEL` to its local directory. The launcher does not download weights.

```sh
(cd engine && uv sync --locked)
(cd engine-rs && cargo build --release --locked)
(cd app && cargo build --release --locked)
engine/run.sh                                    # Rust + managed MLX workers on loopback
# In another terminal:
app/target/release/train-o-thought notes.md
```

The editor connects to `127.0.0.1:8765`. Ctrl+C in the engine terminal shuts down its workers. Put a few `.md` or `.txt` files in `~/Documents/Train of Thought/samples/` or import a longer document:

```sh
engine-rs/target/release/tot-engine voice essay.md --name essays
```

See [the engine guide](engine-rs/README.md) for configuration, stats and benchmarking.

## Read next

- [PRODUCT.md](PRODUCT.md): who it is for and what it must do.
- [VISION.md](VISION.md): where it is heading.
- [DESIGN.md](DESIGN.md): how it looks.
- [ARCHITECTURE.md](ARCHITECTURE.md): how it works and what we measured.

## Name

The app is called Train of Thought. The repo and binary use the short form `train-o-thought`. Early research pages still use the old working name, Handschrift.
