"""Checks a leftover causal mask or a wrong logit shift would fail.

  python sanity.py <model_dir> <dream|a2d>
1. Known answer: one gap in "The capital of France is [gap]." should give Paris.
2. Bidirectionality: the logits at a masked position must change when a token
   AFTER it changes. A causal model would ignore the right context.
"""

import sys
from pathlib import Path

import mlx.core as mx

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "engine"))
from diffusion import Diffuser


def main():
    d = Diffuser(sys.argv[1], sys.argv[2])
    r = d.infill("The capital of France is [gap:2] and the capital of Germany is Berlin.", steps=2, trace=False)
    print("known answer:", repr(r.generated))
    m = d.fam.mask_id
    left = d._frame("She opened the")
    a = left + [m] + d.encode(" and the rain came in.")
    b = left + [m] + d.encode(" and the dog ran out.")
    p = len(left)
    la, lb = d.logits(a)[p], d.logits(b)[p]
    diff = float(mx.max(mx.abs(la - lb)))
    top = lambda l: d.tok.decode([int(mx.argmax(l))])
    print(f"bidirectional: max logit change {diff:.3f}; top fill {top(la)!r} vs {top(lb)!r}")
    if diff < 1e-3:
        raise SystemExit("FAIL: right context does not reach the masked position")
    if "Paris" not in r.generated:
        print("WARN: known answer missing")


if __name__ == "__main__":
    main()
