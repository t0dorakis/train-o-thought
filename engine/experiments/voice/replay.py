"""Paired Gemma E2B Tab replay. Drafts and output never leave the machine."""

import argparse
from collections import Counter
from contextlib import contextmanager
import json
import os
from pathlib import Path
import random
import re
import signal
import socket
import statistics
import subprocess
import sys
import time
from urllib.request import Request, build_opener, ProxyHandler

PORT = 8795
URL = f'http://127.0.0.1:{PORT}'
HTTP = build_opener(ProxyHandler({}))
SEPARATOR = '\n\n* * *\n\n'
MAX_TOKENS = 12
WORD = re.compile(r"[^\W_]+(?:[’'-][^\W_]+)*")
MIN_CUTS = 200
VOICE_NAMES = ('none', 'thesis', 'fable-250', 'fable-500', 'fable-1000', 'fable-2000')


def words(s):
    return WORD.findall(s.casefold())


def sample_cuts(drafts, pilot):
    cuts = []
    seen = set()
    for name, text in drafts:
        spans = list(WORD.finditer(text))
        for span in spans[4:-3]:  # at least 5 words of context, 3 future words
            i = span.end()
            if i >= len(text) or not text[i].isspace() or text[:i] in seen:
                continue
            seen.add(text[:i])
            cuts.append((name, i, text[:i], text[i:]))
    if not cuts or (len(cuts) < MIN_CUTS and not pilot):
        raise ValueError(f'only {len(cuts)} eligible distinct cuts; need {MIN_CUTS} (or --pilot)')
    return [cuts[i] for i in sorted(random.Random(19).sample(range(len(cuts)), min(MIN_CUTS, len(cuts))))]


def load_voice(folder):
    files = sorted(
        (p for p in folder.rglob('*') if p.is_file() and p.suffix in {'.md', '.txt'}),
        key=lambda p: (-p.stat().st_mtime, p),
    )
    parts, left = [], 12_000
    for p in files:
        part = p.read_text().strip()[:left]
        if part:
            parts.append(part)
            left -= len(part)
    if not parts:
        raise ValueError(f'empty voice: {folder}')
    return SEPARATOR.join(parts)


def prompt(voice, before):
    text = before.rstrip(' \t')
    tail = text[-6000:]
    if len(text) > 6000 and ' ' in tail:
        tail = tail.split(' ', 1)[1]
    return voice + SEPARATOR + tail if voice else tail


def shape(raw, before, hit_limit):
    # Mirrors the engine's one-sentence Tab shaping, not a language parser.
    s = re.split(r'\s?\*\s?\*', raw.split('\n', 1)[0])[0]
    if hit_limit and ' ' in s.strip():
        s = s.rstrip().rsplit(' ', 1)[0]
    end = re.search(r'''[.!?…]["'”’)]*(?=\s|[A-ZÄÖÜ]|$)''', s)
    if end:
        s = s[:end.end()]
    return (s.lstrip() if before.endswith((' ', '\t', '\n')) else s).rstrip()


def suggest(voice, before, penalty):
    req = dict(prompt=prompt(voice, before), max_tokens=MAX_TOKENS, temperature=0.0,
               stop=['\n'], logprobs=True, top_logprobs=2)
    if penalty is not None:
        req.update(repetition_penalty=penalty, repetition_context_size=20)
    start = time.perf_counter()
    with HTTP.open(Request(URL + '/v1/completions', json.dumps(req).encode(),
                           {'Content-Type': 'application/json'}), timeout=60) as response:
        data = json.load(response)
    done = data['usage']['completion_tokens'] >= MAX_TOKENS
    suggestion = shape(data['choices'][0]['text'], before, done)
    return suggestion, (time.perf_counter() - start) * 1000


def trigrams(s):
    w = words(s)
    return list(zip(w, w[1:], w[2:]))


def score(before, after, suggestion, voice_grams):
    got = words(suggestion)
    want = words(after)[:len(got)]
    grams = trigrams(suggestion)
    return dict(
        exact=bool(suggestion) and after.startswith(suggestion),
        first=bool(got) and got[:1] == want[:1],
        overlap=sum((Counter(got) & Counter(want)).values()) / len(got) if got else 0,
        repeat=bool(set(grams).intersection(trigrams(before[-500:]))),
        copy=bool(set(grams).intersection(voice_grams)),
        loop=len(set(grams)) < len(grams),
        empty=not suggestion,
    )


def replay(cuts, voice, penalty):
    voice_grams = set(trigrams(voice))
    rows = []
    for name, i, before, after in cuts:
        # Warm a nearby prefix, as in the original bench; do not time warm-ups.
        if before[:-40].strip():
            suggest(voice, before[:-40], penalty)
        suggestion, ms = suggest(voice, before, penalty)
        row = dict(draft=name, offset=i, actual=after[:160], suggestion=suggestion, ms=ms)
        rows.append(row | score(before, after, suggestion, voice_grams))
    return rows


@contextmanager
def model_worker(model, slot, out):
    # Matches the lead's mkdir-based shared slot protocol; never break stale locks.
    slot.mkdir()
    try:
        (slot / 'owner').write_text('tot-voice-exp #19\n')
        with socket.socket() as sock:
            sock.bind(('127.0.0.1', PORT))  # fail if anything already uses this port
        with (out / 'model.log').open('x') as log:
            worker = subprocess.Popen(
                [sys.executable, '-m', 'mlx_lm.server', '--model', str(model.resolve()),
                 '--host', '127.0.0.1', '--port', str(PORT)],
                env=os.environ | {'HF_HUB_OFFLINE': '1', 'TRANSFORMERS_OFFLINE': '1'},
                stdout=log, stderr=log,
            )
            try:
                end = time.monotonic() + 120
                while time.monotonic() < end and worker.poll() is None:
                    try:
                        with HTTP.open(URL + '/health', timeout=1):
                            break
                    except OSError:
                        time.sleep(.25)
                else:
                    raise RuntimeError(f'worker not ready: inspect {log.name}')
                yield
            finally:
                worker.terminate()
                try:
                    worker.wait(timeout=10)
                except subprocess.TimeoutExpired:
                    worker.kill()
                    worker.wait()
    finally:
        (slot / 'owner').unlink(missing_ok=True)
        slot.rmdir()


def summarize(rows):
    return {k: statistics.mean(row[k] for row in rows) for k in
            ('exact', 'first', 'overlap', 'repeat', 'copy', 'loop', 'empty')} | {
                'median_ms': statistics.median(row['ms'] for row in rows), 'n': len(rows),
            }


def quality(stats):
    # Predeclared selection. Latency/copied prose are reported, not optimization targets.
    return stats['overlap'], stats['exact'], -stats['repeat'], -stats['empty']


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument('--home', type=Path, required=True, help='directory of held-out Markdown drafts')
    ap.add_argument('--samples', type=Path, required=True)
    ap.add_argument('--model', type=Path, required=True, help='local Gemma E2B 4-bit folder')
    ap.add_argument('--slot', type=Path, required=True, help='shared mkdir-based model-slot path')
    ap.add_argument('--out', type=Path, required=True, help='new directory outside Git tracking')
    ap.add_argument('--pilot', action='store_true', help='allow fewer than 200 eligible cuts')
    args = ap.parse_args()
    sources = []
    for p in sorted(args.home.rglob('*.md')):
        parts = p.relative_to(args.home).parts
        if 'samples' not in parts and not any(part.startswith('.') for part in parts) and not p.is_symlink():
            sources.append((str(p.relative_to(args.home)), p.read_text()))
    try:
        cuts = sample_cuts(sources, args.pilot)
    except ValueError as error:
        ap.error(str(error))
    voices = {'none': ''} | {name: load_voice(args.samples / name) for name in VOICE_NAMES[1:]}
    if not (args.model / 'config.json').is_file():
        ap.error('expected a local model directory')
    from tokenizers import Tokenizer
    tokenizer = Tokenizer.from_file(str(args.model / 'tokenizer.json'))
    args.out.mkdir(mode=0o700)
    results = {}
    os.umask(0o077)
    with model_worker(args.model, args.slot, args.out), (args.out / 'rows.jsonl').open('x') as evidence:
        def run(name, penalty=None):
            label = name if penalty is None else f'{name} @ {penalty}'
            rows = replay(cuts, voices[name], penalty)
            stats = summarize(rows) | {'voice_tokens': len(tokenizer.encode(voices[name], add_special_tokens=False).ids)}
            results[label] = stats
            for row in rows:
                evidence.write(json.dumps(dict(variant=label) | row, ensure_ascii=False) + '\n')
            evidence.flush()
            print(label, json.dumps(stats), flush=True)

        for name in VOICE_NAMES:
            run(name)
        best = max(results, key=lambda k: quality(results[k]))
        for penalty in (1.1, 1.3):
            run(best, penalty)
    (args.out / 'summary.json').write_text(json.dumps({
        'pilot': args.pilot, 'best_unpenalized': best, 'variants': results,
    }, indent=2) + '\n')


if __name__ == '__main__':
    # Ensure normal cleanup also occurs for a terminated run.
    def on_term(_signum, _frame):
        raise SystemExit(143)

    signal.signal(signal.SIGTERM, on_term)
    main()
