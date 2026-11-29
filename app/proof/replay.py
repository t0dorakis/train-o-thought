import json
import os
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory

work = Path('proof/work')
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
                    *(['--snap', snap, '--scale', '1'] if snap else []), *(['--realtime'] if realtime else []),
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
