# Agent seal

A file written through `tot`, not a Tab completion or an in-app rewrite, carries the generic Ghost `A`. The editor reads a local provenance sidecar; no agent names or metadata enter the Markdown.

## Drive and inspect

```sh
(cd engine-rs && cargo build --release --locked --features proof-fixtures --target-dir target/proof)
(cd app && cargo build --release --locked && cargo run --release --locked --example tot-proof -- seals)
```

The replay runs the real `tot diffuse --apply` and `tot texts add/update` against an ephemeral authenticated engine, with only the Dream worker faked. It uses no model weights. Set `TOT_SEAL_PROOF_PORT` to a free, assigned port when working on a mission, and `TOT_PROOF_DIR` to the evidence directory. `scripts/check all --replay` runs this too.

- Open `seals/sealed.png`: Ink text with a single 9 px Ghost `A` at the last agent word. `seal-0` opens `seal-list` in `choice-space` below the paragraph. Open `review.png` and `review-narrow.png`: Quiet ground, `seal-meta` with `tot diffuse` and local `HH:MM` (date only for older entries), struck-through old text in `seal-before`, ✓ and ↺. Compare with [variant E](https://claude.ai/artifact/Mef8GeUQk7YAdH1zxMf6Fd).
- `escape` and `toggle` close the row; `take-ownership` drops the sidecar without changing the saved Markdown; `restore` returns the old text and `restore-undo` restores the rewrite in one Cmd+Z.
- `one-word-absorbed` keeps the remaining agent word; `last-word-absorbed` has no seal. `shift` adds a paragraph above and checks the sidecar range and index move. `invalid` swaps bytes externally without changing the length and must show no stale `A`.
- `voice.png` shows `text-seal-0` and the white/off switch. The CLI test first adds the sample, then enables it, then edits it and checks it is off again with its share unchanged.
- Each capture has its input events, saved Markdown, tree and log. `cli-sidecar.json` and `events.jsonl` come from the synthetic fixture; never share the owner’s sidecars or event log.
