"""Run from app/ after cargo build --release. No model, network or user draft."""
import json
from pathlib import Path
import subprocess

work = Path('proof/work')
work.mkdir(exist_ok=True)


def key(t, name, **mods):
    return dict(t=t, type='key', name=name, **mods)


def typed(t, text):
    return dict(t=t, type='type', text=text, every=.02)


def run(name, initial, events, end, expected, ghost=None, snap=None):
    draft, script, tree = (work / (name + ext) for ext in ('.md', '.json', '.tree'))
    draft.write_text(initial)
    script.write_text(json.dumps(dict(events=events)))
    subprocess.run(['target/release/train-o-thought', draft, '--fake-suggest', ' river',
                    '--script', script, '--at', str(end), '--tree', tree,
                    *(['--snap', snap] if snap else [])], check=True)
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
n = run('hide', '', panel_events + [key(1., 'd', cmd=True), typed(1.1, '.')],
        1.15, 'The train slows.')
assert 'debug' not in n
print('10 headless checks passed')
