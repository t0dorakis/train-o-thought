"""Run the Rune/engine cutover proof. Start nothing on :8765 without the owner window."""
import argparse
from contextlib import contextmanager
import json
import os
from pathlib import Path
import shutil
import signal
import socket
import subprocess
from tempfile import TemporaryDirectory
import time
import urllib.error
import urllib.request

ROOT = Path(__file__).resolve().parents[2]
FIXTURES = ROOT / 'engine-rs/tests/fixtures'
BIN = ROOT / 'engine-rs/target/release/tot-engine'
APP = ROOT / 'app/target/release/train-o-thought'
SENTENCE = 'We were walkin'
INKLING = 'inkling-2-mini-4bit'
BASE = 'gemma-4-E2B-4bit'


def children(pid):
    rows = subprocess.check_output(['ps', '-ax', '-o', 'pid=,ppid='], text=True)
    return {int(child) for child, parent in map(str.split, rows.splitlines()) if int(parent) == pid}


def assert_gone(pids):
    for pid in sorted(pids):
        try:
            os.kill(pid, 0)
        except ProcessLookupError:
            pass
        else:
            raise AssertionError(f'Worker {pid} remains')
    print(f'Reaped workers: {sorted(pids)}', flush=True)


def assert_free(port):
    for family, host in [(socket.AF_INET, '127.0.0.1'), (socket.AF_INET6, '::1')]:
        with socket.socket(family) as sock:
            sock.settimeout(1)
            assert sock.connect_ex((host, port)) != 0, (host, port, 'listener already present')


@contextmanager
def model_slot(real):
    if not real:
        yield
        return
    slot = ROOT.parent / '_scratch/mephisto/model-slot'
    end = time.monotonic() + 120
    while True:
        try:
            slot.mkdir()
            break
        except FileExistsError:
            if time.monotonic() >= end:
                raise TimeoutError('waiting for the shared model slot')
            time.sleep(1)
    try:
        (slot / 'owner').write_text('tot-engine-g\n')
        yield
    finally:
        (slot / 'owner').unlink(missing_ok=True)
        slot.rmdir()


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument('mode', choices=['fake', 'small', 'full'])
    ap.add_argument('--models-dir', type=Path)
    ap.add_argument('--owner-window', action='store_true')
    opt = ap.parse_args()
    if opt.mode == 'full' and not opt.owner_window:
        ap.error('full mode requires the owner window')
    with model_slot(opt.mode != 'fake'):
        prove(opt)


def prove(opt):
    port = 8765 if opt.mode == 'full' else 8804
    assert_free(port)
    proof = ROOT / '.mephisto-proof' / opt.mode
    proof.mkdir(parents=True, exist_ok=True)
    url = f'http://127.0.0.1:{port}'
    env = {k: v for k, v in os.environ.items() if not k.startswith('TOT_')}
    env.update(TOT_ENGINE_URL=url, TOT_HOME=str(proof / 'home'), TOT_VOICE='none')
    # Full mode exercises the launcher's default port, Inkling and words settings.
    if opt.mode != 'full':
        env.update(TOT_ENGINE_PORT=str(port), TOT_SLOW_MODEL='', TOT_WORDS_PYTHON='')
    if opt.models_dir:
        env['TOT_MODELS_DIR'] = str(opt.models_dir.resolve(strict=True))
    if opt.mode == 'fake':
        model_root = proof / 'models'
        slow_dir = proof / 'inkling-fixture'
        for path in [model_root / BASE, slow_dir]:
            path.mkdir(parents=True, exist_ok=True)
            (path / 'config.json').write_text('{}')
            (path / 'children').unlink(missing_ok=True)
        for src, dest in [('managed-fast.py', 'fast'), ('journey-stdio.py', 'stdio')]:
            shutil.copyfile(FIXTURES / src, proof / dest)
            (proof / dest).chmod(0o755)
        shutil.copyfile(FIXTURES / 'mlx-success.json', proof / 'mlx-success.json')
        env.update(TOT_MODELS_DIR=str(model_root), TOT_FAST_EXECUTABLE=str(proof / 'fast'),
                   TOT_SLOW_MODEL=str(slow_dir),
                   TOT_INKLING_PYTHON=str(proof / 'stdio'), TOT_WORDS_PYTHON=str(proof / 'stdio'))

    opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))

    def http(route, payload=None, timeout=60):
        req = urllib.request.Request(url + route,
                                     None if payload is None else json.dumps(payload).encode(),
                                     {'Content-Type': 'application/json'})
        with opener.open(req, timeout=timeout) as resp:
            data = resp.read()
        return json.loads(data) if data else None

    def ready(engine):
        end = time.monotonic() + 120
        while time.monotonic() < end:
            assert engine.poll() is None, 'engine exited; see engine log'
            try:
                state = http('/health', timeout=2)
                assert state['ok'] and state['voice'] == 'none', state
                print('Ready:', state, flush=True)
                return state
            except urllib.error.URLError:
                time.sleep(.1)
        raise TimeoutError('waiting for fast worker readiness')

    @contextmanager
    def launch(label):
        with (proof / f'{label}.log').open('w') as log:
            engine = subprocess.Popen([ROOT / 'engine/run.sh'], env=env, stdout=log, stderr=log)
            try:
                yield engine
            finally:
                if engine.poll() is None:
                    pids = children(engine.pid)
                    engine.send_signal(signal.SIGINT if label == 'engine' else signal.SIGTERM)
                    try:
                        code = engine.wait(timeout=80)
                    except subprocess.TimeoutExpired:
                        engine.kill()
                        engine.wait()
                        for pid in pids & children(1):
                            os.kill(pid, signal.SIGKILL)
                        raise
                    assert code == 0, code
                    assert_gone(pids)
                assert_free(port)

    def replay(name, at, events, *, video=False):
        script, draft, tree, snap = (proof / f'{name}.{ext}' for ext in ['json', 'md', 'tree', 'png'])
        draft.write_text(SENTENCE)
        script.write_text(json.dumps({'events': events}, indent=2))
        with (proof / f'{name}.rune.log').open('w') as log:
            subprocess.run([APP, draft, '--realtime', '--script', script, '--at', str(at),
                            '--tree', tree, '--snap', snap, '--scale', '1',
                            *(['--video', proof / f'{name}.mp4', '--duration', str(at), '--fps', '24'] if video else [])],
                           env=env, stdout=log, stderr=log, check=True, timeout=at + 30)
        return draft.read_text(), {n.get('key'): n for n in json.loads(tree.read_text())['elements']}

    def lifecycle(expected):
        rows = [json.loads(row) for row in events_log.read_text().splitlines()]
        by_id = {}
        for row in rows:
            if 'id' in row:
                by_id.setdefault(row['id'], []).append(row)
        for linked in by_id.values():
            assert [row['kind'] for row in linked] in (
                ['generated'], ['generated', 'displayed'], ['generated', 'displayed', 'feedback'],
            ), linked
        for outcome, tier, model, voice in expected:
            feedback = next(row for row in rows if row['kind'] == 'feedback' and
                            (row['outcome'], row['tier'], row['model']) == (outcome, tier, model))
            linked = by_id[feedback['id']]
            assert linked[0]['voice'] == voice and linked[0]['suggestion'] == feedback['suggestion'], linked
            assert feedback['visible_ms'] > 0 and feedback['accepted'] == (outcome == 'tab'), feedback
        return rows

    events_log = proof / 'home/.train-o-thought/events.jsonl'
    events_log.unlink(missing_ok=True)
    with TemporaryDirectory(dir=proof) as tmp:
        src = Path(tmp) / 'source.md'
        src.write_text('In the evening, the ferry drifted away from the lights. ' * 8 + '\n')
        subprocess.run([BIN, 'voice', src, '--name', 'ferry'], env=env, check=True)
    with launch('engine') as engine:
        state = ready(engine)
        assert state['fast'] == BASE and state['voices'] == ['none', 'ferry'], state
        if opt.mode in ('fake', 'small'):
            with (proof / 'bench.md').open('w') as output:
                subprocess.run([BIN, 'bench', '--port', str(port)], stdout=output, env=env, check=True)
        if opt.mode == 'small':
            # Exercise the editor with the one allowed real worker, without any words or Inkling child.
            events = json.loads((Path(__file__).with_name('engine-journey.json')).read_text())['events'][:3]
            written, _ = replay('gemma-tab', 2.5, events)
            assert written.startswith('We were walking') and len(written) > len('We were walking'), written
            lifecycle([('tab', 'fast', BASE, 'none')])
            assert len(children(engine.pid)) == 1
            return

        assert state['slow'] == INKLING and state['models'][0] == BASE, state
        for route, body, field in [
            ('/suggest', {'text': 'The dark clouds began to', 'tier': 'slow'}, 'suggestion'),
            ('/alternatives', {'before': 'We were ', 'word': 'walking', 'after': ' at the river.'}, 'alternatives'),
            ('/metaphors', {'before': 'We were ', 'word': 'walking', 'after': ' at the river.'}, 'metaphors'),
        ]:
            result = http(route, body)
            assert result[field], (route, result)
            print(f'Warmup {route}: {result}', flush=True)
        events = json.loads(Path(__file__).with_name('engine-journey.json').read_text())['events']
        inkling_key = f"slow-{state['models'].index(INKLING)}"
        next(e for e in events if e.get('key') == 'slow-inkling')['key'] = inkling_key
        written, nodes = replay('journey', 26, events, video=True)
        assert written.startswith('We were ') and not written.startswith('We were walking'), written
        assert nodes['voice-1']['color'] == '#e6e6e6ff' and nodes[inkling_key]['color'] == '#e6e6e6ff'
        assert nodes['last-response']['text'].startswith(f'slow  {INKLING}  '), nodes['last-response']
        assert any(k and k.startswith('surprise-') for k in nodes), 'no Cmd+P scores'
        rows = lifecycle([('tab', 'fast', BASE, 'none'), ('escape', 'slow', BASE, 'ferry'),
                          ('escape', 'slow', INKLING, 'ferry')])
        # Reopen the exact pre-substitution text, so the menu snapshot shows both lanes.
        menu_events = events[:3] + [dict(t=2.8, type='move', x=282, y=126),
                                    dict(t=3.1, type='click', x=282, y=126)]
        _, menu = replay('word-menu', 12, menu_events)
        assert menu['label-0']['text'] == 'walking', menu.get('label-0')
        assert any(k and k.startswith('index-') and n.get('text') == '~' for k, n in menu.items())
        replacement = menu['label-1']['text']
        assert written.startswith(f'We were {replacement} '), (replacement, written)
        print(f'Editor: {written!r}; first alternative: {replacement!r}; lifecycle: {len(rows)} rows', flush=True)
        assert len(children(engine.pid)) == 3, children(engine.pid)
        with (proof / 'stats.txt').open('w') as output:
            subprocess.run([BIN, 'stats', '--since', '1'], stdout=output, env=env, check=True)

    with launch('restarted') as engine:
        state = ready(engine)
        assert state['slow'] == INKLING, state
        assert http('/suggest', {'text': 'The last ferry cast off', 'tier': 'fast'})['suggestion']
        assert len(children(engine.pid)) == 1, 'words and Inkling should be lazy after restart'
        print('Engine restart healthy; workers are lazy again.', flush=True)


if __name__ == '__main__':
    main()
