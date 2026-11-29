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

from replay import key, run, typed, work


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
            assert n['trial-text']['text'] == 'stayed just above the water.' and n['trial-seed']['text'] == 'I hate Terrance Malick.'
            assert n['budget-total']['text'] == '18 / 131,072 tokens' and 'budget-note' in n
            assert n['budget-fill']['rect'][2] == 2  # A tiny share of the window stays visible.
            assert n['text-tokens-1']['text'] == '8 tokens'
            original_position = n['node-text:ferry.md']['rect'][:2]
            assert ('/settings', None) in requests and ('/models', None) in requests
            assert len(requests) == 4, requests
            assert ('/context', {'text': draft[:-1]}) in requests
            assert ('/suggest', {'text': 'I hate Terrance Malick.', 'tier': 'fast'}) in requests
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
            assert next(t for t in state['texts'] if t['path'] == 'text-1.md')['on']
            winter = next(t for t in state['texts'] if t['path'] == 'winter.txt')
            assert winter['on'] and .30 < winter['share'] < .72, winter
            prefs = json.loads((home / '.train-o-thought/app.json').read_text())
            assert prefs['positions']['text:ferry.md'] == [10., 4.]
            n = run(name + '-restored', draft, inspect, .65, draft, realtime=True, fake=None,
                    env=env, inspecting=True, size=size, snap=work / f'{name}-restored.png')
            assert n['model-1']['text'].startswith('●') and n['model-1']['text'].endswith(' · new')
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

# Explicit model installs do not select a model until the writer presses its installed row.
for size in ('1080x720', '390x720'):
    with TemporaryDirectory(dir=work) as directory:
        home = Path(directory).resolve()
        with context_fixture(home, models=True) as (url, state, requests):
            env = dict(os.environ, TOT_ENGINE_URL=url, TOT_HOME=str(home), TOT_PROOF_SOUND='no-device')
            def model_view(phase, actions, end):
                return run(f'models-{size}-{phase}', draft, [key(.2, 'i', cmd=True), *actions], end,
                           draft, realtime=True, fake=None, env=env, inspecting=True, size=size,
                           snap=work / f'models-{size}-{phase}.png')

            n = model_view('available', [], .65)
            assert n['model-0']['text'].startswith('●') and n['model-2']['text'].startswith('↓')
            assert 'diffusion · Dream 7B' in n['model-4']['text'] and 'words · Gemma E2B' in n['model-3']['text']
            get = [press(.65, 'model-2')]
            n = model_view('downloading', get, .97)
            assert n['model-2']['text'].startswith('…') and n['model-progress-2']['rect'][2] > 20
            assert ('/models/download', {'id': 'nano-imp-1b-4bit'}) in requests
            assert state['model'] == 'gemma-4-E2B-4bit'
            n = model_view('installed', [press(.65, 'model-2')], 1.02)
            assert n['model-2']['text'].startswith('●') and 'model-delete-2' in n
            assert state['model'] == 'nano-imp-1b-4bit'
            n = model_view('confirm', [press(.65, 'model-delete-2')], .9)
            assert n['model-delete-2']['text'] == '×?' and n['model-2']['text'].startswith('●')
            assert not any(path == '/models/delete' for path, _ in requests)
            n = model_view('removed', [press(.65, 'model-delete-2'), press(.85, 'model-delete-2')], 1.15)
            assert n['model-2']['text'].startswith('↓') and 'model-delete-2' not in n
            assert ('/models/delete', {'id': 'nano-imp-1b-4bit'}) in requests
            n = model_view('retry', [press(.65, 'model-3')], 1.6)
            assert n['model-3']['text'].startswith('↓') and 'interrupted' in n['model-error']['text']
            n = model_view('words-installed', [press(.65, 'model-3')], 1.6)
            assert n['model-3']['text'].startswith('○') and 'model-delete-3' in n
            print(f'{size}: model catalog, download progress, selection, confirmed deletion and retry passed')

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

with TemporaryDirectory(dir=work) as home, HTTPServer(('127.0.0.1', 0), LateReply) as server:
    thread = Thread(target=server.serve_forever)
    thread.start()
    try:
        draft, script, tree = [work / ('measure-stale' + ext) for ext in ('.md', '.json', '.tree')]
        draft.write_text('A')
        script.write_text(json.dumps(dict(events=[typed(.1, 'B'), key(.5, 'Left')])))
        subprocess.run(['target/release/train-o-thought', draft, '--realtime', '--script', script,
                        '--at', '1', '--tree', tree], check=True,
                       env=dict(os.environ, TOT_HOME=str(Path(home).resolve()),
                                TOT_ENGINE_URL=f'http://127.0.0.1:{server.server_port}'))
    finally:
        server.shutdown()
        thread.join()
assert [r for r in requests if r[0] != '/surprise'] == [('/suggest', {'text': 'AB', 'tier': 'fast'})], requests
nodes = {n.get('key'): n for n in json.loads(tree.read_text())['elements']}
assert 'ghost' not in nodes and nodes['editor']['selection'] == [1, 1]
print('Headless editor checks passed (completion, lifecycle, word choice and surprise)')

# Diffusion: a held selection offers one quiet mark; its click or Tab dissolves the span
# and crystallizes it into rewrites (fixture engine).
from diffuse_fixture import ALTERNATIVES, diffuse_fixture
story = 'Rain fell. We were walking at the river. Then night came.'
span = 'We were walking at the river.'
select = dict(t=.2, type='drag', x=293, y=126, dx=296, dur=.3)  # bytes 11..40, done at .5 s
NOISE = set('░▒▓█')
# The mark appears 0.7 s after the drag ends (1.2 s); every run starts at 1.3 s.
click = dict(t=1.3, type='click', key='diffuse-hint')
go = key(1.3, 'Tab')

def diffuse(name, events, end, expected=story, mode='states', initial=story, **kwargs):
    with diffuse_fixture(mode) as (url, requests):
        env = dict(os.environ, TOT_ENGINE_URL=url, TOT_PROOF_DIFFUSE_TIMING='1')
        nodes = run('diffuse-' + name, initial, events, end, expected, fake=None, realtime=True,
                    env=env, **kwargs)
    return nodes, [body for path, body in requests if path == '/diffuse']

def rows(nodes):
    return [n['text'] for k, n in sorted(nodes.items(), key=lambda kv: kv[0] or '') if k and k.startswith('diffuse-alt-')]

def overlaps(a, b):
    return a[0] < b[0] + b[2] and b[0] < a[0] + a[2] and a[1] < b[1] + b[3] and b[1] < a[1] + a[3]

# The pause keeps a quick select-and-copy undisturbed: nothing is asked or drawn yet.
n, asked = diffuse('pause', [select], .9)
assert not asked and 'diffuse-list' not in n and 'diffuse-hint' not in n, n.keys()
assert n['editor']['selection'] == [11, 40], n['editor']
# After the pause one grey block sits above the selection's end, and nothing starts by itself.
n, asked = diffuse('hint', [select], 2.6)
assert not asked and 'diffuse-list' not in n and n['editor']['selection'] == [11, 40], asked
def anchor(nodes):
    """The selection's last glyph on its first visual line."""
    rects = [v['rect'] for k, v in nodes.items() if k and k.startswith('diffuse-hint-at-')]
    top = min(r[1] for r in rects)
    return max((r for r in rects if r[1] == top), key=lambda r: r[0])

glyph, end = n['diffuse-hint-glyph'], anchor(n)
assert glyph['text'] == '▒' and glyph['color'] == '#5c5c5cff', glyph
assert end[0] + end[2] - 2 <= glyph['rect'][0] <= end[0] + end[2] + 4, (glyph['rect'], end)
assert glyph['rect'][1] + glyph['rect'][3] <= end[1] + end[3] / 2, (glyph['rect'], end)  # above the middle
assert not n['diffuse-hint'].get('label') and not n['diffuse-hint'].get('text'), n['diffuse-hint']  # no words
# A selection that wraps gets the mark above its first line's right edge, off the selection ground.
para = 'Rain fell hard on the platform. We were walking at the river with our coats open and nobody said a word for a long time. Then night came.'
n, asked = diffuse('hint-wrap', [dict(select, x=283, y=126, dx=10, dy=56)], 1.6, para, initial=para)
end, glyph = anchor(n), n['diffuse-hint-glyph']['rect']
assert not asked and n['editor']['selection'][1] - n['editor']['selection'][0] > 64, n['editor']
assert end[1] == min(v['rect'][1] for k, v in n.items() if k and k.startswith('diffuse-hint-at-'))
assert end[0] + end[2] - 2 <= glyph[0] and glyph[1] + glyph[3] <= end[1] + end[3] / 2, (glyph, end)
# Hover turns it Ink.
n, asked = diffuse('hint-hover', [select, dict(t=1.4, type='move', key='diffuse-hint')], 1.6)
assert n['diffuse-hint-glyph']['color'] == '#e6e6e6ff' and not asked
# A click starts exactly one run on the selected span; the mark goes and the rewrites settle.
first = story.replace(span, ALTERNATIVES[0])
n, asked = diffuse('hint-click', [select, click], 3.6, rendered=first)
assert len(asked) == 1 and 'diffuse-hint' not in n and 'diffuse-list' in n, (asked, n.keys())
# Tab starts it the same way.
n, asked = diffuse('hint-tab', [select, go], 3.6, rendered=first)
assert len(asked) == 1 and 'diffuse-hint' not in n and 'diffuse-list' in n, (asked, n.keys())
# Tab works during the pause too, before the mark has faded in.
n, asked = diffuse('hint-early-tab', [select, key(.8, 'Tab')], 3.6, rendered=first)
assert len(asked) == 1 and 'diffuse-hint' not in n, asked
# Delete removes the span as always, with no request.
n, asked = diffuse('hint-delete', [select, key(1.4, 'Backspace')], 1.6, story.replace(span, ''))
assert 'diffuse-hint' not in n and not asked
# The mark leaves when the selection changes, collapses or is typed over, on Esc and in the white view.
n, asked = diffuse('hint-shift', [select, key(1.4, 'Right', shift=True)], 1.6)
assert 'diffuse-hint' not in n and not asked and n['editor']['selection'] in ([11, 41], [41, 11])
n, asked = diffuse('hint-collapse', [select, key(1.4, 'Left')], 1.6)
assert 'diffuse-hint' not in n and not asked
n, asked = diffuse('hint-type', [select, typed(1.4, 'x')], 1.6, story.replace(span, 'x'))
assert 'diffuse-hint' not in n and not asked
# Esc keeps the selection, and a Tab after it does not start that selection again.
n, asked = diffuse('hint-escape', [select, key(1.4, 'Escape'), key(1.6, 'Tab')], 2.6)
assert 'diffuse-hint' not in n and not asked and n['editor']['selection'] == [11, 40]
n, asked = diffuse('hint-white', [select, dict(t=1.4, type='click', key='context-dot'),
                                  dict(t=1.7, type='click', key='context-dot')], 2.)
assert 'diffuse-hint' not in n and not asked
# Copy leaves the selection and the mark alone.
n, asked = diffuse('hint-copy', [select, key(1.4, 'c', cmd=True)], 1.6)
assert 'diffuse-hint' in n and not asked and n['editor']['selection'] == [11, 40]
# Grammar marks and surprise indices stay while the mark shows, and none sits under it.
lint = story + ' This is an test.'
n, asked = diffuse('hint-quiet', [key(.05, 'g', cmd=True), key(.1, 'p', cmd=True), select,
                                  dict(t=1., type='mark', name='grammar-ready:')], 1.6, lint, initial=lint)
surprise = [v['rect'] for k, v in n.items() if k and k.startswith('surprise-') and k[9:].isdigit()]
assert 'diffuse-hint' in n and any(k and k.startswith('grammar-mark-') for k in n), n.keys()
assert surprise and not any(overlaps(r, n['diffuse-hint-glyph']['rect']) for r in surprise), surprise
# Without an engine there is no mark, and Tab over a selection changes nothing.
n = run('diffuse-tab-plain', story, [select, key(1.3, 'Tab')], 1.5, story, fake='')
assert n['editor']['selection'] == [11, 40] and 'diffuse-hint' not in n
# During the run the span is noise and the rewrites settle; the draft is untouched.
with diffuse_fixture() as (url, requests):
    env = dict(os.environ, TOT_ENGINE_URL=url)
    for name, at in [('dissolve', 1.6), ('crystal', 2.35), ('settled', 3.6)]:
        draft, script, tree = (work / f'diffuse-{name}{ext}' for ext in ('.md', '.json', '.tree'))
        draft.write_text(story)
        script.write_text(json.dumps(dict(events=[select, click])))
        with TemporaryDirectory(dir=work) as home:
            subprocess.run(['target/release/train-o-thought', draft, '--realtime', '--script', script,
                            '--at', str(at), '--tree', tree, '--snap', work / f'diffuse-{name}.png',
                            '--scale', '1'], check=True, env=dict(env, TOT_HOME=str(Path(home).resolve())))
        nodes = {n.get('key'): n for n in json.loads(tree.read_text())['elements']}
        shown = nodes['editor']['text']
        assert draft.read_text() == story and 'ghost' not in nodes, name
        assert shown.startswith('Rain fell. ') and shown.endswith(' Then night came.'), shown
        middle = shown[len('Rain fell. '):-len(' Then night came.')]
        if name == 'dissolve':
            assert set(middle) <= NOISE | {' '} and len(rows(nodes)) == 3, (middle, rows(nodes))
        if name == 'crystal':
            assert middle == ALTERNATIVES[0], middle
            assert any(NOISE & set(r) for r in rows(nodes)), rows(nodes)
        if name == 'settled':
            assert rows(nodes) == ALTERNATIVES and nodes['diffuse-alt-0']['color'] == '#e6e6e6ff', rows(nodes)
    asked = [body for path, body in requests if path == '/diffuse']
    assert asked[0] == {'before': 'Rain fell. ', 'span': span, 'after': ' Then night came.'}, asked
settled = [select, go, key(3.5, 'Down')]
n, _ = diffuse('pick', settled, 3.7, rendered=story.replace(span, ALTERNATIVES[1]))
assert n['diffuse-alt-1']['color'] == '#e6e6e6ff'
diffuse('keep', settled + [key(3.8, 'Enter')], 4., story.replace(span, ALTERNATIVES[1]))
diffuse('keep-undo', settled + [key(3.8, 'Enter'), key(4., 'z', cmd=True)], 4.2)
# Enter before the chosen rewrite is final changes nothing and inserts no newline.
diffuse('early-enter', [select, go, key(1.6, 'Enter'), key(1.7, 'Escape')], 1.85)
# Esc puts the original back, keeps the selection and does not start again.
n, asked = diffuse('escape', [select, go, key(2.1, 'Escape')], 3.3)
assert 'diffuse-list' not in n and 'diffuse-hint' not in n and n['editor']['selection'] == [11, 40] and len(asked) == 1
# Typing leaves the mode and replaces the selection as always.
n, _ = diffuse('type', [select, go, typed(2.1, 'x')], 2.4, story.replace(span, 'x'))
assert 'diffuse-list' not in n
# Shift+arrows still extend the selection; the mode leaves and waits for a new pause.
n, _ = diffuse('shift', [select, go, key(2.1, 'Right', shift=True)], 2.3)
assert 'diffuse-list' not in n and n['editor']['selection'] in ([11, 41], [41, 11]), n['editor']
# Two words are a word-level edit, not a rewrite: no mark and no request.
n, asked = diffuse('short', [dict(select, dx=72)], 2.)
assert not asked and 'diffuse-list' not in n and 'diffuse-hint' not in n
# A backend without intermediate states still crystallizes (synthetic reveal) and keeps.
diffuse('text-only', settled + [key(3.8, 'Enter')], 4., story.replace(span, ALTERNATIVES[1]), mode='text')
# Weights missing: nothing appears at any moment (no dissolve frame) and the selection stays.
for at in (1.31, 1.35, 1.5, 1.9):
    n, asked = diffuse(f'unavailable-{at}', [select, go], at, mode='off')
    assert 'diffuse-list' not in n and 'diffuse-hint' not in n and n['editor']['selection'] == [11, 40], at
assert len(asked) == 1
# Opening the white view mid-run drops the mode; the draft comes back unchanged.
n, _ = diffuse('white-view', [select, go, dict(t=1.9, type='click', key='context-dot'),
                              dict(t=2.2, type='click', key='context-dot')], 2.7)
assert 'diffuse-list' not in n
print('Diffusion checks passed (pause, mark, hover, click, Tab, mark leaves, dissolve, real states, pick, keep, undo, Esc, typing, unavailable)')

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
# A one-paragraph draft keeps its marks on the caret's line; only the word at the caret is quiet.
assert marks(grammar('caret-line', errors, checked, .8)) == expected_marks
typo = errors + ' Teh'
assert marks(grammar('caret-word', typo, checked, .8)) == expected_marks
away = checked + [key(.8 + i * .02, 'Left') for i in range(5)]
teh = (len(errors) + 1, len(typo))
assert marks(grammar('caret-leaves', typo, away, 1.)) == expected_marks | {teh}
back = [key(1., 'Right'), key(1.02, 'Right')]  # The caret lands on the mark's start again.
assert marks(grammar('caret-returns', typo, away + back, 1.1)) == expected_marks
# Typing re-checks the paragraph and keeps only the word at the caret quiet.
assert marks(grammar('typed', errors, checked + [typed(.8, ' Teh'), ready(1.6)], 1.7, typo)) == expected_marks
# A mark on the caret's own line opens its fix menu.
n = grammar('open-caret-line', errors, checked + [dict(t=1.5, type='click', x=272, y=126)], 1.7)
assert n['grammar-message']['text'] == 'incorrect indefinite article.'
with TemporaryDirectory(dir=work) as directory:
    # Switches restored from app.json check the opened draft before any edit.
    (Path(directory) / '.train-o-thought').mkdir()
    (Path(directory) / '.train-o-thought/app.json').write_text(json.dumps(dict(grammar=True, surprise=True)))
    n = grammar('restored', errors, [ready(.7)], .8,
                env=dict(os.environ, TOT_HOME=str(Path(directory).resolve())))
    assert marks(n) == expected_marks and 'surprise-8' in n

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
