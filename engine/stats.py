"""Suggestion quality from the engine log.

uv run python stats.py [--since HOURS]

Main metric: accepted characters per 1,000 characters written. Secondary: acceptance and dismiss rates
of suggestions that were actually displayed, by tier, model and voice.
"""

import argparse
import json
import time
from collections import Counter, defaultdict

from serve import LOG


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--since", type=float, default=24 * 365, help="hours back")
    a = ap.parse_args()
    cutoff = time.time() - a.since * 3600
    gen, shown, done = {}, set(), {}
    for line in LOG.read_text().splitlines():
        e = json.loads(line)
        if e.get("ts", 0) < cutoff:
            continue
        k, i = e.get("kind"), e.get("id")
        if not i:
            continue  # events from before ids existed
        if k == "generated":
            gen[i] = e
        elif k == "displayed":
            shown.add(i)
        elif k == "feedback":
            done[i] = e
    rows = [(gen[i], done.get(i)) for i in shown if i in gen]
    if not rows:
        print("no displayed suggestions with ids yet")
        return
    by = defaultdict(Counter)
    accepted_chars = 0
    for g, f in rows:
        key = (g["tier"], g["model"], g.get("voice"))
        outcome = (f or {}).get("outcome") or "open"
        by[key][outcome] += 1
        by[key]["displayed"] += 1
        if outcome in ("tab", "typed"):
            accepted_chars += len(g.get("suggestion", ""))
    docs = sorted(g["doc_chars"] for g in gen.values())
    written = max(1, (docs[-1] - docs[0]) if docs else 1)
    print(f"displayed {len(rows)}  accepted chars {accepted_chars}  per 1000 written ≈ {1000 * accepted_chars / written:.0f}")
    for (tier, model, voice), c in sorted(by.items()):
        n = c["displayed"]
        acc = c["tab"] + c["typed"]
        print(f"{tier:5} {model:22} voice={voice:8} n={n:4}  accept {acc / n:5.0%}  esc {c['escape'] / n:5.0%}  "
              f"deviated {c['deviated'] / n:5.0%}  superseded {c['superseded'] / n:5.0%}  open {c['open'] / n:5.0%}")


if __name__ == "__main__":
    main()
