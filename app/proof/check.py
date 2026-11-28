"""Run from app/ after cargo build --release. No model or user draft; stale-response check uses a loopback fixture."""
import json
from context_fixture import context_fixture
from tempfile import TemporaryDirectory
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path
from threading import Thread
import os
import time
import subprocess

work = Path(os.environ.get('TOT_PROOF_DIR', 'proof/work'))
work.mkdir(parents=True, exist_ok=True)


def key(t, name, **mods):
    return dict(t=t, type='key', name=name, **mods)


def typed(t, text):
    return dict(t=t, type='type', text=text, every=.02)


def run(name, initial, events, end, expected, ghost=None, snap=None, measured=None,
        realtime=False, rendered=None, fake=' river', env=None, inspecting=False, size=None,
        stderr_contains=None, tab_timing=False, video=None):
    env = dict(os.environ) if env is None else env.copy()
    isolated = TemporaryDirectory(dir=work)
    env.setdefault('TOT_HOME', str(Path(isolated.name).resolve()))
    draft, script, tree = (work / (name + ext) for ext in ('.md', '.json', '.tree'))
    draft.write_text(initial)
    script.write_text(json.dumps(dict(events=events)))
    result = subprocess.run(['target/release/train-o-thought', draft,
                    *(['--fake-suggest', fake] if fake is not None else []),
                    '--script', script, '--at', str(end), '--tree', tree,
                    *(['--snap', snap] if snap else []), *(['--realtime'] if realtime else []),
                    *(['--size', size] if size else []),
                    *(['--video', video, '--fps', '24', '--duration', str(end)] if video else [])],
                    stderr=subprocess.PIPE, text=True, env=env)
    assert result.returncode == 0, f'{name}: exit {result.returncode}\n{result.stderr}'
    if stderr_contains is not None:
        assert stderr_contains in result.stderr, (name, result.stderr)
    if tab_timing:
        lines = [line for line in result.stderr.splitlines() if line.startswith('tot-sound tab-to-buffer ')]
        assert len(lines) == 2 and all(float(line.split()[2]) < 15 for line in lines), result.stderr
        print('\n'.join(lines))
    readiness = [f'tot-grammar-ready voice={json.dumps(e["name"].split(":", 1)[1])} at={e["t"]:.3f}'
                 for e in events if e.get('type') == 'mark' and e['name'].startswith('grammar-ready:')]
    actual_readiness = [line for line in result.stderr.splitlines() if line.startswith('tot-grammar-ready ')]
    assert actual_readiness == readiness, (name, readiness, result.stderr)
    if measured is not None:
        actual = [line.removeprefix('tot-event ') for line in result.stderr.splitlines()
                  if line.startswith('tot-event ')]
        assert actual == measured, (name, actual, measured)
    nodes = {n.get('key'): n for n in json.loads(tree.read_text())['elements']}
    assert draft.read_text() == expected, (name, draft.read_text())
    if inspecting:
        assert 'editor' not in nodes and 'context-view' in nodes, name
    else:
        assert 'context-view' not in nodes, name
        assert nodes['editor']['text'] == (expected if rendered is None else rendered), name
    assert nodes.get('ghost', {}).get('text') == ghost, name
    return nodes


# Inspection is read-only, round-trips the same caret, and retires a visible ghost once.
open_dot = dict(t=.5, type='click', key='context-dot')
close_dot = dict(t=.7, type='click', key='context-dot')
n = run('context-hide-ghost', '', [typed(.1, 'A'), open_dot, typed(.55, 'X')], .65, 'A',
        inspecting=True, measured=['displayed fake-1', 'feedback fake-1 superseded 183'])
assert n['context-status']['text'] == 'context unavailable'
n = run('context-resume', 'AB', [key(.1, 'Left'), key(.3, 'i', cmd=True),
                                typed(.4, 'X'), close_dot, typed(.8, 'z')], .9, 'AzB')
assert n['editor']['selection'] == [2, 2]  # The replay's typing only reaches a focused editor.

def press(t, target):
    return dict(t=t, type='click', key=target)


def drag(t, node, dx, dy=0):
    x, y, width, height = node['rect']
    return dict(t=t, type='drag', x=x + min(width / 2, 20), y=y + height / 2,
                dx=dx, dy=dy, dur=.25)


# Replay the live seam. 8818 is the dedicated #28 proof port; CI can use ephemeral ports.
port = int(os.environ.get('TOT_CONTEXT_PROOF_PORT', 0))
draft = 'Rain falls across the tracks.'
for size in ('1080x720', '390x720'):
    name = f'context-{size}'
    with TemporaryDirectory(dir=work) as directory:
        home = Path(directory).resolve()
        with context_fixture(home, port) as (url, state, requests):
            env = dict(os.environ, TOT_ENGINE_URL=url, TOT_HOME=str(home), TOT_PROOF_SOUND='no-device')
            n = run(name + '-dark', draft, [key(.15, 'd', cmd=True)], .2, draft, size=size,
                    env=env, snap=work / f'{name}-dark.png')
            assert n['context-mark']['rect'][2:] == [8, 8]
            assert n['context-mark']['fill'] == '#e6e6e6ff' and n['ground']['fill'] == '#000000ff'
            assert 'debug' not in n and 'grammar-0' not in n
            inspect = [key(.15, 'Left'), dict(open_dot, t=.28)]
            n = run(name + '-white', draft, inspect, .65, draft, realtime=True, fake=None,
                    env=env, inspecting=True, size=size, snap=work / f'{name}-white.png')
            assert n['context-mark']['fill'] == '#000000ff' and n['ground']['fill'] == '#ffffffff'
            assert n['context-ghost']['text'] == 'stayed just above the water.'
            assert n['budget-total']['text'] == '18 tokens' and 'budget-note' in n
            assert n['text-tokens-1']['text'] == '8 tokens'
            original_position = n['node-text:ferry.md']['rect'][:2]
            assert requests[0] == ('/settings', None) and len(requests) == 3, requests
            assert ('/context', {'text': draft[:-1]}) in requests
            assert ('/suggest', {'text': draft[:-1], 'tier': 'fast'}) in requests
            assert not any(path in ('/displayed', '/feedback') for path, _ in requests)
            move_text = drag(.7, n['move-text:ferry.md'], 10, 4)
            share_text = drag(1.12, n['text-share-1'], 83)
            settings = [move_text, press(1.02, 'text-on-1'), share_text,
                        press(1.55, 'model-1'), press(1.7, 'temperature-3'), press(1.85, 'tokens-12')]
            if size == '390x720':
                # Same graph in a vertical flow; wheel up off-screen nodes before key-based clicks.
                settings.insert(3, dict(t=1.44, type='wheel', x=230, y=450, dy=-180))
            if size == '1080x720':
                settings.extend([press(2., 'grammar-1'), press(2.15, 'sound-0'), press(2.3, 'surprise-1')])
            files = [press(2.5, 'open-prompt'), typed(2.7, '\nEnd.'), press(3., 'context-dot'),
                     press(3.4, 'add-text'), typed(3.6, 'The lights stayed on.'), press(4.2, 'context-dot')]
            if size == '390x720':
                files.insert(3, dict(t=3.25, type='wheel', x=230, y=450, dy=180))
            events = inspect + settings + files + [press(4.65, 'context-dot'), typed(4.85, '!'), key(5., 'Left')]
            requests.clear()
            n = run(name + '-journey', draft, events, 5.85, draft[:-1] + '!.',
                    realtime=True, fake=None, env=env, size=size,
                    snap=work / f'{name}-journey.png',
                    video=work / f'{name}-journey.mp4' if os.environ.get('TOT_PROOF_VIDEO') else None)
            assert n['editor']['selection'] == [len(draft) - 1] * 2, n['editor']
            if size == '1080x720':
                assert 'surprise-5' in n  # White-view switch drives the real writing overlay.
            assert (home / 'prompt.md').read_text().endswith('{{draft}}\nEnd.'), (home / 'prompt.md').read_text()
            assert (home / 'samples/text-1.md').read_text() == 'The lights stayed on.'
            assert [path for path, _ in requests].count('/rescan') >= 3
            assert state['model'] == 'LFM2.5-2.6B-Base' and state['tokens'] == 12 and state['temperature'] == .6, state
            winter = next(t for t in state['texts'] if t['path'] == 'winter.txt')
            assert winter['on'] and .30 < winter['share'] < .72, winter
            prefs = json.loads((home / '.train-o-thought/app.json').read_text())
            assert prefs['positions']['text:ferry.md'] == [10., 4.]
            n = run(name + '-restored', draft, inspect, .65, draft, realtime=True, fake=None,
                    env=env, inspecting=True, size=size, snap=work / f'{name}-restored.png')
            assert n['model-1']['text'].startswith('●')
            assert n['node-text:ferry.md']['rect'][:2] == [original_position[0] + 10, original_position[1] + 4]
            assert n['temperature-3']['color'] == '#000000ff' and n['tokens-12']['color'] == '#000000ff'
            if size == '1080x720':
                assert prefs['grammar'] and prefs['surprise'] and not prefs['sound']
                assert all(n[k]['color'] == '#000000ff' for k in ('grammar-1', 'sound-0', 'surprise-1'))
            if size == '1080x720':
                for folder in ('fable-250', 'thesis'):
                    path = home / 'samples' / folder
                    path.mkdir()
                    (path / 'voice.md').write_text(f'Sample from {folder}.')
                requests.clear()
                # Reopen and save an existing sample; its rescan also discovers new nested files.
                more = inspect + [press(.7, 'open-text-0'), typed(.9, ' Again.'), press(1.25, 'context-dot')]
                n = run(name + '-duplicate-names', draft, more, 1.7, draft, realtime=True,
                        fake=None, env=env, size=size, inspecting=True)
                assert n['move-text:fable-250/voice.md']['text'] == 'fable-250'
                assert n['move-text:thesis/voice.md']['text'] == 'thesis'
                assert (home / 'samples/ferry.md').read_text().endswith(' Again.')
            print(f'{size}: context graph, live preview, settings, Markdown edits and caret restore passed')

run('partial', '', [typed(.1,'A'), typed(.49,' r')], .65, 'A r', 'iver')
run('undo', '', [typed(.1,'A'), key(.5,'Tab'), key(.6,'z',cmd=True)], .69, 'A')
run('dismiss', '', [typed(.1,'A'), key(.5,'Escape')], .9, 'A')
run('midline', 'AB', [key(.1,'Left'), typed(.2,'x')], .8, 'AxB')
run('move', '', [typed(.1,'AB'), key(.5,'Left')], .65, 'AB')
run('eol', 'A\nB', [key(.1,'Left'), key(.15,'Left'), typed(.2,'x'), key(.6,'Tab')], .67, 'Ax river\nB')
n = run('scroll', 'A\n' * 48, [typed(.4,'B')], .9, 'A\n' * 48 + 'B', ' river')
assert 0 <= n['caret']['rect'][1] <= 240, n['caret']['rect']
assert 'debug' not in n
# Sound settings live in the white view, and never change typing or Tab behavior.
sound_panel = [key(.1, 'i', cmd=True)]
sound_off = press(.2, 'sound-0')
sound_on = press(.3, 'sound-1')
close_sound = press(.35, 'context-dot')
sound_keys = [typed(.52, 'A trainx'), key(.78, 'Backspace'), key(.88, 'Enter'),
              typed(1., 'Again.'), key(1.42, 'Tab')]
for mode, switch in [('default', []), ('off', [sound_off]), ('no-device', [sound_off, sound_on])]:
    no_device = mode == 'no-device'
    expected = 'A train\nAgain. The lights went out.'
    n = run('sound-' + mode, '', sound_panel + switch + [close_sound] + sound_keys, 1.55, expected,
            fake=' The lights went out.',
            env=dict(os.environ, TOT_PROOF_SOUND='no-device') if no_device else None,
            realtime=no_device, stderr_contains='tot-sound no output device' if no_device else None)
    assert n['editor']['selection'] == [len(expected)] * 2
print('Sound checks passed (same typing and Tab acceptance when on, muted or without a device)')

# Optional real Core Audio timing; normal replay does not require an audio device.
if os.environ.get('TOT_PROOF_TAB_LATENCY') == '1':
    accepted = ' river'
    events = [typed(.4, 'A'), key(.82, 'Tab'), key(1., 'i', cmd=True), sound_off | {'t': 1.1},
              press(1.2, 'context-dot'), typed(1.3, '.'), key(1.72, 'Tab'), key(1.85, 'i', cmd=True),
              sound_on | {'t': 2.}, press(2.1, 'context-dot'), typed(2.6, '.'), key(3.03, 'Tab')]
    run('sound-live', '', events, 3.5, 'A river. river. river', fake=accepted,
        realtime=True, env=dict(os.environ, TOT_PROOF_SOUND='live'), tab_timing=True)

sentence = 'We were walking at the river.'
move = dict(t=.2, type='move', x=282, y=126)
click = dict(t=.4, type='click', x=282, y=126)
n = run('hover', sentence, [move], .3, sentence)
x,y,w,h = n['word-underline']['rect']
assert abs(x-261.6)<1 and abs(w-71.4)<1 and h==1
opened = [move,click]
n = run('words', sentence, opened, 1.6, sentence, snap=work / 'words.png')
assert [node['text'] for k, node in n.items() if k and k.startswith('label-')] == [
    'walking', 'waiting', 'standing', 'sitting']
assert [node['text'] for k, node in n.items() if k and k.startswith('index-')] == [
    '2%', '16%', '3%', '.4%']
down = opened + [key(.6,'Down')]
run('keep',sentence,down+[key(.8,'Enter')],1.1,sentence.replace('walking','waiting'))
run('restore',sentence,down+[key(.8,'Escape')],1.1,sentence)
n = run('surprise',sentence,[key(.3,'p',cmd=True)],1.,sentence,snap=work / 'surprise.png')
assert n['surprise-19']['text'] == '50%'
run('word-undo',sentence,down+[key(.8,'Enter'),key(.95,'z',cmd=True)],1.1,sentence)
run('word-type',sentence,down+[typed(.8,'x')],1.,'We were waxlking at the river.')
run('choice-click',sentence,opened+[dict(t=.8,type='click',key='choice-2')],1.,sentence.replace('walking','standing'))
n = run('direct-click',sentence,[click],.6,sentence)
assert 'word-list' in n
n = run('drag-word',sentence,[dict(t=.2,type='drag',x=282,y=126,dx=50,dur=.3)],.7,sentence)
assert 'word-list' not in n and n['editor']['selection'] == [10,15]
n = run('outside',sentence,down+[dict(t=.8,type='click',x=590,y=150)],1.,sentence)
assert 'word-list' not in n
n = run('unicode', 'Über déjà-vu', [dict(t=.3,type='click',x=263,y=126)], .6, 'Über déjà-vu')
assert n['label-0']['text'] == 'déjà-vu'
# Fixed 60 Hz replay clock: check duration as well as ordering and cardinality.
fast = [typed(.1, 'A')]
display = 'displayed fake-1'
for name, action, expected, feedback in [
    ('tab', key(.5, 'Tab'), 'A river', 'tab 183'),
    ('typed', typed(.5, ' river'), 'A river', 'typed 283'),
    ('escape', key(.5, 'Escape'), 'A', 'escape 183'),
    ('deviated', typed(.5, 'X'), 'AX', 'deviated 183'),
    ('caret', key(.5, 'Left'), 'A', 'deviated 183'),
]:
    run('measure-' + name, '', fast + [action], .65, expected,
        measured=[display, 'feedback fake-1 ' + feedback])
run('measure-word', sentence[:-1], [typed(.1, '.'), move, click], .65, sentence,
    measured=[display, 'feedback fake-1 superseded 83'])

run('measure-blur', '', fast + [dict(t=.5, focus=False)], .7, 'A',
    measured=[display, 'feedback fake-1 superseded 183'])
run('measure-quit', '', fast + [dict(t=.5, quit_request=True)], .7, 'A',
    measured=[display, 'feedback fake-1 superseded 167'])

# Exercise the real background request/cancellation path, not just the debounce.
# This isolated HTTP fixture returns a non-empty offer after the writer has moved.
requests = []
class LateReply(BaseHTTPRequestHandler):
    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers['Content-Length'])))
        requests.append((self.path, body))
        if self.path == '/suggest':
            time.sleep(.45)
            self.send_response(200)
            self.end_headers()
            self.wfile.write(b'{"id":"stale","suggestion":" river","model":"stub","ms":450}')
        else:
            self.send_response(204)
            self.end_headers()

    def log_message(self, *args):
        pass

with HTTPServer(('127.0.0.1', 0), LateReply) as server:
    thread = Thread(target=server.serve_forever)
    thread.start()
    try:
        draft, script, tree = [work / ('measure-stale' + ext) for ext in ('.md', '.json', '.tree')]
        draft.write_text('A')
        script.write_text(json.dumps(dict(events=[typed(.1, 'B'), key(.5, 'Left')])))
        subprocess.run(['target/release/train-o-thought', draft, '--realtime', '--script', script,
                        '--at', '1', '--tree', tree], check=True,
                       env=dict(os.environ, TOT_ENGINE_URL=f'http://127.0.0.1:{server.server_port}'))
    finally:
        server.shutdown()
        thread.join()
assert requests == [('/suggest', {'text': 'AB', 'tier': 'fast'})], requests
nodes = {n.get('key'): n for n in json.loads(tree.read_text())['elements']}
assert 'ghost' not in nodes and nodes['editor']['selection'] == [1, 1]
print('Headless editor checks passed (completion, lifecycle, word choice and surprise)')

# An explicit script mark waits for the real Harper check, independent of CPU timing.
def grammar(name, initial, events, end, expected=None, **kwargs):
    return run('grammar-' + name, initial, events, end, initial if expected is None else expected,
               fake='', **kwargs)


def ready(t):
    return dict(t=t, type='mark', name='grammar-ready:')

def marks(nodes):
    return {tuple(map(int, k.split('-')[2:4])) for k in nodes if k and k.startswith('grammar-mark-')}

def press(t, target):
    return dict(t=t, type='click', key=target)

errors = 'This is an test. Their is a problem with the the car.'
original = errors + '\n'
fixed = original.replace('an test', 'a test')
expected_marks = {(8, 10), (17, 22), (41, 48)}
on = [key(.1, 'g', cmd=True)]
assert not marks(grammar('default-off', original, [], .25))
checked = on + [ready(.7)]
panel_on = [key(.1, 'i', cmd=True), press(.25, 'grammar-1'), press(.4, 'context-dot'), ready(1.)]
assert marks(grammar('switch-on', original, panel_on, 1.1)) == expected_marks
assert not marks(grammar('switch-off', original, panel_on + [key(1.1, 'i', cmd=True),
                         press(1.2, 'grammar-0'), press(1.3, 'context-dot')], 1.4))
assert not marks(grammar('shortcut-off', original, checked + [key(.8, 'g', cmd=True)], 1.))
assert not marks(grammar('caret-line', errors, checked, .8))
assert marks(grammar('caret-leaves', errors, checked + [key(.8, 'Enter'), ready(1.5)], 1.6,
                     original)) == expected_marks
assert not marks(grammar('caret-returns', original, checked + [key(.8, 'Up')], 1.))

n = grammar('spans', original, on + [key(.2, 'p', cmd=True), ready(1.)], 1.1)
assert marks(n) == expected_marks and 'surprise-8' in n
assert n['grammar-mark-8-10-0']['rect'][3] == 1.
multilingual = ('Über den Fluss geht sie zu Fuß, und es ist noch dunkel.\n\n'
                + errors + '\n\n```\nThis is an test.\n```\n')
start = len(multilingual[:multilingual.index(errors)].encode())
assert marks(grammar('language-and-markdown', multilingual, checked, .8)) == {
    (start + a, start + b) for a, b in expected_marks
}

open_fix = checked + [dict(t=1.5, type='click', x=272, y=126)]
n = grammar('open', original, open_fix, 1.7)
assert n['grammar-message']['text'] == 'incorrect indefinite article.'
assert [n[f'label-{i}']['text'] for i in range(2)] == ['a', 'an']
assert n['label-1']['color'] == '#e6e6e6ff'
assert 'word-underline' not in grammar('dotted-hover', original,
                                     checked + [dict(t=1.5, type='move', x=272, y=126)], 1.7)
preview_fix = open_fix + [key(1.8, 'Down')]
grammar('preview', original, preview_fix, 2.0, rendered=fixed)
grammar('escape', original, preview_fix + [key(2.1, 'Escape')], 2.3)
grammar('unchanged-enter', original, open_fix + [key(1.8, 'Enter')], 2.0)
keep_fix = preview_fix + [key(2.1, 'Enter')]
grammar('enter', original, keep_fix, 2.3, fixed)
grammar('undo', original, keep_fix + [key(2.4, 'z', cmd=True)], 2.65)
grammar('click', original, open_fix + [press(1.8, 'choice-0')], 2.0, fixed)
print('Harper grammar headless checks passed')
