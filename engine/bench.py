"""Compare suggestion models on the same cuts of a text.

uv run python bench.py [text files...]   (default: fixtures/en-ferry.txt)

For each model it cuts the text at fixed word positions, asks for a fast-tier
suggestion, and records latency and whether the first words match what the
writer actually wrote next. Writes a Markdown report to docs/benchmarks/.
"""

import json
import random
import re
import statistics
import subprocess
import sys
import time
import urllib.request
from pathlib import Path

import serve

ROOT = Path(__file__).resolve().parent.parent
CUTS = 20
PORT = 8083
WORD = re.compile(r"[\w’'-]+")


def words(s: str) -> list[str]:
    return [w.lower() for w in WORD.findall(s)]


def cut_points(text: str, n: int) -> list[int]:
    idx = [m.start() for m in re.finditer(r"(?<=\S) (?=\S)", text)]
    idx = [i for i in idx if i > 800 and i < len(text) - 80]
    rnd = random.Random(7)
    return sorted(rnd.sample(idx, min(n, len(idx))))


def wait(url: str):
    for _ in range(240):
        try:
            urllib.request.urlopen(url, timeout=1)
            return
        except Exception:
            time.sleep(0.5)
    raise RuntimeError("server did not start")


def mlx_lm_model(path: Path):
    proc = subprocess.Popen(
        ["uv", "run", "mlx_lm.server", "--model", str(path), "--host", "127.0.0.1", "--port", str(PORT)],
        stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
    )
    wait(f"http://127.0.0.1:{PORT}/health")
    serve.FAST_URL = f"http://127.0.0.1:{PORT}/v1/completions"
    serve.FAST_MODEL = path.name
    return (lambda text: serve.fast_suggest(text)[0]), proc.terminate


def inkling_model(path: str):
    slow = serve.Slow(path)

    def suggest(text: str) -> str:
        return slow.suggest(text)

    return suggest, lambda: None


def run(name: str, suggest, texts: list[str]) -> dict:
    suggest(texts[0][:2000])  # warm-up
    rows = []
    for text in texts:
        for cut in cut_points(text, CUTS):
            before, after = text[: cut + 1], text[cut + 1 :]
            suggest(before[:-40])  # simulate typing up to here: warm the shared prefix
            t0 = time.perf_counter()
            s = suggest(before)
            ms = (time.perf_counter() - t0) * 1000
            got, want = words(s), words(after)
            rows.append({
                "ms": ms, "suggestion": s, "actual": " ".join(after.split()[:8]),
                "w1": bool(got) and got[:1] == want[:1], "w3": len(got) >= 3 and got[:3] == want[:3],
                "context": " ".join(before.split()[-8:]),
            })
    lat = sorted(r["ms"] for r in rows)
    return {
        "model": name, "n": len(rows),
        "p50": statistics.median(lat), "p90": lat[int(len(lat) * 0.9) - 1],
        "w1": sum(r["w1"] for r in rows) / len(rows), "w3": sum(r["w3"] for r in rows) / len(rows),
        "rows": rows,
    }


def main():
    files = [Path(p) for p in sys.argv[1:]] or [Path(__file__).parent / "fixtures" / "en-ferry.txt"]
    texts = [f.read_text() for f in files]
    ink_path = sorted(Path.home().glob(".cache/huggingface/hub/models--VisualInference--Inkling-2-Mini-MLX-4bit/snapshots/*/"))
    candidates = [
        ("gemma-4-E2B base 4-bit (mlx-lm)", lambda: mlx_lm_model(ROOT / "models" / "gemma-4-E2B-4bit")),
        ("gemma-4-E4B base 4-bit (mlx-lm)", lambda: mlx_lm_model(ROOT / "models" / "gemma-4-E4B-4bit")),
    ]
    if ink_path:
        candidates.append(("inkling-2-mini 4-bit (mlx-vlm, slow tier shape)", lambda: inkling_model(str(ink_path[0]))))
    results = []
    for name, make in candidates:
        suggest, stop = make()
        try:
            results.append(run(name, suggest, texts))
            print(json.dumps({k: v for k, v in results[-1].items() if k != "rows"}), flush=True)
        finally:
            stop()

    out = ROOT / "docs" / "benchmarks" / f"{time.strftime('%Y-%m-%d')}-models.md"
    out.parent.mkdir(parents=True, exist_ok=True)
    lines = [
        f"# Model comparison, {time.strftime('%Y-%m-%d %H:%M')}", "",
        f"Texts: {', '.join(f.name for f in files)}. {CUTS} cuts per text. Machine: M4 Max, 36 GB.",
        "Latency is the engine time for one suggestion with a warm prefix cache.",
        "Match counts how often the first word, or the first three words, equal what was actually written next.", "",
        "| Model | Cuts | Latency p50 | Latency p90 | First word match | First 3 words match |",
        "|---|---|---|---|---|---|",
    ]
    for r in results:
        lines.append(f"| {r['model']} | {r['n']} | {r['p50']:.0f} ms | {r['p90']:.0f} ms | {r['w1']:.0%} | {r['w3']:.0%} |")
    lines += ["", "## Samples", ""]
    for i in range(min(6, len(results[0]["rows"]))):
        lines.append(f"**…{results[0]['rows'][i]['context']}**  ")
        lines.append(f"Actual: {results[0]['rows'][i]['actual']}  ")
        for r in results:
            lines.append(f"{r['model'].split(' (')[0]}: {r['rows'][i]['suggestion']!r}  ")
        lines.append("")
    out.write_text("\n".join(lines))
    print(out)


if __name__ == "__main__":
    main()
