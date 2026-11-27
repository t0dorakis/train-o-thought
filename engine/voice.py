"""Turn a long text (PDF, Markdown, plain text) into a compact voice sample for the engine.

uv run python voice.py ~/Downloads/thesis.pdf --name thesis [--budget 10000]

Writes ~/Documents/Train of Thought/samples/<name>/<name>.md: the writer's best running prose,
cleaned of page furniture, spread across the whole text, within a character budget.
The engine reads only this file, so the context stays small and its prefix cache stays warm.
"""

import argparse
import re
import subprocess
from pathlib import Path

from serve import SAMPLES_DIR

END_MARKERS = ("Quellenverzeichnis", "Literaturverzeichnis", "Bibliography", "References", "Eidesstattliche", "Eidestattliche")


def extract(path: Path) -> str:
    if path.suffix.lower() == ".pdf":
        return subprocess.run(["pdftotext", "-nopgbrk", str(path), "-"], capture_output=True, text=True, check=True).stdout
    return path.read_text(errors="ignore")


def paragraphs(raw: str) -> list[str]:
    for m in END_MARKERS:  # drop references and declarations at the end
        i = raw.rfind("\n" + m)
        if i > len(raw) * 0.6:
            raw = raw[:i]
    raw = re.sub(r"(\w)-\n(\w)", r"\1\2", raw)  # rejoin hyphenated line breaks
    out = []
    for block in re.split(r"\n\s*\n", raw):
        lines = [l.strip() for l in block.splitlines() if l.strip()]
        if not lines:
            continue
        text = " ".join(lines)
        text = re.sub(r"(?<=[A-Za-zäöüß.,;:])\s?\d{1,2}(?=[\s.,;:])", "", text)  # footnote numbers
        text = re.sub(r"\s+", " ", text).strip()
        words = text.split()
        if len(words) < 40:  # captions, headings, page numbers, short labels
            continue
        if sum(w[:1].isdigit() for w in words) > len(words) * 0.1 or "http" in text:
            continue
        if not re.search(r"[.!?]$", text) or not text[:1].isupper():
            continue  # unfinished, or starts mid-sentence after a page break
        out.append(text)
    return out


def select(paras: list[str], budget: int) -> list[str]:
    """Spread picks across the whole text, preferring longer paragraphs, until the budget is used."""
    if sum(map(len, paras)) <= budget:
        return paras
    n = max(1, len(paras))
    buckets = 8
    chosen, used = set(), 0
    ranked = sorted(range(n), key=lambda i: (-(len(paras[i]) > 400), i * buckets // n, -len(paras[i])))
    # round-robin over the buckets so every part of the text is represented
    by_bucket = {b: [i for i in ranked if i * buckets // n == b] for b in range(buckets)}
    while used < budget and any(by_bucket.values()):
        for b in range(buckets):
            if by_bucket[b] and used < budget:
                i = by_bucket[b].pop(0)
                if used + len(paras[i]) <= budget * 1.05:
                    chosen.add(i)
                    used += len(paras[i])
    return [paras[i] for i in sorted(chosen)]


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("source", type=Path)
    ap.add_argument("--name", required=True)
    ap.add_argument("--budget", type=int, default=10000, help="characters, about 4 per token")
    a = ap.parse_args()
    paras = paragraphs(extract(a.source.expanduser()))
    picked = select(paras, a.budget)
    dest = SAMPLES_DIR / a.name / f"{a.name}.md"
    dest.parent.mkdir(parents=True, exist_ok=True)
    dest.write_text("\n\n".join(picked) + "\n")
    total = sum(map(len, paras))
    print(f"{len(paras)} prose paragraphs ({total} chars) -> {len(picked)} kept ({sum(map(len, picked))} chars) in {dest}")


if __name__ == "__main__":
    main()
