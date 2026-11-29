"""Stdio adapter for the engine's /diffuse route. Stdout is reserved for JSON frames.

  python diffuse_worker.py <model_dir>
  -> {"ready":true,"model":"..."}
  <- {"op":"rewrite","before":"...","span":"...","after":"..."}
  -> {"alts":3,"tokens":12,"steps":12}, then {"alt":0,"step":1,"state":[...]} per step,
     {"alt":0,"text":"...","keep":true} per alternative, and {"done":true,...} last.
  <- {"op":"cancel"} between two steps stops the request with {"done":true,"cancelled":true}.

Requests are never logged.
"""

import json
import os
import select
import sys
from contextlib import redirect_stdout
from pathlib import Path

from diffusion import Diffuser

MAX_REQUEST = 64 * 1024
OUT = sys.stdout  # frames go here even while model code prints to stderr


class Lines:
    """Line reader on fd 0 that can also be polled without blocking."""

    def __init__(self, fd: int = 0):
        self.fd = fd
        self.buf = b""
        self.eof = False

    def _fill(self, wait: bool) -> None:
        if self.eof or (not wait and not select.select([self.fd], [], [], 0)[0]):
            return
        chunk = os.read(self.fd, 65536)
        self.eof = not chunk
        self.buf += chunk
        if len(self.buf) > MAX_REQUEST and b"\n" not in self.buf:
            raise ValueError("oversized request")

    def next(self, wait: bool = True) -> bytes | None:
        while b"\n" not in self.buf:
            if self.eof:
                return None
            before = len(self.buf)
            self._fill(wait)
            if not wait and len(self.buf) == before:
                return None
        line, self.buf = self.buf.split(b"\n", 1)
        return line


def emit(frame: dict) -> None:
    OUT.write(json.dumps(frame, ensure_ascii=False, separators=(",", ":")) + "\n")
    OUT.flush()


def main():
    path = Path(sys.argv[1]).resolve(strict=True)
    if not (path / "config.json").is_file():
        raise ValueError("diffusion worker requires a local model directory")
    with redirect_stdout(sys.stderr):
        d = Diffuser(str(path), "dream")
        d.rewrite("Warm", " up the", " model.", lambda _: None, alternatives=1)
    emit({"ready": True, "model": d.name})
    lines = Lines()

    def cancelled() -> bool:
        while (line := lines.next(wait=False)) is not None:
            if b'"cancel"' in line:
                return True
        return lines.eof

    while (line := lines.next()) is not None:
        try:
            req = json.loads(line)
            if req.get("op") == "cancel":
                continue
            if req.get("op") != "rewrite" or not all(isinstance(req.get(k), str) for k in ("before", "span", "after")):
                raise ValueError("invalid diffusion request")
            with redirect_stdout(sys.stderr):
                d.rewrite(req["before"], req["span"], req["after"], emit, cancelled)
        except Exception as exc:
            print(f"diffusion request failed ({type(exc).__name__})", file=sys.stderr)
            emit({"done": True, "error": "diffusion failed"})


if __name__ == "__main__":
    main()
