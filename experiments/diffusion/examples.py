"""A few longer runs with full traces, for the README and a future UI mock.

  python examples.py <model_dir> <dream|a2d> <out.json>
"""

import json
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "engine"))
from diffusion import Diffuser, run

EXAMPLES = [
    {"op": "infill", "tokens": 24, "steps": 24,
     "text": "We left the city before sunrise. The road climbed slowly into the hills, [gap] By noon we could see the sea."},
    {"op": "infill", "tokens": 24, "steps": 24,
     "text": "Wir verlie\u00dfen die Stadt vor Sonnenaufgang. Die Stra\u00dfe stieg langsam in die H\u00fcgel hinauf, [gap] Gegen Mittag sahen wir das Meer."},
    {"op": "renoise", "strength": 1.0, "steps": 12,
     "text": "The library closed at six. [[Outside, the street lamps flickered on one by one]], and the last students hurried home."},
    {"op": "renoise", "strength": 0.4, "seed": 7,
     "text": "The library closed at six. [[Outside, the street lamps flickered on one by one]], and the last students hurried home."},
    {"op": "renoise", "strength": 1.0, "steps": 12,
     "text": "Die Bibliothek schloss um sechs. [[Drau\u00dfen gingen die Stra\u00dfenlaternen nacheinander an]], und die letzten Studenten eilten nach Hause."},
    {"op": "continue", "tokens": 24, "steps": 24, "block": 8,
     "text": "The recipe was simple: flour, water, salt and time. First,"},
    {"op": "continue", "tokens": 24, "steps": 24, "block": 8,
     "text": "Das Rezept war einfach: Mehl, Wasser, Salz und Zeit. Zuerst"},
]


def main():
    d = Diffuser(sys.argv[1], sys.argv[2])
    run(d, {"op": "continue", "text": "Warm up.", "tokens": 4, "trace": False})
    out = []
    for ex in EXAMPLES:
        r = run(d, ex)
        out.append({"request": ex, **r})
        print(f"{ex['op']:8} {r['ms']:6} ms  seq={r['seq_len']}  {r['generated']!r}", flush=True)
    with open(sys.argv[3], "w") as f:
        json.dump(out, f, ensure_ascii=False, indent=1)


if __name__ == "__main__":
    main()
