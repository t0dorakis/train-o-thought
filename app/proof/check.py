"""Run from app/ after cargo build --release. No model or user draft; stale-response check uses a loopback fixture."""
import json
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path
from threading import Thread
import os
import time
import subprocess

work = Path('proof/work')
work.mkdir(exist_ok=True)


def key(t, name, **mods):
    return dict(t=t, type='key', name=name, **mods)


def typed(t, text):
    return dict(t=t, type='type', text=text, every=.02)


def run(name, initial, events, end, expected, ghost=None, snap=None, measured=None):
    draft, script, tree = (work / (name + ext) for ext in ('.md', '.json', '.tree'))
    draft.write_text(initial)
    script.write_text(json.dumps(dict(events=events)))
    result = subprocess.run(['target/release/train-o-thought', draft, '--fake-suggest', ' river',
                    '--script', script, '--at', str(end), '--tree', tree,
                    *(['--snap', snap] if snap else [])], check=True, stderr=subprocess.PIPE, text=True)
    if measured is not None:
        actual = [line.removeprefix('tot-event ') for line in result.stderr.splitlines()
                  if line.startswith('tot-event ')]
        assert actual == measured, (name, actual, measured)
    nodes = {n.get('key'): n for n in json.loads(tree.read_text())['elements']}
    assert nodes['editor']['text'] == draft.read_text() == expected, name
    assert nodes.get('ghost', {}).get('text') == ghost, name
    return nodes


run('partial', '', [typed(.1,'A'), typed(.49,' r')], .65, 'A r', 'iver')
run('undo', '', [typed(.1,'A'), key(.5,'Tab'), key(.6,'z',cmd=True)], .69, 'A')
run('dismiss', '', [typed(.1,'A'), key(.5,'Escape')], .9, 'A')
run('midline', 'AB', [key(.1,'Left'), typed(.2,'x')], .8, 'AxB')
run('move', '', [typed(.1,'AB'), key(.5,'Left')], .65, 'AB')
run('explicit', 'A', [key(.1,'Enter',cmd=True), key(.17,'Tab')], .2, 'A river')
run('eol', 'A\nB', [key(.1,'Left'), key(.15,'Left'), typed(.2,'x'), key(.6,'Tab')], .67, 'Ax river\nB')
n = run('scroll', 'A\n' * 48, [typed(.4,'B')], .9, 'A\n' * 48 + 'B', ' river')
assert 0 <= n['caret']['rect'][1] <= 240, n['caret']['rect']
assert 'debug' not in n
panel_events = [typed(.1, 'The train slows'), key(.7, 'd', cmd=True),
                dict(t=.8, type='click', key='slow-1'), key(.9, 'Enter', cmd=True)]
n = run('debug', '', panel_events, 1., 'The train slows', ' river', 'proof/debug.png')
assert n['editor']['focused']
assert n['fast-0']['color'] == n['slow-1']['color'] == '#e6e6e6ff'
assert n['slow-0']['color'] == n['fast-1']['color'] == '#5c5c5cff'
assert n['last-response']['text'] == 'slow  fake-b  0 ms'
assert [n[f'voice-{i}']['text'] for i in range(2)] == ['none', 'thesis']
assert [n[f'voice-{i}']['color'] for i in range(2)] == ['#5c5c5cff', '#e6e6e6ff']
n = run('voice', '', panel_events + [dict(t=1., type='click', key='voice-0')],
        1.1, 'The train slows', ' river')
assert [n[f'voice-{i}']['color'] for i in range(2)] == ['#e6e6e6ff', '#5c5c5cff']
n = run('hide', '', panel_events + [key(1., 'd', cmd=True), typed(1.1, '.')],
        1.15, 'The train slows.')
assert 'debug' not in n
sentence = 'We were walking at the river.'
move = dict(t=.2, type='move', x=282, y=126)
click = dict(t=.4, type='click', x=282, y=126)
n = run('hover', sentence, [move], .3, sentence)
x,y,w,h = n['word-underline']['rect']
assert abs(x-261.6)<1 and abs(w-71.4)<1 and h==1
opened = [move,click]
n = run('words', sentence, opened, 1.6, sentence, snap='proof/words.png')
assert [n[f'label-{i}']['text'] for i in range(6)] == ['walking','waiting','standing','sitting','first light','the pale edge']
assert [n[f'index-{i}']['text'] for i in range(6)] == ['2%','16%','3%','.4%','~','~']
down = opened + [key(.6,'Down')]
run('keep',sentence,down+[key(.8,'Enter')],1.1,sentence.replace('walking','waiting'))
run('restore',sentence,down+[key(.8,'Escape')],1.1,sentence)
n = run('surprise',sentence,[key(.3,'p',cmd=True)],1.,sentence,snap='proof/surprise.png')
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
run('measure-slow', '', fast + [key(.5, 'Enter', cmd=True), key(.8, 'Escape')], .9, 'A',
    measured=[display, 'feedback fake-1 superseded 183', 'displayed fake-2',
              'feedback fake-2 escape 283'])
run('measure-word', sentence, [key(.1, 'Enter', cmd=True), click], .65, sentence,
    measured=[display, 'feedback fake-1 superseded 283'])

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
        draft.write_text('AB')
        script.write_text(json.dumps(dict(events=[key(.1, 'Enter', cmd=True), key(.3, 'Left')])))
        subprocess.run(['target/release/train-o-thought', draft, '--realtime', '--script', script,
                        '--at', '1', '--tree', tree], check=True,
                       env=dict(os.environ, TOT_ENGINE_URL=f'http://127.0.0.1:{server.server_port}'))
    finally:
        server.shutdown()
        thread.join()
assert requests == [('/suggest', {'text': 'AB', 'tier': 'slow'})], requests
nodes = {n.get('key'): n for n in json.loads(tree.read_text())['elements']}
assert 'ghost' not in nodes and nodes['editor']['selection'] == [1, 1]
print('33 headless checks passed')
