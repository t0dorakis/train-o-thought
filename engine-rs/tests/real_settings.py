"""Run from any directory after building the engine; requires local MLX weights.

Uses owned IPv4/IPv6 port 8850 and both shared model-slot locks. Writes only
synthetic text under .mephisto-proof/ and leaves the lead untouched.
"""
from contextlib import ExitStack, contextmanager
import json
import os
from pathlib import Path
import socket
import subprocess
from tempfile import TemporaryDirectory
import time
from urllib.error import URLError
from urllib.request import Request, urlopen

ROOT = Path(__file__).resolve().parents[2]
PROOF = ROOT / '.mephisto-proof'
SLOT = ROOT.parent / '_scratch/mephisto/model-slot'
PORT = 8850
BASE = 'gemma-4-E2B-4bit'
TRIAL = 'lfm2.5-2.6b-base-4bit'
NANO = 'nano-imp-1b-4bit'


@contextmanager
def model_slot():
    deadline = time.monotonic() + 120
    while True:
        try:
            SLOT.mkdir()
            break
        except FileExistsError:
            if time.monotonic() >= deadline:
                raise TimeoutError('shared model slot is occupied')
            time.sleep(1)
    try:
        (SLOT / 'owner').write_text('tot-engine-nodes #27\n')
        with socket.socket() as sock:
            sock.bind(('127.0.0.1', 8830))
            sock.listen()
            yield
    finally:
        (SLOT / 'owner').unlink(missing_ok=True)
        SLOT.rmdir()


def call(path, body=None, *, host='127.0.0.1', timeout=125):
    data = None if body is None else json.dumps(body).encode()
    request = Request(f'http://{host}:{PORT}/{path}', data,
                      {'Content-Type': 'application/json'})
    with urlopen(request, timeout=timeout) as response:
        return json.load(response)


def assert_free():
    for family, host in [(socket.AF_INET, '127.0.0.1'), (socket.AF_INET6, '::1')]:
        with socket.socket(family) as sock:
            sock.settimeout(1)
            assert sock.connect_ex((host, PORT)) != 0, (host, PORT, 'port in use')


def child(pid):
    rows = subprocess.check_output(['ps', '-ax', '-o', 'pid=,ppid='], text=True)
    children = [int(k) for k, p in map(str.split, rows.splitlines()) if int(p) == pid]
    assert len(children) == 1, children
    return children[0]


def assert_gone(pid):
    try:
        os.kill(pid, 0)
    except ProcessLookupError:
        return
    raise AssertionError(f'managed worker remains: {pid}')


@contextmanager
def engine(home, log):
    env = {k: v for k, v in os.environ.items() if not k.startswith('TOT_')}
    env.update(TOT_HOME=str(home), TOT_WORDS_PYTHON='', TOT_ENGINE_PORT=str(PORT),
               TOT_MODELS_DIR=str(ROOT / 'models'))
    with subprocess.Popen([ROOT / 'engine/run.sh'], env=env, stdout=log, stderr=log) as process:
        try:
            deadline = time.monotonic() + 120
            while True:
                try:
                    call('health', timeout=2)
                    break
                except (URLError, TimeoutError):
                    if time.monotonic() >= deadline or process.poll() is not None:
                        raise
                    time.sleep(0.1)
            yield process.pid
        finally:
            if process.poll() is None:
                process.terminate()
                try:
                    process.wait(timeout=10)
                except subprocess.TimeoutExpired:
                    process.kill()
                    raise
            assert process.returncode == 0, process.returncode


def main():
    PROOF.mkdir(exist_ok=True)
    for model in (BASE, TRIAL, NANO):
        assert (ROOT / 'models' / model / 'model.safetensors').is_file(), model
    with ExitStack() as stack:
        stack.enter_context(model_slot())
        assert_free()
        home = Path(stack.enter_context(TemporaryDirectory(prefix='real-settings-', dir=PROOF)))
        log = stack.enter_context((PROOF / 'real-settings-engine.log').open('w'))
        with engine(home, log) as pid:
            original = child(pid)
            settings = call('settings')
            assert settings['model'] == BASE
            assert {m['id'] for m in settings['models'] if m['trial']} == {TRIAL, NANO}
            text = {'text': 'I hate Terrance Malick.'}
            offer = call('suggest', text)
            assert offer['model'] == BASE and offer['suggestion'], offer
            print(f'E2B first-nonempty-line smoke: {offer}', flush=True)

            (home / 'samples').mkdir()
            (home / 'samples' / 'Prose.md').write_text('Waiters carry trays. Passengers drink tea.')
            Path(settings['prompt_path']).write_text('{{voice}}\n\n* * *\n\n{{draft}}')
            assert call('rescan', {})['texts'][0]['tokens'] > 0
            chosen = call('settings', {'model': TRIAL, 'temperature': 0, 'tokens': 8,
                                       'texts': [{'path': 'Prose.md', 'on': False, 'share': 0.5}]})
            assert child(pid) == original, 'settings update must not load the model'
            draft = {'text': 'The café was nearly empty by four. I put the wet umbrella '
                             'under my chair and watched the waiter'}
            preview = call('context', draft)
            assert preview['tokens'] > 0 and preview['settings']['max_tokens'] == 8
            assert ''.join(p['text'] for p in preview['parts']) == draft['text']
            offer = call('suggest', draft)
            assert offer['model'] == TRIAL and offer['suggestion'].startswith(' '), offer
            print(f'LFM exact leading space smoke: {offer}; context {preview["tokens"]} tokens', flush=True)
            assert_gone(original)
            trial = child(pid)
            assert trial != original
            # Cross-check the preview against the real worker tokenizer/usage.
            raw = call('v1/completions', {'prompt': draft['text'], 'max_tokens': 1}, host='[::1]')
            assert raw['usage']['prompt_tokens'] == preview['tokens'], raw
        assert_gone(trial)
        assert_free()
        with engine(home, log) as pid:
            restarted = child(pid)
            assert call('settings') == chosen
            offer = call('suggest', draft)
            assert offer['model'] == TRIAL and offer['suggestion'].startswith(' '), offer
            print(f'Restarted on persisted LFM: {offer}', flush=True)
        assert_gone(restarted)
        assert_free()
    print('Real settings proof passed; both ports and model-slot locks released.')


if __name__ == '__main__':
    main()
