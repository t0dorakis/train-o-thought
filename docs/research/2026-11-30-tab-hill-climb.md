# Native Tab: verify several guesses in one decode

On M4 Max, the native E2B went from **155/161 ms to 62/77 ms** (HTTP p50/p95) on the growing ferry cuts. This is a copying-friendly workload: the ferry passage appears in the public stand-in voice. The eight unrelated literary cuts, where lookup rarely helps, went from 143 to 137 ms median, not a 2.5× speedup. No prompt, checkpoint, quantization, generation limit, HTTP contract or native dependency changed.

## Method

Use #40's `input.json`, `cases.json` and `quality-drafts.json`: same 10,493-character stand-in voice, template and 20 byte-checked prompts; `/suggest`, 12 tokens, temperature zero. Time from before HTTP to receipt of decoded JSON. First request includes model load (filesystem cache not flushed). Then prime with a different draft and drive **all 20** growing cuts, 20 exact repeats and #40's five alternating edits × 4. Median and nearest-rank p95; no parallel benchmarks. Private home and port 8835, shared model-slot lock; only one extra E2B loaded. Words measured separately with #41's isolated EN/DE and 6k-character inputs, 20 warm requests each.

| Tab change (cumulative unless reverted) | Hypothesis | Cold¹ | Growing p50/p95 | Repeat p50 | Edits p50 | Decision |
|---|---|---:|---:|---:|---:|---|
| Original | Reproduce #40 (149/156 growing) | 2766 | 155/161 | 107 | 112 | Control |
| Accelerate exponentiation + reduction, max-shifted | Reduce full-vocabulary confidence cost without assuming softcapped logits | 2232 | 152/160 | 105 | 106 | Keep |
| Four-token suffix lookup in rendered prompt | Append proposals to last prefill batch; read greedy predictions causally, rewind and decode normally on first miss | 1544 | 63/78 | 28 | 105 | Keep |
| Vector top-two + 512-row prefill | Reduce host scans and cold submission overhead | 1487 | 62/77 | 26 | 104 | Keep |
| Last 8 successful greedy suffixes as additional proposals | Revisiting edits can reuse guesses even when the prompt does not echo itself | 2656 | 62/77 | 26 | 28 | Keep; retest cold |
| 1024-row prefill | Further reduce cold overhead | 1509 | 63/77 | 26 | 28 | Revert; no consistent gain, larger reservation |
| Restore 512 | Confirm candidate | 1898 | 64/79 | 29 | 29 | Retest after rebase |
| Rebased on #46, three independent engine starts | Check load variance and parity | 1528, 1521, 1520 | 62/77 each² | 26 | 28 | Keep |

¹ Single load per run, not a disk-cold SLA. Substantial run-to-run load variance on the shared machine. ² Rounded; exact growing p95s 76.8, 76.5, 77.0 ms.

| Words change | Hypothesis | EN p50 | DE p50 | Surprise p50 | Decision |
|---|---|---:|---:|---:|---|
| Original | Reproduce isolated #41 | 79 | 144 | 920 | Control |
| Shared vector argmax | Avoid scalar scan of 262k logits for each candidate fork | 65 | 114 | 934 | Keep for alternatives; no change to scorer |
| 512-row batch + force flash attention | Accelerate long score prefills | 65 | 114 | 928 | Revert; no stretch win |

The DE 110 ms and surprise 750 ms stretch targets were not met. No two-model contention claim: that test requires two resident contexts and was outside the one-extra-model budget.

## Correctness and limits

A proposal is never an answer: every emitted ID still comes from the target row, including after a changed middle or a colliding suffix. Sampling and recurrent/hybrid models bypass lookahead. Revision changes drop the short history; confidence uses the target's untempered logits. Rewinding on a miss discards all later speculative KV. Model unload drops both KV and history.

All 69 measured suggestions (including eight held-out Austen, Carroll, Doyle and Dickens cuts) matched the original byte-for-byte on the rebased candidate. This is evidence for the pinned E2B on those inputs, not bitwise logit equivalence for all Metal batch shapes or a quality claim about other checkpoints. Raw inputs, wall times, blind pairs and Rune proof accompany #45.
