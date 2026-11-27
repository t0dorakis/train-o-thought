"""Train of Thought suggestion engine.

Loopback HTTP service between the editor and local models.
POST /suggest  {"text": str, "tier": "fast"|"slow"} -> {"suggestion", "model", "ms"}
POST /feedback {"suggestion", "accepted", "tier", "model"} -> 204
GET  /models   -> {"models": [ids], "fast": id, "slow": id}
POST /models   {"fast"?: id, "slow"?: id} -> same as GET
POST /alternatives {"before", "word", "after"} -> {"alternatives": [{"word", "p"}], "p_original", "model", "ms"}
POST /metaphors    {"before", "word", "after"} -> {"metaphors": [str], "model", "ms"}
POST /surprise     {"text"} -> {"words": [{"start", "end", "p"}], "model", "ms"}  (UTF-8 byte offsets)
"""

import json
import os
import re
import threading
import subprocess
import time
import uuid
import urllib.request
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

HOME = Path(os.environ.get("TOT_HOME", Path.home() / "Documents" / "Train of Thought"))
SAMPLES_DIR = Path(os.environ.get("TOT_SAMPLES", HOME / "samples"))
LOG = HOME / ".train-o-thought" / "events.jsonl"
PORT = int(os.environ.get("TOT_ENGINE_PORT", "8765"))
FAST_URL = os.environ.get("TOT_FAST_URL", "http://127.0.0.1:8081/v1/completions")
FAST_MODEL = os.environ.get("TOT_FAST_MODEL", "gemma-4-E2B-4bit")
MODELS_DIR = Path(os.environ.get("TOT_MODELS_DIR", Path(__file__).resolve().parent.parent / "models"))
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


VOICE = {"name": os.environ.get("TOT_VOICE", "")}


def voices() -> list[str]:
    if not SAMPLES_DIR.is_dir():
        return ["none"]
    named = sorted(p.name for p in SAMPLES_DIR.iterdir() if p.is_dir() and not p.name.startswith("."))
    loose = any(p.suffix in {".md", ".txt"} for p in SAMPLES_DIR.iterdir() if p.is_file())
    return ["none"] + (["default"] if loose else []) + named


def load_samples() -> str:
    """The active voice's texts, newest first, capped. Re-read on each call so edits count at once."""
    name = VOICE["name"]
    if name == "none" or not SAMPLES_DIR.is_dir():
        return ""
    if name == "default":
        candidates = [p for p in SAMPLES_DIR.iterdir() if p.is_file()]
    else:
        candidates = list((SAMPLES_DIR / name).rglob("*"))
    files = sorted(
        (p for p in candidates if p.suffix in {".md", ".txt"}),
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
    s = re.split(r"\s?\*\s?\*", s)[0]  # never leak the sample separator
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


TIERS = {"fast": {"max_tokens": 12, "sentences": 1}, "slow": {"max_tokens": 48, "sentences": 2}}


LAST_CONF: dict = {}  # confidence features of the latest fast completion, logged with its event


def confidence(j: dict) -> dict:
    """Cheap self-judgement from the model's own token log-probabilities (shadow data for a later gate)."""
    try:
        content = j["choices"][0]["logprobs"]["content"]
    except (KeyError, IndexError, TypeError):
        return {}
    lps = [c["logprob"] for c in content if c.get("logprob") is not None]
    if not lps:
        return {}
    first = content[0].get("top_logprobs") or []
    margin = first[0]["logprob"] - first[1]["logprob"] if len(first) > 1 else None
    return {"lp_first": round(lps[0], 3), "lp_min": round(min(lps), 3), "lp_mean": round(sum(lps) / len(lps), 3),
            "margin_first": round(margin, 3) if margin is not None else None, "tokens": len(lps)}


def mlx_lm_suggest(path: str | None, text: str, tier: str) -> str:
    """Raw continuation from a base model behind mlx_lm.server (which keeps a prefix cache)."""
    samples = load_samples()
    prompt = (samples + SEPARATOR if samples else "") + doc_tail(text)
    cfg = TIERS[tier]
    req = {"prompt": prompt, "max_tokens": cfg["max_tokens"], "temperature": 0.0,
           "stop": ["\n"] if tier == "fast" else ["\n\n"], "logprobs": True, "top_logprobs": 2}
    if path:
        req["model"] = path
    if not prompt.strip():
        return ""
    body = json.dumps(req).encode()
    j = None
    for attempt in range(2):
        try:
            r = urllib.request.Request(FAST_URL, body, {"Content-Type": "application/json"})
            with urllib.request.urlopen(r, timeout=60) as resp:
                j = json.load(resp)
            break
        except Exception as e:
            if attempt == 0 and FAST_SERVER.restart_if_broken(e):
                continue
            raise
    raw = j["choices"][0]["text"]
    LAST_CONF.clear()
    LAST_CONF.update(confidence(j))
    hit = j.get("usage", {}).get("completion_tokens", 0) >= cfg["max_tokens"]
    return shape(raw, text, cfg["sentences"], hit)


def fast_suggest(text: str) -> tuple[str, str]:
    """Used by bench.py: the default server model, fast tier."""
    return mlx_lm_suggest(None, text, "fast"), FAST_MODEL


MLX_LOCK = threading.Lock()
WORDS = None
# MLX binds GPU streams to the thread that created them, so every in-process model call runs on this one thread.
from concurrent.futures import ThreadPoolExecutor

MLX = ThreadPoolExecutor(max_workers=1, thread_name_prefix="mlx")


def on_mlx(fn, *args):
    return MLX.submit(fn, *args).result()


WORDS_THREAD = ThreadPoolExecutor(max_workers=1, thread_name_prefix="mlx-words")
WORDS_IDLE = threading.Event()
WORDS_IDLE.set()


def on_words(fn, *args):
    WORDS_IDLE.clear()
    try:
        return WORDS_THREAD.submit(fn, *args).result()
    finally:
        if WORDS_THREAD._work_queue.empty():
            WORDS_IDLE.set()


class Slow:
    """Inkling 2 Mini in-process via mlx-vlm, raw prompt with an open model turn (no thinking)."""

    def __init__(self, path: str):
        from mlx_vlm import generate, load

        self.generate = generate
        self.model, self.processor = load(path)
        self.lock = MLX_LOCK
        self.name = "inkling-2-mini-4bit"

    def suggest(self, text: str, tier: str = "slow") -> str:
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
        cfg = TIERS[tier]
        max_tokens = cfg["max_tokens"]
        with self.lock:
            out = self.generate(
                self.model, self.processor, prompt=prompt, max_tokens=max_tokens, temperature=0.0, verbose=False
            )
        raw = out.text.split("<|end_message|>")[0]
        return shape(raw, text, cfg["sentences"], out.generation_tokens >= max_tokens)


SLOW = None
INKLING_ID = "inkling-2-mini-4bit"
CHOICE = {"fast": FAST_MODEL, "slow": FAST_MODEL}


def mlx_lm_models() -> dict[str, str]:
    if not MODELS_DIR.is_dir():
        return {}
    return {p.name: str(p) for p in sorted(MODELS_DIR.iterdir()) if (p / "config.json").exists()}


def model_ids() -> list[str]:
    return list(mlx_lm_models()) + ([INKLING_ID] if SLOW else [])


def models_state() -> dict:
    return {"models": model_ids(), "fast": CHOICE["fast"], "slow": CHOICE["slow"], "voices": voices(), "voice": VOICE["name"]}


def suggest(text: str, tier: str) -> tuple[str, str]:
    model = CHOICE[tier]
    if model == INKLING_ID and SLOW:
        return on_mlx(SLOW.suggest, text, tier), model
    return mlx_lm_suggest(mlx_lm_models().get(model), text, tier), model


def metaphors(before: str, word: str, after: str) -> list[str]:
    sentence_start = max(before.rfind(". "), before.rfind("\n")) + 1
    end_rel = re.search(r"[.!?\n]", after)
    sentence = (before[sentence_start:] + "[" + word + "]" + (after[: end_rel.end()] if end_rel else after[:200])).strip()
    prompt = (
        "<|message_system|><|content_text|>You help a writer find fresh figurative language. "
        "Answer with exactly three alternatives for the bracketed word or phrase: short metaphors or vivid images "
        "that fit the sentence grammatically and keep the writer's tone. One per line, no numbering, "
        "no quotes, no explanation, each at most four words.<|end_message|>"
        "<|message_system|><|content_text|>Thinking effort level: 0<|end_message|>"
        f"<|message_user|><|content_text|>{sentence}<|end_message|>"
        "<|message_model|><|content_text|>"
    )
    with SLOW.lock:
        out = SLOW.generate(SLOW.model, SLOW.processor, prompt=prompt, max_tokens=40, temperature=0.7, verbose=False)
    raw = out.text.split("<|end_message|>")[0]
    log_event({"kind": "metaphors_raw", "raw": raw})
    lines = [re.sub(r"^\s*(\d+[.)]|[-•*])\s*", "", l).strip(" \"'“”,;.").strip() for l in raw.splitlines()]
    return [l for l in lines if l and len(l.split()) <= 6][:3]


class FastServer:
    """Runs mlx_lm.server and restarts it when its generation thread dies (it then answers 404 forever)."""

    def __init__(self):
        self.proc = None
        self.lock = threading.Lock()

    def start(self, model_dir: str):
        self.model_dir = model_dir
        self.proc = subprocess.Popen(
            ["uv", "run", "mlx_lm.server", "--model", model_dir, "--host", "127.0.0.1", "--port", "8081",
             "--prompt-cache-size", "4"],
            cwd=Path(__file__).parent,
        )
        for _ in range(240):
            try:
                urllib.request.urlopen("http://127.0.0.1:8081/health", timeout=1)
                break
            except Exception:
                time.sleep(0.5)
        try:  # warm up
            urllib.request.urlopen(urllib.request.Request(FAST_URL, json.dumps({"prompt": "Hello", "max_tokens": 1}).encode(),
                                                          {"Content-Type": "application/json"}), timeout=60).read()
        except Exception:
            pass

    def healthy(self) -> bool:
        try:
            urllib.request.urlopen("http://127.0.0.1:8081/health", timeout=1)
            return True
        except Exception:
            return False

    def restart_if_broken(self, err: Exception) -> bool:
        with self.lock:
            if self.healthy():
                return False
            log_event({"kind": "restart", "what": "mlx_lm.server", "error": repr(err)})
            if self.proc:
                self.proc.terminate()
                try:
                    self.proc.wait(10)
                except subprocess.TimeoutExpired:
                    self.proc.kill()
            self.start(self.model_dir)
            return True


FAST_SERVER = FastServer()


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
            return self._json(200, {"ok": True, **models_state()})
        if self.path == "/models":
            return self._json(200, models_state())
        self._json(404, {"error": "not found"})

    def do_POST(self):
        try:
            body = json.loads(self.rfile.read(int(self.headers.get("Content-Length", 0))) or b"{}")
        except json.JSONDecodeError:
            return self._json(400, {"error": "bad json"})
        if self.path == "/suggest":
            text, tier = body.get("text", ""), body.get("tier", "fast")
            tier = tier if tier in TIERS else "fast"
            t0 = time.perf_counter()
            sid = uuid.uuid4().hex[:12]
            try:
                LAST_CONF.clear()
                suggestion, model = suggest(text, tier)
            except Exception as e:  # never break the editor
                log_event({"kind": "error", "tier": tier, "error": repr(e)})
                return self._json(200, {"suggestion": "", "model": "", "ms": 0, "id": sid})
            ms = round((time.perf_counter() - t0) * 1000)
            tail = text[-1:]
            log_event({"kind": "generated", "id": sid, "tier": tier, "model": model, "voice": VOICE["name"], "ms": ms,
                       "suggestion": suggestion, "doc_chars": len(text), "after_space": tail in (" ", "\t"),
                       "after_newline": tail == "\n", "after_punct": tail in ".,;:!?", **LAST_CONF})
            return self._json(200, {"suggestion": suggestion, "model": model, "ms": ms, "id": sid})
        if self.path == "/displayed":
            log_event({"kind": "displayed", "id": body.get("id")})
            return self._json(204)
        if self.path in ("/alternatives", "/metaphors", "/surprise"):
            t0 = time.perf_counter()
            try:
                if self.path == "/alternatives":
                    word = body.get("word", "")
                    res = on_words(WORDS.thesaurus, word, WORDS.language(body.get("before", ""), word))
                    model = WORDS_ID
                elif self.path == "/metaphors":
                    time.sleep(0.05)  # let a parallel /alternatives start first
                    WORDS_IDLE.wait(timeout=3)  # the fast list must not wait behind the slow model
                    res = {"metaphors": on_mlx(metaphors, body.get("before", ""), body.get("word", ""), body.get("after", "")) if SLOW else []}
                    model = SLOW.name if SLOW else ""
                else:
                    res = {"words": on_words(WORDS.surprise, body.get("text", ""))}
                    model = WORDS_ID
            except Exception as e:
                log_event({"kind": "error", "path": self.path, "error": repr(e)})
                return self._json(500, {"error": repr(e)})
            ms = round((time.perf_counter() - t0) * 1000)
            if self.path != "/surprise":
                log_event({"kind": self.path[1:], "word": body.get("word"), "ms": ms, **res})
            return self._json(200, {**res, "model": model, "ms": ms})
        if self.path == "/models":
            if body.get("voice") is not None:
                if body["voice"] not in voices():
                    return self._json(400, {"error": "unknown voice", **models_state()})
                VOICE["name"] = body["voice"]
            ids = model_ids()
            if any(body.get(t) is not None and body.get(t) not in ids for t in TIERS):
                return self._json(400, {"error": "unknown model", **models_state()})
            for t in TIERS:
                if body.get(t):
                    CHOICE[t] = body[t]
            log_event({"kind": "models", "fast": CHOICE["fast"], "slow": CHOICE["slow"], "voice": VOICE["name"]})
            return self._json(200, models_state())
        if self.path == "/feedback":
            log_event({"kind": "feedback", **{k: body.get(k) for k in ("id", "outcome", "accepted", "visible_ms", "suggestion", "tier", "model")}})
            return self._json(204)
        self._json(404, {"error": "not found"})

    def log_message(self, *args):
        pass


if __name__ == "__main__":
    FAST_SERVER.start(os.environ.get("TOT_FAST_MODEL_DIR", str(MODELS_DIR / FAST_MODEL)))
    import atexit

    atexit.register(lambda: FAST_SERVER.proc and FAST_SERVER.proc.terminate())
    SLOW = on_mlx(Slow, SLOW_MODEL_PATH) if SLOW_MODEL_PATH else None
    from words import Words
    WORDS_ID = os.environ.get("TOT_WORDS_MODEL", "gemma-4-E2B-4bit")
    WORDS = on_words(Words, str(MODELS_DIR / WORDS_ID), threading.Lock())
    if SLOW:
        CHOICE["slow"] = INKLING_ID
    if not VOICE["name"]:
        named = [v for v in voices() if v not in ("none",)]
        VOICE["name"] = named[0] if named else "none"
    print(f"engine on 127.0.0.1:{PORT} fast={FAST_MODEL} slow={CHOICE['slow']} samples={SAMPLES_DIR}", flush=True)
    ThreadingHTTPServer(("127.0.0.1", PORT), Handler).serve_forever()
