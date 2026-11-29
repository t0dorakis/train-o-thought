"""Isolated HTTP fixture for the white settings journey (no inference or private files)."""
from contextlib import contextmanager
from http.server import BaseHTTPRequestHandler, HTTPServer
import json
import time
from threading import Thread


@contextmanager
def context_fixture(home, port=0, *, models=False):
    home.mkdir(parents=True, exist_ok=True)
    samples = home / 'samples'
    samples.mkdir(exist_ok=True)
    (samples / 'ferry.md').write_text('Some mornings the ferry left before the lights went out.')
    (samples / 'winter.txt').write_text('The water kept the light long after evening.')
    prompt = home / 'prompt.md'
    prompt.write_text('{{voice}}\n\n* * *\n\n{{draft}}')
    requests = []
    state = dict(model='gemma-4-E2B-4bit',
                 models=[dict(id=id, trial=trial) for id, trial in [
                     ('gemma-4-E2B-4bit', False), ('LFM2.5-2.6B-Base', True), ('Nano.Imp-1B', True)]],
                 temperature=0, tokens=8, texts=[], prompt_path=str(prompt))

    def checkpoint(id, kind, installed=False, trial=False):
        return dict(id=id, kind=kind, size=1000, license='Apache-2.0', installed=installed,
                    removable=installed, trial=trial, downloading=None)

    catalog = [checkpoint('gemma-4-E2B-4bit', 'completion', True),
               checkpoint('gemma-4-E4B-4bit', 'completion'),
               checkpoint('nano-imp-1b-4bit', 'completion', trial=True),
               checkpoint('words-gemma-4-E2B-4bit', 'words'),
               checkpoint('dream-v0-base-7b-4bit', 'diffusion')]
    failed_words = False
    if models:
        state['models'] = [dict(id=c['id'], trial=c['trial']) for c in catalog if c['installed']]

    def scan():
        old = {t['path']: t for t in state['texts']}
        state['texts'] = []
        for path in sorted(samples.rglob('*')):
            if path.suffix not in ('.md', '.txt'):
                continue
            relative = str(path.relative_to(samples))
            old_settings = old.get(relative, {})
            sample = path.read_text()
            share = old_settings.get('share', 1.)
            state['texts'].append(dict(path=relative, name=path.stem, share=share,
                                       on=old_settings.get('on', relative == 'ferry.md'),
                                       chars=round(len(sample) * share),
                                       tokens=round(len(sample.split()) * share)))

    class Handler(BaseHTTPRequestHandler):
        def reply(self, value=None):
            self.send_response(204 if value is None else 200)
            self.end_headers()
            if value is not None:
                self.wfile.write(json.dumps(value).encode())

        def do_GET(self):
            requests.append((self.path, None))
            if self.path == '/settings':
                self.reply(state)
            elif self.path == '/models' and models:
                self.reply(catalog)
            else:
                self.send_error(404)

        def do_POST(self):
            nonlocal failed_words
            body = json.loads(self.rfile.read(int(self.headers['Content-Length'])))
            requests.append((self.path, body))
            if self.path == '/settings':
                for key, value in body.items():
                    if key == 'texts':
                        for edit in value:
                            next(t for t in state['texts'] if t['path'] == edit['path']).update(edit)
                    else:
                        state[key] = value
                scan()
                self.reply(state)
            elif models and self.path in ('/models/download', '/models/delete'):
                entry = next(c for c in catalog if c['id'] == body['id'])
                if self.path.endswith('/delete'):
                    entry.update(installed=False, removable=False)
                    state['models'] = [m for m in state['models'] if m['id'] != entry['id']]
                    self.reply(dict(id=entry['id'], installed=False))
                    return
                self.send_response(200)
                self.send_header('Content-Type', 'application/x-ndjson')
                self.end_headers()
                def frame(value):
                    self.wfile.write((json.dumps(value) + '\n').encode())
                    self.wfile.flush()
                try:
                    frame(dict(bytes=400, total=1000))
                    time.sleep(.70)
                    if entry['kind'] == 'words' and not failed_words:
                        failed_words = True
                        frame(dict(done=True, error='download interrupted · click to resume'))
                        return
                    entry.update(installed=True, removable=True)
                    if entry['kind'] == 'completion':
                        state['models'].append(dict(id=entry['id'], trial=entry['trial']))
                    frame(dict(done=True, bytes=1000, total=1000))
                except (BrokenPipeError, ConnectionResetError):
                    pass
            elif self.path == '/rescan':
                scan()
                self.reply(state)
            elif self.path == '/context':
                parts = [dict(kind='text', path=t['path'], chars=t['chars'], tokens=t['tokens'])
                         for t in state['texts'] if t['on']]
                if parts:
                    parts.append(dict(kind='separator', chars=9, tokens=3))
                text = body['text']
                parts.append(dict(kind='draft', chars=len(text), tokens=len(text.split())))
                self.reply(dict(parts=parts, tokens=sum(p['tokens'] for p in parts),
                                context_window=131072))
            elif self.path == '/suggest':
                self.reply(dict(id=f'offer-{len(requests)}', suggestion=' stayed just above the water.',
                                model=state['model'], ms=2))
            elif self.path == '/surprise':
                self.reply(dict(words=[dict(start=5, end=10, p=.5)]))
            elif self.path in ('/displayed', '/feedback'):
                self.reply()
            else:
                self.send_error(404)

        def log_message(self, *args):
            pass

    scan()
    with HTTPServer(('127.0.0.1', port), Handler) as server:
        thread = Thread(target=server.serve_forever)
        thread.start()
        try:
            yield f'http://127.0.0.1:{server.server_port}', state, requests
        finally:
            server.shutdown()
            thread.join()
