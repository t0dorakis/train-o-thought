# Dream on Metal: where the rewrite time went

> Status 2026-11-30: #43’s native Dream sampler shipped; the table records the tested variants, not current proof commands. The [engine README](../../engine-rs/README.md#diffusion) describes the shipped backend.

M4 Max, 36 GB; one Dream Q4_K_M, SHA-256 `900edb50ef08928066ea10fa49df4db40ae7de0c4d2db6b26b2969f70facccc0`. Issue #42’s `cases.py` and `bench.py`, private engine on 8833, model-slot lock, unchanged input strings including both sides of the ferry selection. Median of five warm HTTP requests per case after one discarded request. Each cell is **first state / first final / end of three alternatives**, milliseconds. Same weights and release build settings throughout. Rows are different runs, not interleaved pairs: power/thermal state affects the full pass substantially. No result cache across requests.

| Change and hypothesis | 2 tokens | 12 tokens | 27 tokens | Decision |
|---|---:|---:|---:|---|
| #42 MLX reference | 542/560/597 | 561/950/1724 | 537/1471/3377 | Reference (direct emitter) |
| #42 native dual-cache reference | 506/532/585 | 499/1074/3302 | 449/1601/7129 | Gate baseline |
| Replay #42 dual-cache binary; establish same-machine control | 432/455/503 | 449/891/2541 | 462/1637/6953 | Keep dual cache; sampled alternatives dominate |
| Cap at 8 steps, greedy logit margin instead of full entropy | 431/453/501 | 436/681/1891 | 440/899/3397 | Reject 8: long greedy result repeats “the” over ten times |
| Restore 16 steps, partition sampled logits to top 64 before nucleus; avoid full-vocab normalization/sort | 465/488/535 | 523/950/1858 | 556/1665/4027 | Keep shortlist and margin. Better long greedy prose; first pass still too slow |
| Enable experimental Metal tensor kernels on M4 | 578/600/648 | 634/1045/1927 | 719/4737/13127 | Revert: especially bad on span passes |
| Disable flash attention, single CPU thread to reduce scheduling | 908/952/1022 | 768/1373/2638 | 599/1965/4887 | Revert both |
| 12 steps, first greedy commit from nearest 48/24 tokens, then restore full 192/96 for all remaining decisions | 141/580/625 | 155/1034/1899 | 191/1492/3120 | Reject on tiny spans: ferry answer became “door painting” |
| Control: 12 steps, full window for every step | 437/459/506 | 499/932/1843 | 551/1353/3069 | Keep full pass on tiny spans; long first state misses gate |
| Combine local first commit only for >2 tokens with full-window sampled alternatives | 432/454/501 | 156/1073/1964 | 195/1514/3155 | Keep window policy; first final at 12 tokens marginal |
| 11 steps with same windows; suppress special-token spellings on decode | 433/455/502 | 159/1044/1867 | 204/1560/3393 | Keep: all three latency criteria pass, no weights or prompt changes |

The early frame commits real tokens; it is not a placeholder or replay from the previous selection. Unlike a pure full-window pass it can prefer local over distant context for that first decision. All later decisions see both complete context windows, with frozen flank K/V across alternatives. The sampler still produces occasional fragments, repeated phrases and duplicate alternatives; speed qualification and a Paris/Berlin contrast are not a blind quality test. The original two-token ferry greedy answer remains “closed door”. Known-answer and frame checks run after the timing loop; raw timings, alternatives and lifecycle captures are attached by path on #43.
