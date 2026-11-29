"""Steps vs latency vs output for the three operations, English and German.

  python bench.py <model_dir> <dream|a2d> <out.jsonl>

Neutral fixed texts only. Every row records seq_len (prompt + span tokens),
because there is no KV cache: each step is one full forward pass over it.
"""

import json
import sys
from pathlib import Path
import time

import mlx.core as mx

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "engine"))
from diffusion import Diffuser, run

CASES = [
    ("infill", "en", "The old lighthouse stood at the edge of the cliff. Every night, [gap] across the dark water, guiding the fishing boats home."),
    ("infill", "de", "Der Zug hielt kurz vor Mitternacht in einem kleinen Bahnhof. [gap], und niemand stieg aus."),
    ("renoise", "en", "The morning market was loud and crowded. [[A woman sold bright red apples from a wooden cart]], while children chased pigeons between the stalls."),
    ("renoise", "de", "Im Herbst f\u00e4rben sich die Bl\u00e4tter im Park. [[Die Kinder sammeln Kastanien und bauen kleine Figuren daraus]], bevor der erste Frost kommt."),
    ("continue", "en", "On the other side of the river, we could see"),
    ("continue", "de", "Am Ende des langen Sommers"),
]
TOKENS = 16
STEPS = [2, 4, 8, 16]


def main():
    model_dir, family, out_path = sys.argv[1:4]
    t0 = time.perf_counter()
    d = Diffuser(model_dir, family)
    load_ms = round((time.perf_counter() - t0) * 1000)
    t1 = time.perf_counter()
    run(d, {"op": "continue", "text": "Warm up.", "tokens": 4, "trace": False})
    warm_ms = round((time.perf_counter() - t1) * 1000)
    fwd = {}
    for n in (16, 32, 64, 128, 256):
        ids = [100] * n
        mx.eval(d.logits(ids))
        t2 = time.perf_counter()
        for _ in range(3):
            mx.eval(d.logits(ids))
        fwd[n] = round((time.perf_counter() - t2) / 3 * 1000, 1)
    print("forward ms by sequence length:", fwd, flush=True)
    rows = []
    with open(out_path, "w") as out:
        out.write(json.dumps({"model": d.name, "load_ms": load_ms, "first_call_ms": warm_ms, "forward_ms_by_len": fwd,
                              "peak_gb": round(mx.get_peak_memory() / 1e9, 2)}) + "\n")
        for op, lang, text in CASES:
            for steps in STEPS:
                for alg in (["entropy", "maskgit_plus"] if steps == TOKENS else ["entropy"]):
                    req = {"op": op, "text": text, "tokens": TOKENS, "steps": steps, "alg": alg}
                    r = run(d, req)
                    row = {"lang": lang, **req, **{k: r[k] for k in ("generated", "ms", "ms_per_step", "seq_len", "tokens", "model")},
                           "trace": r["trace"] if steps == TOKENS and alg == "entropy" else None}
                    rows.append(row)
                    out.write(json.dumps(row, ensure_ascii=False) + "\n")
                    out.flush()
                    print(f"{op:8} {lang} steps={steps:2} {alg:12} {r['ms']:6} ms  {r['generated']!r}", flush=True)
            # one sampled variant to show re-rolls
            for seed in (1, 2):
                req = {"op": op, "text": text, "tokens": TOKENS, "steps": TOKENS, "temperature": 0.8,
                       "top_p": 0.95, "seed": seed, "trace": False}
                r = run(d, req)
                row = {"lang": lang, **req, "generated": r["generated"], "ms": r["ms"], "seq_len": r["seq_len"], "model": r["model"]}
                out.write(json.dumps(row, ensure_ascii=False) + "\n")
                print(f"{op:8} {lang} t=0.8 seed={seed} {r['ms']:6} ms  {r['generated']!r}", flush=True)
        # partial renoise: keep most words, re-roll some
        for strength in (0.25, 0.5):
            for _, lang, text in [c for c in CASES if c[0] == "renoise"]:
                req = {"op": "renoise", "text": text, "strength": strength, "seed": 3}
                r = run(d, req)
                row = {"lang": lang, **req, "generated": r["generated"], "ms": r["ms"], "seq_len": r["seq_len"],
                       "model": r["model"], "trace": r["trace"]}
                out.write(json.dumps(row, ensure_ascii=False) + "\n")
                print(f"renoise  {lang} strength={strength} {r['ms']:6} ms  {r['generated']!r}", flush=True)
        out.write(json.dumps({"peak_gb_end": round(mx.get_peak_memory() / 1e9, 2)}) + "\n")


if __name__ == "__main__":
    main()
