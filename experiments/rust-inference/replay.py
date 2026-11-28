"""Local benchmark driver. Python is only the measurement harness, not the Rust backend."""

import argparse
from contextlib import contextmanager
import json
import math
from pathlib import Path
import re
import socket
import statistics
import subprocess
import time
from urllib.request import ProxyHandler, Request, build_opener

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent
BIN = HERE / 'target/release/tot-rust-inference'
ENGINE = 'http://127.0.0.1:8765'
# The lead uses different addresses for the engine and worker; read only.
MLX = 'http://[::1]:8765'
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


def run_json(*args, stderr=None):
    return json.loads(subprocess.check_output([BIN, *args], stderr=stderr))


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


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('gguf', type=Path)
    parser.add_argument('mlx_model', type=Path, help='the already-loaded base model path on the lead worker')
    parser.add_argument('out', type=Path, help='new directory under .mephisto-proof/')
    args = parser.parse_args()
    gguf = args.gguf.resolve(strict=True)
    out = args.out.resolve()
    if not out.is_relative_to(ROOT / '.mephisto-proof'):
        parser.error('output must stay under .mephisto-proof/ (voice text is private)')

    with model_slot():
        out.mkdir(mode=0o700, parents=True)
        text = (ROOT / 'engine/fixtures/en-ferry.txt').read_text()
        ends = [m.end() for m in re.finditer(r'\S+(?=\s)', text)]
        drafts = [text[:ends[40 + 39 * i]] for i in range(20)]
        preview = post(ENGINE + '/context', {'text': drafts[0]})
        if (preview['model'] != args.mlx_model.name or not preview['parts'][0]['text']
                or {key: preview['settings'][key] for key in SETTINGS} != SETTINGS
                or preview['settings']['max_sentences'] != 1):
            raise RuntimeError('lead is not running the expected base model, voice and Tab settings')
        # Never select or load a weight on the lead; use its startup default.
        with HTTP.open(MLX + '/v1/models', timeout=5) as response:
            live_info = json.load(response)
        if str(args.mlx_model) not in {row['id'] for row in live_info['data']}:
            raise RuntimeError('model is not listed on the lead worker')
        input_path, cases_path = out / 'input.json', out / 'cases.json'
        write_json(input_path, dict(voice=preview['parts'][0]['text'], drafts=drafts))
        cases = run_json('prompts', input_path)
        if cases[0]['prompt'] != ''.join(part['text'] for part in preview['parts']):
            raise RuntimeError('probe prompt differs from production preview')
        write_json(cases_path, cases)

        # Lead requests only while the Rust model is not loaded. Measure both
        # successive edits and exact replays; the server reports actual cache hits.
        successive_mlx = []
        mlx_rows = []
        for case in cases:
            successive_mlx.append(mlx(case['prompt']))
            mlx_rows.append(mlx(case['prompt']))
        mlx_path = out / 'mlx.json'
        write_json(mlx_path, mlx_rows)
        shaped = run_json('shape-mlx', cases_path, mlx_path)
        with (out / 'metal.log').open('w') as logs:
            rust = run_json('run', gguf, input_path, cases_path, stderr=logs)
        write_json(out / 'rust.json', rust)

    pairs = [dict(caret=case['draft'][-65:], mlx=mlx_text, rust=rust_row['suggestion'])
             for case, mlx_text, rust_row in zip(cases, shaped, rust['warm'], strict=True)]
    summary = dict(voice=preview['voice'], voice_chars=preview['parts'][0]['chars'],
                   first_mlx=successive_mlx[0], mlx_tab=percentiles(mlx_rows), rust_tab=percentiles(rust['warm']),
                   mlx_successive_tab=percentiles(successive_mlx),
                   rust_successive_tab=percentiles(rust['edits']),
                   mlx_successive_cached_tokens=[x['cached_tokens'] for x in successive_mlx],
                   rust_successive_cached_tokens=[x['cached_tokens'] for x in rust['edits']],
                   rust_cache_output_agreement=sum(a['suggestion'] == b['suggestion']
                                                   for a, b in zip(rust['warm'], rust['edits'], strict=True)),
                   mlx_cached_tokens=[x['cached_tokens'] for x in mlx_rows],
                   rust_cached_tokens=rust['warm'][0]['cached_tokens'],
                   prompt_token_counts_match=sum(m['prompt_tokens'] == r['prompt_tokens']
                                                 for m, r in zip(mlx_rows, rust['warm'], strict=True)),
                   output_tokens_mlx=[row['tokens'] for row in mlx_rows],
                   output_tokens_rust=[row['tokens'] for row in rust['warm']],
                   exact=sum(p['mlx'] == p['rust'] for p in pairs), pairs=pairs)
    write_json(out / 'mlx-successive.json', successive_mlx)
    write_json(out / 'summary.json', summary)
    print(f'Local benchmark receipts: {out}')


if __name__ == '__main__':
    main()
