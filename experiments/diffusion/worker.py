"""Stdio JSON Lines worker, shaped like engine/words_worker.py.

  python worker.py <model_dir> <dream|a2d>
  -> {"ready":true,"model":"..."}
  <- {"op":"infill","text":"The [gap] sat on the mat.","tokens":6,"steps":6}
  -> {"op":"infill","text":"...","generated":"...","ms":...,"trace":[...],...}

Stdout carries only JSON frames. Requests are never logged.
"""

import json
import sys
from contextlib import redirect_stdout

from diffusion import Diffuser, run

MAX_REQUEST = 64 * 1024
MAX_TOKENS = 256


def main():
    with redirect_stdout(sys.stderr):
        d = Diffuser(sys.argv[1], sys.argv[2])
        run(d, {"op": "continue", "text": "Warm up.", "tokens": 4, "trace": False})
    print(json.dumps({"ready": True, "model": d.name}), flush=True)
    while line := sys.stdin.buffer.readline(MAX_REQUEST + 1):
        if len(line) > MAX_REQUEST or not line.endswith(b"\n"):
            break
        try:
            req = json.loads(line)
            if int(req.get("tokens") or 0) > MAX_TOKENS or int(req.get("steps") or 0) > MAX_TOKENS:
                raise ValueError("too many tokens or steps")
            with redirect_stdout(sys.stderr):
                reply = json.dumps(run(d, req), ensure_ascii=False, separators=(",", ":"))
        except Exception as exc:
            print(f"diffusion request failed ({type(exc).__name__})", file=sys.stderr)
            reply = '{"error":"diffusion failed"}'
        print(reply, flush=True)


if __name__ == "__main__":
    main()
