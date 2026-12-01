# Train of Thought

A personal writing app for the Mac. It suggests the next words as you type, in your own style. A local model makes every suggestion, and your text never leaves your Mac.

Pause while writing to see a grey inline completion. Tab accepts it and Esc dismisses it. Click a word for other word choices. Cmd+P shows how expected each word was, and Cmd+G toggles grammar marks. Cmd+I or the dot opens the white view: switch your texts on and off, edit them and the prompt, choose the model, and set temperature, length and sound.

## Install the DMG

On Apple silicon with macOS 14 Sonoma or later, open the DMG, drag Train of Thought to Applications, then open it once.
If macOS blocks the unsigned app, go to System Settings → Privacy & Security → Open Anyway and confirm.
First launch works offline and does not install any dependencies. No model weights are included. Open the white view (Cmd+I) to download Gemma 4 E2B for Tab, and the separate words model for word choices and Cmd+P, or Dream for selection rewrites. Only model downloads need internet. The app does not read or remove old non-GGUF installs.

Build a local image and SHA-256 receipt with `scripts/release 0.1.0` (use the version in `app/Cargo.toml`). The script prints a draft-only GitHub release command; pass `--draft` to create the draft instead of just printing it. Artifacts go in `dist/`. The site’s download link points to [the latest GitHub release](https://github.com/t0dorakis/train-o-thought/releases/latest); verify that the published release includes both artifacts.

## Use the local CLI

The installed app bundles a Rust CLI named `tot`. Use it from Terminal, Claude Code or Pi to try completions, word tools and rewrites on your own test files, compare prompt variants, or manage voice texts. Open the app for inference. See [CLI setup and workflows](docs/agents.md).

## Run from source

On Apple silicon, install the pinned Rust toolchain, CMake and the Xcode command-line tools (Clang/libclang). No Python or uv is needed for normal development or checks. The launcher does not download weights; install GGUFs in the white view. Install `cargo-deny`, then run `scripts/check all --replay` to exercise the editor and engine without models.

```sh
(cd engine-rs && cargo build --release --locked)
(cd app && cargo build --release --locked)
engine/run.sh                                    # Rust engine on loopback
# In another terminal:
app/target/release/train-o-thought notes.md
```

While you work on the UI, run `bacon` in `app/` (install it once with `cargo install --locked bacon`). Each save in `app/src` rebuilds the app and reopens its window within a few seconds.

Ctrl+C in the engine terminal shuts down its workers. Your texts are the `.md` and `.txt` files in `~/Documents/Train of Thought/samples/`. Add them there, create them with `+ text` in the white view, or import a longer document. A text you add from outside starts switched off; switch it on in the white view.

```sh
engine-rs/target/release/tot-engine voice essay.md --name essays
```

The editor imports Markdown and plain text. For a PDF, export it as text first, or install Poppler for the optional command-line importer.

## Read next

- [PRODUCT.md](PRODUCT.md): who it is for and what it must do.
- [VISION.md](VISION.md): where it is heading.
- [DESIGN.md](DESIGN.md): how it looks, behaves and sounds.
- [ARCHITECTURE.md](ARCHITECTURE.md): how the parts fit.
- [engine-rs/README.md](engine-rs/README.md): engine configuration, stats and benchmarking.
- [docs/research/](docs/research/): dated evidence and archived experiments.

The repo and binary use the short name `train-o-thought`.

## License

Train of Thought is licensed under the [MIT License](LICENSE). The bundle includes the [llama.cpp/ggml MIT notice](engine-rs/native/llama-cpp-sys-2/LLAMA-LICENSE); downloaded checkpoints carry their own licenses and provenance.
