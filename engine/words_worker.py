"""Stdio adapter for the Rust word routes. Stdout is reserved for JSON frames."""

import json
import math
import sys
from contextlib import redirect_stdout
from pathlib import Path
import threading

from words import Words

MAX_REQUEST = 64 * 1024


def dispatch(words, request):
    match request:
        case {"op": "candidates", "prefix": str(prefix), "suffix": str(suffix), "pool": int(pool)} if 1 <= pool <= 24:
            return {"candidates": [(s, lp) for s, lp in words.candidates(prefix, suffix, pool)
                                   if math.isfinite(lp)]}
        case {"op": "score", "text": str(text)} if len(text) <= 6000:
            return {"tokens": [(s, e, lp) for s, e, lp in words.score(text) if math.isfinite(lp)]}
        case _:
            raise ValueError("invalid words request")


def main():
    path = Path(sys.argv[1]).resolve(strict=True)
    if not (path / "config.json").is_file():
        raise ValueError("words worker requires a local model directory")
    with redirect_stdout(sys.stderr):
        words = Words(str(path), threading.Lock())
    print('{"ready":true}', flush=True)
    while line := sys.stdin.buffer.readline(MAX_REQUEST + 1):
        if len(line) > MAX_REQUEST or not line.endswith(b"\n"):
            break
        try:
            with redirect_stdout(sys.stderr):
                result = dispatch(words, json.loads(line))
            reply = json.dumps(result, allow_nan=False, separators=(",", ":"))
        except Exception as exc:
            # Do not log prompt contents or exception details derived from them.
            print(f"words request failed ({type(exc).__name__})", file=sys.stderr)
            reply = '{"error":"words inference failed"}'
        print(reply, flush=True)


if __name__ == "__main__":
    main()
