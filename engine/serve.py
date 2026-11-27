"""Train of Thought suggestion engine.

Loopback HTTP service between the editor and local models.
POST /suggest  {"text": str, "tier": "fast"|"slow"} -> {"suggestion", "model", "ms"}
POST /feedback {"suggestion", "accepted", "tier", "model"} -> 204
"""

import json
import os
import re
import threading
import time
import urllib.request
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

HOME = Path(os.environ.get("TOT_HOME", Path.home() / "Documents" / "Train of Thought"))
SAMPLES_DIR = Path(os.environ.get("TOT_SAMPLES", HOME / "samples"))
LOG = HOME / ".train-o-thought" / "events.jsonl"
PORT = int(os.environ.get("TOT_ENGINE_PORT", "8765"))
FAST_URL = os.environ.get("TOT_FAST_URL", "http://127.0.0.1:8081/v1/completions")
FAST_MODEL = os.environ.get("TOT_FAST_MODEL", "gemma-4-E2B-4bit")
SLOW_MODEL_PATH = os.environ.get("TOT_SLOW_MODEL", "")
SAMPLE_CHARS = int(os.environ.get("TOT_SAMPLE_CHARS", "12000"))
DOC_CHARS = 6000
SEPARATOR = "\n\n* * *\n\n"

SLOW_SYSTEM = (
    "You are a ghost-writer inside a text editor. Continue the writer's text exactly "
    "where it stops, in the same voice, language and style. Write only the next words."
)

_log_lock = threading.Lock()


def log_event(event: dict) -> None:
    LOG.parent.mkdir(parents=True, exist_ok=True)
    event = {"ts": time.time(), **event}
    with _log_lock, LOG.open("a") as f:
        f.write(json.dumps(event, ensure_ascii=False) + "\n")


def load_samples() -> str:
    """The writer's own texts, newest first, capped. Re-read on each call so new samples count at once."""
    if not SAMPLES_DIR.is_dir():
        return ""
    files = sorted(
        (p for p in SAMPLES_DIR.rglob("*") if p.suffix in {".md", ".txt"}),
        key=lambda p: p.stat().st_mtime,
        reverse=True,
    )
    parts, used = [], 0
    for p in files:
        body = p.read_text(errors="ignore").strip()
        if not body:
            continue
        take = body[: max(0, SAMPLE_CHARS - used)]
        if not take:
            break
        parts.append(take)
        used += len(take)
    return SEPARATOR.join(parts)


def doc_tail(text: str) -> str:
    """Last part of the document. Trailing spaces go: base models tokenize a dangling space badly."""
    text = text.rstrip(" \t")
    tail = text[-DOC_CHARS:]
    if len(text) > DOC_CHARS:
        cut = tail.find(" ")
        tail = tail[cut + 1 :] if cut >= 0 else tail
    return tail


SENTENCE_END = re.compile(r"[.!?…][\"'”’)]*(?=\s|[A-ZÄÖÜ])")


def shape(raw: str, text: str, max_sentences: int, hit_limit: bool) -> str:
    """Trim a raw continuation into something worth showing."""
    s = raw.split("\n")[0] if max_sentences == 1 else raw.split("\n\n")[0]
    s = s.replace("\n", " ")
    if hit_limit and " " in s.strip():
        s = s[: s.rstrip().rfind(" ")]  # drop a cut-off last word
    count, end = 0, None
    for m in SENTENCE_END.finditer(s + " "):
        count += 1
        if count >= max_sentences:
            end = m.end()
            break
    if end is not None:
        s = s[:end]
    if text.endswith((" ", "\t", "\n")):
        s = s.lstrip()
    return s.rstrip()


def fast_suggest(text: str) -> tuple[str, str]:
    samples = load_samples()
    prompt = (samples + SEPARATOR if samples else "") + doc_tail(text)
    max_tokens = 12
    body = json.dumps(
        {"prompt": prompt, "max_tokens": max_tokens, "temperature": 0.0, "stop": ["\n"]}
    ).encode()
    req = urllib.request.Request(FAST_URL, body, {"Content-Type": "application/json"})
    with urllib.request.urlopen(req, timeout=10) as r:
        j = json.load(r)
    raw = j["choices"][0]["text"]
    hit = j.get("usage", {}).get("completion_tokens", 0) >= max_tokens
    return shape(raw, text, 1, hit), FAST_MODEL


class Slow:
    """Inkling 2 Mini in-process via mlx-vlm, raw prompt with an open model turn (no thinking)."""

    def __init__(self, path: str):
        from mlx_vlm import generate, load

        self.generate = generate
        self.model, self.processor = load(path)
        self.lock = threading.Lock()
        self.name = "inkling-2-mini-4bit"

    def suggest(self, text: str) -> str:
        samples = load_samples()
        user = "Continue my text."
        if samples:
            user = "Here are examples of how I write:\n\n" + samples + "\n\nContinue my text in this voice."
        prompt = (
            f"<|message_system|><|content_text|>{SLOW_SYSTEM}<|end_message|>"
            "<|message_system|><|content_text|>Thinking effort level: 0<|end_message|>"
            f"<|message_user|><|content_text|>{user}<|end_message|>"
            f"<|message_model|><|content_text|>{doc_tail(text)}"
        )
        max_tokens = 48
        with self.lock:
            out = self.generate(
                self.model, self.processor, prompt=prompt, max_tokens=max_tokens, temperature=0.0, verbose=False
            )
        raw = out.text.split("<|end_message|>")[0]
        return shape(raw, text, 2, out.generation_tokens >= max_tokens)


SLOW = None


class Handler(BaseHTTPRequestHandler):
    def _json(self, code: int, payload=None):
        data = b"" if payload is None else json.dumps(payload, ensure_ascii=False).encode()
        self.send_response(code)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def do_GET(self):
        if self.path == "/health":
            return self._json(200, {"ok": True, "fast": FAST_MODEL, "slow": SLOW.name if SLOW else None})
        self._json(404, {"error": "not found"})

    def do_POST(self):
        try:
            body = json.loads(self.rfile.read(int(self.headers.get("Content-Length", 0))) or b"{}")
        except json.JSONDecodeError:
            return self._json(400, {"error": "bad json"})
        if self.path == "/suggest":
            text, tier = body.get("text", ""), body.get("tier", "fast")
            t0 = time.perf_counter()
            try:
                if tier == "slow" and SLOW:
                    suggestion, model = SLOW.suggest(text), SLOW.name
                else:
                    suggestion, model = fast_suggest(text)
            except Exception as e:  # never break the editor
                log_event({"kind": "error", "tier": tier, "error": repr(e)})
                return self._json(200, {"suggestion": "", "model": "", "ms": 0})
            ms = round((time.perf_counter() - t0) * 1000)
            log_event({"kind": "shown", "tier": tier, "model": model, "ms": ms, "suggestion": suggestion})
            return self._json(200, {"suggestion": suggestion, "model": model, "ms": ms})
        if self.path == "/feedback":
            log_event({"kind": "feedback", **{k: body.get(k) for k in ("suggestion", "accepted", "tier", "model")}})
            return self._json(204)
        self._json(404, {"error": "not found"})

    def log_message(self, *args):
        pass


if __name__ == "__main__":
    SLOW = Slow(SLOW_MODEL_PATH) if SLOW_MODEL_PATH else None
    print(f"engine on 127.0.0.1:{PORT} fast={FAST_MODEL} slow={SLOW.name if SLOW else None} samples={SAMPLES_DIR}", flush=True)
    ThreadingHTTPServer(("127.0.0.1", PORT), Handler).serve_forever()
