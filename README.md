# Train of Thought

A personal writing app for the Mac. It suggests the next words as you type, in your own style. A local model makes every suggestion, and your text never leaves your Mac.

Pause while writing to see a grey inline completion. Tab accepts it and Esc dismisses it. Click a word for other word choices. Cmd+P shows how expected each word was, and Cmd+G toggles grammar marks. Cmd+I or the dot opens the white view: switch your texts on and off, edit them and the prompt, choose the model, and set temperature, length and sound.

## Run it

On Apple silicon, install the pinned Rust toolchain and `uv`. Put local MLX Gemma weights in `models/gemma-4-E2B-4bit/` (or set `TOT_MODELS_DIR` to their parent). The launcher does not download weights.

```sh
(cd engine && uv sync --locked)
(cd engine-rs && cargo build --release --locked)
(cd app && cargo build --release --locked)
engine/run.sh                                    # Rust engine and its MLX workers on loopback
# In another terminal:
app/target/release/train-o-thought notes.md
```

While you work on the UI, run `bacon` in `app/` (install it once with `cargo install --locked bacon`). Each save in `app/src` rebuilds the app and reopens its window within a few seconds.

Ctrl+C in the engine terminal shuts down its workers. Your texts are the `.md` and `.txt` files in `~/Documents/Train of Thought/samples/`. Add them there, create them with `+ text` in the white view, or import a longer document. A text you add from outside starts switched off; switch it on in the white view.

```sh
engine-rs/target/release/tot-engine voice essay.md --name essays
```

## Read next

- [PRODUCT.md](PRODUCT.md): who it is for and what it must do.
- [VISION.md](VISION.md): where it is heading.
- [DESIGN.md](DESIGN.md): how it looks, behaves and sounds.
- [ARCHITECTURE.md](ARCHITECTURE.md): how the parts fit.
- [engine-rs/README.md](engine-rs/README.md): engine configuration, stats and benchmarking.

The repo and binary use the short name `train-o-thought`.
