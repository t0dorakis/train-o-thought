"""Probe the published PMetal 0.7.1 Rust server with the exact #22 Tab cuts."""

import argparse
from contextlib import contextmanager
import json
import os
from pathlib import Path
import re
import socket
import subprocess
import time
from urllib.error import URLError

from urllib.request import ProxyHandler, Request, build_opener
import math
import statistics

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent
ENGINE = 'http://127.0.0.1:8765'
# The lead uses different addresses for the engine and worker; read only.
MLX = 'http://127.0.0.1:8081'
HTTP = build_opener(ProxyHandler({}))
SETTINGS = dict(max_tokens=12, temperature=0.0, stop=['\n'], stream=False,
                logprobs=True, top_logprobs=2)


def post(url, payload):
    req = Request(url, json.dumps(payload).encode(), {'Content-Type': 'application/json'})
    with HTTP.open(req, timeout=60) as response:
        return json.load(response)


@contextmanager
def model_slot():
    # Both conventions are in use: voice scripts use mkdir, #24 uses TCP 8830.
    path = ROOT.parent / '_scratch/mephisto/model-slot'
    path.parent.mkdir(parents=True, exist_ok=True)
    with socket.socket() as port:
        port.bind(('127.0.0.1', 8830))
        port.listen()
        path.mkdir()
        try:
            yield
        finally:
            path.rmdir()


def write_json(path, data):
    path.write_text(json.dumps(data, indent=2, ensure_ascii=False) + '\n')


def mlx(prompt):
    start = time.perf_counter()
    reply = post(MLX + '/v1/completions', dict(SETTINGS, prompt=prompt))
    usage = reply['usage']
    return dict(raw=reply['choices'][0]['text'], tokens=usage['completion_tokens'],
                prompt_tokens=usage['prompt_tokens'],
                cached_tokens=usage.get('prompt_tokens_details', {}).get('cached_tokens'),
                ms=(time.perf_counter() - start) * 1000)


def percentiles(rows):
    ms = sorted(row['ms'] for row in rows)
    return dict(p50_ms=round(statistics.median(ms), 2),
                p90_ms=round(ms[math.ceil(.9 * len(ms)) - 1], 2))


RUST = HERE / 'target/release/tot-pmetal'
SERVER = 'http://127.0.0.1:8860'
FERRY = ROOT / 'engine/fixtures/en-ferry.txt'
MODELS = ('gemma-4-E2B-4bit', 'lfm2.5-2.6b-base-4bit', 'nano-imp-1b-4bit')


def rust(mode, payload):
    return json.loads(subprocess.check_output([RUST, mode], input=json.dumps(payload).encode()))


def drafts():
    text = FERRY.read_text()
    ends = [m.end() for m in re.finditer(r'\S+(?=\s)', text)]
    return [text[:ends[40 + 39 * i]] for i in range(20)]


def replay(fn, cases):
    edits, repeats = [], []
    for case in cases:
        edits.append(fn(case['prompt']))
        repeats.append(fn(case['prompt']))
    for rows in (edits, repeats):
        suggestions = rust('shape', [dict(row, draft=case['draft'])
                                     for row, case in zip(rows, cases, strict=True)])
        for row, suggestion in zip(rows, suggestions, strict=True):
            row['suggestion'] = suggestion
    return dict(edits=edits, repeats=repeats, successive=percentiles(edits), exact_replays=percentiles(repeats))


def complete(prompt, model, **settings):
    start = time.perf_counter()
    request = dict(SETTINGS, prompt=prompt, model=str(model), logprobs=2)
    reply = post(SERVER + '/v1/completions', request | settings)
    usage, choice = reply['usage'], reply['choices'][0]
    return dict(raw=choice['text'], tokens=usage['completion_tokens'], prompt_tokens=usage['prompt_tokens'],
                cached_tokens=usage.get('prompt_tokens_details', {}).get('cached_tokens'),
                ms=(time.perf_counter() - start) * 1000, logprobs=choice['logprobs'])


@contextmanager
def server(binary, model, log):
    env = dict(os.environ, PMETAL_DISABLE_NATIVE_BRIDGE='1', HF_HUB_OFFLINE='1')
    # A pre-existing listener must not be mistaken for this child.
    with socket.socket() as port:
        port.bind(('127.0.0.1', 8860))
    with log.open('w') as output:
        start = time.perf_counter()
        with subprocess.Popen([binary, 'serve', '--model', model, '--host', '127.0.0.1', '--port', '8860',
                               '--max-seq-len', '4096', '--no-kv-quant'], stdout=output, stderr=subprocess.STDOUT,
                              env=env) as proc:
            try:
                deadline = start + 90
                while proc.poll() is None and time.perf_counter() < deadline:
                    try:
                        with HTTP.open(SERVER + '/health', timeout=1) as reply:
                            if reply.status == 200 and proc.poll() is None:
                                break
                    except URLError:
                        pass
                    time.sleep(.05)
                else:
                    yield None, dict(exit=proc.poll(), startup_ms=(time.perf_counter() - start) * 1000)
                    return
                yield proc.pid, dict(startup_ms=(time.perf_counter() - start) * 1000)
            finally:
                if proc.poll() is None:
                    proc.terminate()
                    try:
                        proc.wait(timeout=5)
                    except subprocess.TimeoutExpired:
                        proc.kill()
                        proc.wait()


def probe(binary, model, cases, out):
    with server(binary, model, out / f'{model.name}.log') as (pid, receipt):
        if pid is None:
            return receipt
        first = complete(cases[0]['prompt'], model)
        receipt.update(first=first, tab=replay(lambda prompt: complete(prompt, model), cases),
                       rss_kib=int(subprocess.check_output(['ps', '-o', 'rss=', '-p', str(pid)])))
        # Teacher-force next-token scores (one row per prompt token except the first).
        # This is a model API probe, not production UTF-8 word aggregation.
        surprise = complete(FERRY.read_text(), model, echo=True, max_tokens=0)
        scores = surprise['logprobs']['token_logprobs']
        receipt['surprise'] = dict(ms=surprise['ms'], prompt_tokens=surprise['prompt_tokens'],
                                   scored=sum(score is not None for score in scores))
        return receipt


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('binary', type=Path, help='verified upstream PMetal 0.7.1 binary')
    parser.add_argument('models', type=Path, help='existing local checkpoint directory')
    parser.add_argument('out', type=Path, help='new directory under .mephisto-proof/')
    parser.add_argument('--voice-file', type=Path, help='offline sample if the lead has no voice')
    args = parser.parse_args()
    binary, models, out = args.binary.resolve(strict=True), args.models.resolve(strict=True), args.out.resolve()
    if not out.is_relative_to(ROOT / '.mephisto-proof'):
        parser.error('keep voice and completion receipts under .mephisto-proof/')
    for name in MODELS:
        if not (models / name / 'config.json').is_file():
            parser.error(f'missing local model: {name}')
    with model_slot():
        out.mkdir(mode=0o700, parents=True)
        cuts = drafts()
        preview = post(ENGINE + '/context', {'text': cuts[0]})
        if preview['model'] != MODELS[0]:
            raise RuntimeError('lead is not on Gemma E2B')
        if args.voice_file:
            voice = args.voice_file.read_text().strip()[-12000:]
        else:
            voice = '\n\n* * *\n\n'.join(p['text'] for p in preview['parts'] if p['kind'] == 'text')
        if not voice:
            parser.error('lead has no active voice; pass --voice-file without changing the lead')
        cases = rust('prompts', dict(voice=voice, drafts=cuts))
        if not args.voice_file and cases[0]['prompt'] != ''.join(part['text'] for part in preview['parts']):
            raise RuntimeError('assembled prompt differs from production preview')
        # The baseline is the lead's existing startup default; never send a model selector.
        with HTTP.open(MLX + '/v1/models', timeout=5) as reply:
            if str(models / MODELS[0]) not in {row['id'] for row in json.load(reply)['data']}:
                raise RuntimeError('Gemma E2B checkpoint is not listed on the lead worker')
        baseline = replay(mlx, cases)
        write_json(out / 'mlx.json', baseline)
        for name in MODELS:
            results = probe(binary, models / name, cases, out)
            if name == MODELS[0] and 'tab' in results:
                rows = list(zip(results['tab']['edits'], baseline['edits'], strict=True))
                results['greedy_agreement'] = dict(raw_equal=sum(p['raw'] == m['raw'] for p, m in rows),
                                                   shaped_equal=sum(p['suggestion'] == m['suggestion'] for p, m in rows))
            write_json(out / f'{name}.json', results)
    print(out)


if __name__ == '__main__':
    main()
