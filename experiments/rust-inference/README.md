# Rust inference trial (#22)

Run the Gemma 4 E2B **base** text model in-process through `llama-cpp-2` and its bundled llama.cpp/Metal. This is the same integration pattern as [Hex’s transcribe.cpp binding](https://github.com/anomalyco/hex/blob/dev/Cargo.toml), not the same inference library. It changes neither the app nor the production engine. No Python process is needed by the Rust binary; `replay.py` measures it against the existing MLX server.

## Reproduce on macOS (Apple Silicon)

Install CMake on `PATH`, Xcode Command Line Tools (with Clang/libclang), and the crate's pinned Rust toolchain. From the repository root:

```sh
mkdir -p models .mephisto-proof
curl --fail --location --output .mephisto-proof/gemma.part \
  https://huggingface.co/Xylolabs/gemma-4-E2B-GGUF/resolve/cd2cb8dfded7f36df362ace08049f4c595d5d50d/gemma-4-E2B-Q4_K_M.gguf
printf '%s  %s\n' 6b6c105d4ea4e126578b34d92a29b4d551f4ad5407bc43750f92463355c41a6a .mephisto-proof/gemma.part | shasum -a 256 -c -
mv -n .mephisto-proof/gemma.part models/gemma-4-E2B-Q4_K_M.gguf
chmod a-w models/gemma-4-E2B-Q4_K_M.gguf

(cd experiments/rust-inference && cargo build --release --locked)
python3 experiments/rust-inference/replay.py models/gemma-4-E2B-Q4_K_M.gguf \
  "$HOME/dev/train-o-thought/models/gemma-4-E2B-4bit" .mephisto-proof/replay
```

The replay expects the lead engine on IPv4 loopback `:8765` with a voice enabled and the lead MLX worker on IPv6 loopback `:8765` already running that base model as its default. It does not select models, restart either process, or call `/suggest` (which would log suggestions). It holds the shared TCP slot at `127.0.0.1:8830` and the shared `~/dev/_scratch/mephisto/model-slot` directory; if either is occupied, retry later. It doesn't serve any inference requests. Keep the receipts and GGUF out of Git. The receipts include the voice text.

## What is measured

- **Tab:** production Rust prompt and one-sentence shaping; greedy up to 12 tokens, newline stop, top-2 normalized token logprobs. The replay checks its assembled prompt against `/context`. Warm Rust timings include tokenization, KV rollback to the shared *token* prefix of the active voice and separator, draft prefill, decode and shaping. On the first cut, a second no-cache run on a warmed runtime checks that prefix reuse preserves greedy token IDs and output. Cold model load includes backend initialization and mmap, not a flushed disk cache; context setup and first decode (including first-use work) are separate. RSS is sampled by `ps`, not peak, and does not separately account for Metal allocations; see allocation sizes in `metal.log`.
- **MLX comparison:** 20 fixed growing cuts in the checked-in ferry fixture. The same prompt bytes go to both backends, and the result compares the exact shaped strings (including spaces). MLX timings are loopback request times (not `/suggest`-reported engine time). An immediate repeat measures MLX server-cache hits; the first request at each cut measures successive edits. A second Rust pass retains the shared draft prefix as well as the voice to match the successive-edit workload. Report cached-token and emitted-token counts rather than assuming identical cache depth or equal work per row. Q4_K_M and MLX affine 4-bit are different quantizations of the same base model; disagreement is not in itself a correctness or quality verdict.
- **Words:** cached English thesaurus head + `careful:`, 24 first-token candidates, copied prefix KV, up to three batched extension passes with normalized logprobs. Timings exclude the head prefill and include candidate decoding. Both the first call (which can compile Metal pipelines) and a second call reusing the head are reported. It does not implement production filtering or HTTP packaging. The surprise probe teacher-forces the ferry fixture and emits each target token ID and logprob using the preceding logits. It does not yet map back to UTF-8 spans or aggregate words.

## Gates

```sh
cd experiments/rust-inference
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo deny --config ../../deny.toml --locked check
```
