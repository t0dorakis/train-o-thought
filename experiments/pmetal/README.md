# PMetal trial (#31)

**Wait; keep both Python workers.** PMetal 0.7.1 cannot construct the current Gemma 4 E2B model. Both its default architecture-specific GPU path (`infer`) and its shared `DynamicModel` path (`serve` or `PMETAL_DISABLE_NATIVE_BRIDGE=1 infer`) reject `text_config.use_double_wide_mlp: true` before loading weights. This is not a file-format error: the E2B checkpoint has 20 KV-sharing layers with 12,288-wide MLPs (2 × 6,144). Renaming or repacking tensors cannot implement that graph, and turning the flag off would be incorrect. The existing nano-imp MLX checkpoint does load with packed projections; LFM2.5 is rejected because the gated short-convolution hybrid decoder is not implemented.

## Reproduce on Apple Silicon

The trial uses the published PMetal 0.7.1 Rust binary, not a Python binding or a modified runtime. A source build of the two upstream Metal crates needs Xcode's Metal compiler (the CLT alone on the trial Mac did not provide it). The little Cargo crate here only reuses the production shaper and prompt template; it does not pretend to build or link PMetal.

From the repository root, using the lead engine and its already loaded Gemma 4 E2B MLX server as a read-only baseline:

```sh
mkdir -p .mephisto-proof
(
  cd .mephisto-proof
  archive=pmetal-v0.7.1-aarch64-apple-darwin.tar.gz
  release=https://github.com/Epistates/pmetal/releases/download/v0.7.1
  curl --fail --location --remote-name "$release/$archive" &&
  curl --fail --location --remote-name "$release/$archive.sha256" &&
  shasum -a 256 -c "$archive.sha256" &&
  mkdir -p pmetal-release && tar -xf "$archive" -C pmetal-release
)
(cd experiments/pmetal && cargo build --release --locked)
python3 experiments/pmetal/replay.py \
  .mephisto-proof/pmetal-release/pmetal-v0.7.1-aarch64-apple-darwin \
  "$HOME/dev/train-o-thought/models" .mephisto-proof/pmetal-replay \
  --voice-file "$HOME/Documents/Train of Thought/samples/thesis/thesis.md"
```

Use `--voice-file` when the lead has no active voice, rather than switching it; omit the flag to use `/context` for the current voice and verify the assembled prompt. The driver imports #22's model-slot lock, MLX client, settings and percentile calculation and uses the same 20 growing ferry cuts. It explicitly uses #22's newline stop even if the lead's saved settings differ. Each cut gets an immediate exact repeat. Only the first model-matched run is eligible for the agreement counts. The driver runs only one trial server at a time on `127.0.0.1:8860` and stops the child before releasing the lock. Results include raw text and must stay out of Git. The baseline includes HTTP and was taken without the trial server loaded. Server startup is process-to-health, not disk-cache cold; first request and `ps` RSS are separate.

## Word tools and next decision

- PMetal's shared path exposes normalized token logprobs/top-k and echoed prompt scoring; the nano-imp run verifies both APIs (not Gemma word quality or performance).
- The 24-candidate thesaurus stage needs a shared head prefill, a fork into a same-position batch, and up to three extension steps with full-vocabulary normalization. PMetal has `KVCache::repeat_batch` and row logprobs, but Gemma 4 isn't in `DynamicModel::forward_batched`'s continuous-batch dispatch. Test a same-position repeated-KV `forward_with_cache_last` directly after E2B loads; don't infer either correctness or the ~65 ms latency from HTTP requests or nano-imp.
- Surprise still needs teacher-forced token probabilities mapped to UTF-8 spans with production aggregation and tests. Both word tools currently use E2B; neither is ready to migrate based on this trial.
- Reopen when PMetal implements E2B's double-wide layers: first verify packed load, tokenization, greedy output (including leading spaces and edited/cut-off prompts), warmed KV behavior, memory, and word scoring on the current weights. Then prototype a bounded in-process inference lane with explicit model/voice cache invalidation, cancellation and recovery; port the two word policies and run the existing app/HTTP proofs plus local latency/RSS and model-switch tests. Ensure LFM2 support or decide separately whether to retain a worker for that trial model. Do not remove the launcher/worker fallback until all those checks pass.

## Gates

```sh
cd experiments/pmetal
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo deny --config ../../deny.toml --locked check
```
