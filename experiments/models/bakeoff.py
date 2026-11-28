"""Replay synthetic Tab cuts against one local MLX model at a time."""

import argparse
from contextlib import contextmanager
import errno
import http.client
import importlib.metadata
import json
import os
from pathlib import Path
import re
import signal
import socket
import statistics
import subprocess
import sys
import time


HOST = "127.0.0.1"
SLOT = 8830
PORT = 8840
MAX_TOKENS = 12
REPEATS = 3
HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
PROOF = ROOT / ".mephisto-proof"


@contextmanager
def model_slot():
    with socket.socket() as lock:
        lock.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
        deadline = time.monotonic() + 1800
        while True:
            try:
                lock.bind((HOST, SLOT))
                break
            except OSError as exc:
                if exc.errno != errno.EADDRINUSE or time.monotonic() >= deadline:
                    raise
                time.sleep(1)
        lock.listen()
        yield


def call(path, body=None, timeout=60):
    # Fixed loopback endpoint, no proxy, redirects, or fallback to the lead.
    conn = http.client.HTTPConnection(HOST, PORT, timeout=timeout)
    try:
        conn.request("POST" if body is not None else "GET", path,
                     json.dumps(body) if body is not None else None,
                     {"Content-Type": "application/json"})
        response = conn.getresponse()
        data = response.read()
        if response.status != 200:
            raise RuntimeError(f"{path}: HTTP {response.status}: {data!r}")
        return json.loads(data)
    finally:
        conn.close()


@contextmanager
def server(model, log_path):
    # Refuse an already occupied port before launching the owned child.
    with socket.socket() as probe:
        probe.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
        probe.bind((HOST, PORT))
    with log_path.open("x") as log:
        proc = subprocess.Popen([
            sys.executable, "-m", "mlx_lm.server", "--host", HOST, "--port", str(PORT),
            "--model", str(model), "--prompt-cache-size", "4",
        ], stdin=subprocess.DEVNULL, stdout=log, stderr=subprocess.STDOUT)
        try:
            deadline = time.monotonic() + 120
            while proc.poll() is None and time.monotonic() < deadline:
                try:
                    call("/health", timeout=1)
                    break
                except (OSError, RuntimeError, http.client.HTTPException):
                    time.sleep(0.2)
            else:
                raise RuntimeError(f"MLX server did not come up; see {log_path}")
            yield proc.pid
        finally:
            if proc.poll() is None:
                proc.terminate()
                try:
                    proc.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    proc.kill()
                    proc.wait()


def tab(helper, mode, draft, raw=None, *, hit_limit=False):
    args = [str(helper), mode, draft]
    if raw is not None:
        args.append(str(hit_limit).lower())
    return subprocess.run(args, input=raw, capture_output=True, text=True, check=True).stdout


def measure(helper, primers):
    for name, draft in primers:
        prompt = tab(helper, "prompt", draft)
        for temperature in (0.0, 0.8):
            body = dict(prompt=prompt, temperature=temperature, max_tokens=MAX_TOKENS,
                        stop=["\n"], stream=False, logprobs=True, top_logprobs=2)
            if temperature != 0:
                body["seed"] = 24
            for repeat in range(REPEATS + 1):
                start = time.perf_counter()
                reply = call("/v1/completions", body)
                ms = (time.perf_counter() - start) * 1000
                choice = reply["choices"][0]
                usage = reply["usage"]
                raw = choice["text"]
                yield dict(cut=name, temperature=temperature, repeat=repeat,
                           ms=round(ms, 3), raw=raw, finish_reason=choice["finish_reason"],
                           prompt_tokens=usage["prompt_tokens"],
                           cached_tokens=usage.get("prompt_tokens_details", {}).get("cached_tokens"),
                           completion_tokens=usage["completion_tokens"],
                           suggestion=tab(helper, "shape", draft, raw,
                                          hit_limit=usage["completion_tokens"] >= MAX_TOKENS))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("label", help="unique proof filename stem")
    parser.add_argument("model", type=Path, help="local MLX checkpoint directory")
    parser.add_argument("--convert", type=Path, metavar="SOURCE",
                        help="convert this local checkpoint to 4-bit at MODEL first")
    args = parser.parse_args()
    if not re.fullmatch(r"[a-zA-Z0-9_-]+", args.label):
        parser.error("label must contain only letters, digits, hyphens or underscores")
    model = args.model.resolve()
    source = args.convert.resolve() if args.convert else model
    if not (source / "config.json").is_file() or not any(source.glob("*.safetensors")):
        parser.error("source must be a local checkpoint with config.json and safetensors weights")
    if args.convert and (not model.is_relative_to(ROOT / "models") or model.exists()):
        parser.error("conversion destination must be a new directory in this worktree's models/")

    PROOF.mkdir(exist_ok=True)
    log_path = PROOF / f"{args.label}.server.log"
    output = PROOF / f"{args.label}.json"
    if log_path.exists() or output.exists():
        parser.error("use a fresh label; proof files already exist")
    helper = PROOF / f"{args.label}.tab"
    subprocess.run(["rustc", "--edition=2024", str(HERE / "tab.rs"), "-o", str(helper)],
                   cwd=ROOT / "engine-rs", check=True)
    primers = json.loads((HERE / "prompts.json").read_text())

    signal.signal(signal.SIGTERM, lambda *_: sys.exit(143))
    os.environ.update(HF_HUB_OFFLINE="1", PYTHONDONTWRITEBYTECODE="1")
    with model_slot():
        if args.convert:
            subprocess.run([sys.executable, "-m", "mlx_lm.convert", "--hf-path",
                            str(source), "--mlx-path", str(model), "-q",
                            "--q-bits", "4"], check=True)
        with server(model, log_path) as pid:
            rows = list(measure(helper, primers))
            rss = int(subprocess.check_output(["ps", "-o", "rss=", "-p", str(pid)]))
            footprint = subprocess.run(["footprint", "--noCategories", "-p", str(pid)],
                                       capture_output=True, text=True)
    (PROOF / f"{args.label}.memory.txt").write_text(footprint.stdout + footprint.stderr)
    with output.open("x") as report:
        json.dump(dict(model=str(model), mlx_lm=importlib.metadata.version("mlx-lm"),
                       mlx=importlib.metadata.version("mlx"), rss_kib=rss, rows=rows),
                  report, indent=2, ensure_ascii=False)
    for temp in (0.0, 0.8):
        warm = [r for r in rows if r["temperature"] == temp and r["repeat"] > 0]
        full = [r["ms"] for r in warm if r["completion_tokens"] == MAX_TOKENS]
        full_p50 = f"{statistics.median(full):.1f} ms" if full else "n/a"
        print(f"{args.label} T={temp}: p50 {statistics.median(r['ms'] for r in warm):.1f} ms; "
              f"12-token p50 {full_p50} (n={len(full)}); RSS {rss / 1024:.0f} MiB")


if __name__ == "__main__":
    main()
