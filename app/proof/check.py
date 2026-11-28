"""Run from app/ after cargo build --release. No model or user draft; stale-response check uses a loopback fixture."""
import json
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
        stderr_contains=None, tab_timing=False):
    draft, script, tree = (work / (name + ext) for ext in ('.md', '.json', '.tree'))
    draft.write_text(initial)
    script.write_text(json.dumps(dict(events=events)))
    result = subprocess.run(['target/release/train-o-thought', draft,
                    *(['--fake-suggest', fake] if fake is not None else []),
                    '--script', script, '--at', str(end), '--tree', tree,
                    *(['--snap', snap] if snap else []), *(['--realtime'] if realtime else []),
                    *(['--size', size] if size else [])],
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
    assert draft.read_text() == expected, name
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

# Exercise the HTTP contract through the actual app request, with no model or private voice.
context_requests = []
voice_text = ('Some mornings the water was still enough to mirror every window.\n'
              'Then the first train came through, and the birds lifted from the reeds.')


class ContextFixture(BaseHTTPRequestHandler):
    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers['Content-Length'])))
        context_requests.append((self.path, body))
        if self.path != '/context':
            self.send_error(404)
            return
        parts = [dict(chars=60, tokens=12), dict(chars=9, tokens=3), dict(chars=4, tokens=1)]
        self.send_response(200)
        self.end_headers()
        self.wfile.write(json.dumps(dict(voice_text=voice_text, parts=parts, model='fixture')).encode())

    def log_message(self, *args):
        pass


with HTTPServer(('127.0.0.1', 0), ContextFixture) as server:
    thread = Thread(target=server.serve_forever)
    thread.start()
    try:
        env = dict(os.environ, TOT_ENGINE_URL=f'http://127.0.0.1:{server.server_port}')
        draft = 'Rain falls across the tracks.'
        for size in ('1080x720', '390x720'):
            n = run(f'context-dark-{size}', draft, [], .1, draft, size=size,
                    snap=work / f'context-dark-{size}.png')
            assert n['context-mark']['rect'][2:] == [8, 8]
            assert n['context-mark']['fill'] == '#e6e6e6ff' and n['ground']['fill'] == '#000000ff'
            n = run(f'context-white-{size}', draft, [key(.1, 'Left'), open_dot], 1., draft,
                    realtime=True, fake=None, env=env, inspecting=True, size=size,
                    snap=work / f'context-white-{size}.png')
            assert n['context-mark']['fill'] == '#000000ff' and n['ground']['fill'] == '#ffffffff'
            assert n['context-voice-text']['text'] == voice_text
            assert [n[f'context-node-{i}']['text'] for i in range(5)] == [
                'voice', '* * *', 'draft', 'model', 'ghost']
            widths = [n[f'context-share-{i}']['rect'][2] for i in range(3)]
            assert abs(widths[0] / sum(widths) - .75) < .01, widths
    finally:
        server.shutdown()
        thread.join()
assert context_requests == [('/context', {'text': draft[:-1]})] * 2, context_requests
print('Context inspection checks passed (dot, shortcut, HTTP snapshot, graph and caret restore)')

run('partial', '', [typed(.1,'A'), typed(.49,' r')], .65, 'A r', 'iver')
run('undo', '', [typed(.1,'A'), key(.5,'Tab'), key(.6,'z',cmd=True)], .69, 'A')
run('dismiss', '', [typed(.1,'A'), key(.5,'Escape')], .9, 'A')
run('midline', 'AB', [key(.1,'Left'), typed(.2,'x')], .8, 'AxB')
run('move', '', [typed(.1,'AB'), key(.5,'Left')], .65, 'AB')
run('eol', 'A\nB', [key(.1,'Left'), key(.15,'Left'), typed(.2,'x'), key(.6,'Tab')], .67, 'Ax river\nB')
n = run('scroll', 'A\n' * 48, [typed(.4,'B')], .9, 'A\n' * 48 + 'B', ' river')
assert 0 <= n['caret']['rect'][1] <= 240, n['caret']['rect']
assert 'debug' not in n
panel_events = [typed(.1, 'The train slows'), key(.7, 'd', cmd=True),
                dict(t=.8, type='click', key='fast-1'), typed(.9, '.')]
n = run('debug', '', panel_events, 1.2, 'The train slows.', ' river', work / 'debug.png')
assert n['editor']['focused']
assert n['caret']['rect'][2] == 2.
assert n['fast-0']['color'] == '#5c5c5cff' and n['fast-1']['color'] == '#e6e6e6ff'
assert n['last-response']['text'] == 'fake-b  0 ms'
assert not any(k and k.startswith('slow-') for k in n)
assert [n[f'voice-{i}']['text'] for i in range(2)] == ['none', 'thesis']
assert [n[f'voice-{i}']['color'] for i in range(2)] == ['#5c5c5cff', '#e6e6e6ff']
n = run('voice', '', panel_events + [dict(t=1.3, type='click', key='voice-0')],
        1.4, 'The train slows.', ' river')
assert [n[f'voice-{i}']['color'] for i in range(2)] == ['#e6e6e6ff', '#5c5c5cff']
n = run('hide', '', panel_events + [key(1.3, 'd', cmd=True), typed(1.4, 'X')],
        1.45, 'The train slows.X')
assert 'debug' not in n

# Use the same input and check both saved text and caret in all three states.
sound_panel = [key(.1, 'd', cmd=True)]
sound_off = dict(t=.2, type='click', key='sound-0')
sound_on = dict(t=.3, type='click', key='sound-1')
sound_keys = [typed(.4, 'A trainx'), key(.62, 'Backspace'), key(.72, 'Enter'),
              typed(.8, 'Again.'), key(1.22, 'Tab')]
for mode, toggle_keys, selected in [('default', [], 1), ('off', [sound_off], 0),
                                    ('no-device', [sound_off, sound_on], 1)]:
    no_device = mode == 'no-device'
    expected = 'A train\nAgain. The lights went out.'
    n = run('sound-' + mode, '', sound_panel + toggle_keys + sound_keys, 1.34, expected,
            fake=' The lights went out.',
            env=dict(os.environ, TOT_PROOF_SOUND='no-device') if no_device else None,
            realtime=no_device, stderr_contains='tot-sound no output device' if no_device else None)
    assert [n[f'sound-{i}']['text'] for i in range(2)] == ['off', 'on']
    assert n[f'sound-{selected}']['color'] == '#e6e6e6ff'
    assert n[f'sound-{1 - selected}']['color'] == '#5c5c5cff'
    assert n['editor']['focused'] and n['editor']['selection'] == [len(expected)] * 2
print('Sound panel checks passed (same typing and Tab acceptance when on, muted or without a device)')

# Opt into real Core Audio timing: the standard replay does not require an audio device
# or depend on its buffer size. This probe must receive exactly the two unmuted accepts.
if os.environ.get('TOT_PROOF_TAB_LATENCY') == '1':
    accepted = ' river'
    events = sound_panel + [typed(.4, 'A'), key(.82, 'Tab'),
                            dict(sound_off, t=1.1), typed(1.3, '.'), key(1.72, 'Tab'),
                            dict(sound_on, t=2.), key(2.2, 'Escape'), key(2.4, 'Tab'),
                            typed(2.6, '.'), key(3.03, 'Tab')]
    run('sound-live', '', events, 3.5, 'A river. river. river', ghost=accepted, fake=accepted,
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
print('Headless editor checks passed (completion, lifecycle, debug panel, word choice and surprise)')

# Fake suggestions still use the real Harper workers. A script mark is a barrier for
# the current voice and document, not a delay or a retry of the replay.
samples = work / 'grammar-samples'
(samples / 'thesis/nested').mkdir(parents=True, exist_ok=True)
(samples / 'other').mkdir(exist_ok=True)
(samples / 'thesis/nested/sample.txt').write_text('Voicelith')
(samples / 'other/sample.md').write_text('Zorquindle')
(samples / 'loose.md').write_text('Plixendra')
grammar_env = dict(os.environ, TOT_SAMPLES=str(samples.resolve()))

def grammar(name, initial, events, end, expected=None, delay_ms=0, **kwargs):
    env = dict(grammar_env, TOT_PROOF_GRAMMAR_DELAY_MS=str(delay_ms))
    return run('grammar-' + name, initial, events, end, initial if expected is None else expected,
               fake='', env=env, **kwargs)

def ready(t, voice='thesis'):
    return dict(t=t, type='mark', name=f'grammar-ready:{voice}')

def marks(nodes):
    return {tuple(map(int, k.split('-')[2:4])) for k in nodes if k and k.startswith('grammar-mark-')}

def press(t, target):
    return dict(t=t, type='click', key=target)

errors = 'This is an test. Their is a problem with the the car.'
original = errors + '\n'
fixed = original.replace('an test', 'a test')
expected_marks = {(8, 10), (17, 22), (41, 48)}
on = [key(.1, 'g', cmd=True)]
panel = [key(.1, 'd', cmd=True)]
assert not marks(grammar('default-off', original, panel, .25))
panel_on = panel + [press(.25, 'grammar-1'), ready(1.)]
checked = on + [ready(.7)]
n = grammar('panel-on', original, panel_on, 1.1)
assert marks(n) == expected_marks and n['grammar-1']['color'] == '#e6e6e6ff'
n = grammar('panel-off', original, panel_on + [press(1.1, 'grammar-0')], 1.2)
assert not marks(n) and n['grammar-0']['color'] == '#e6e6e6ff'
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

voice_doc = 'I met Voicelith, Zorquindle and Plixendra.\n'
voice_on = on + [key(.2, 'd', cmd=True), ready(1.5)]
def voice_marks(nodes):
    return {voice_doc[a:b] for a, b in marks(nodes)}

# The worker alone takes longer than the old 1.5 s capture. Keep the old capture time.
n = grammar('active-voice', voice_doc, voice_on, 1.5, delay_ms=1600, realtime=True)
assert voice_marks(n) == {'Zorquindle', 'Plixendra'}, voice_marks(n)
n = grammar('voice-change', voice_doc, voice_on + [press(1.55, 'voice-0'), ready(2.25, 'none')], 2.9)
assert voice_marks(n) == {'Voicelith', 'Zorquindle', 'Plixendra'}, voice_marks(n)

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
print('19 Harper grammar headless checks passed')
