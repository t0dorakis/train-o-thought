"""Loopback stand-in for the engine's /diffuse route: canned states, streamed.

mode 'states' streams three alternatives step by step, 'text' sends only final
texts (a backend without intermediate states) and 'off' answers 503.
"""
from contextlib import contextmanager
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import re
from threading import Thread
import time

ALTERNATIVES = ['We wandered down to the river.', 'We were sitting by the water.', 'We walked along the dark river.']


def states(text):
    """Settle words in a fixed, non-left-to-right order: four steps."""
    words = text.split(' ')
    tokens = [(' ' if i else '') + w for i, w in enumerate(words)]
    order = sorted(range(len(tokens)), key=lambda i: (i * 7 + 3) % len(tokens))
    frames = []
    for step in range(1, 5):
        settled = set(order[: round(len(order) * step / 4)])
        segs = []
        for i, tok in enumerate(tokens):
            if i in settled:
                if segs and isinstance(segs[-1], str):
                    segs[-1] += tok
                else:
                    segs.append(tok)
            elif segs and isinstance(segs[-1], int):
                segs[-1] += 1
            else:
                segs.append(1)
        frames.append(segs)
    return frames


@contextmanager
def diffuse_fixture(mode='states', delay=.06, hold=.4):
    requests = []

    class Handler(BaseHTTPRequestHandler):
        protocol_version = 'HTTP/1.1'

        def do_POST(self):
            body = json.loads(self.rfile.read(int(self.headers['Content-Length'])) or b'{}')
            requests.append((self.path, body))
            if self.path == '/diffuse':
                return self.diffuse()
            reply = b'{"id":"none","suggestion":"","model":"","ms":0}' if self.path == '/suggest' else b'{}'
            if self.path == '/surprise':
                # Every word after the first at 5%, "river" at 50% (greyed), so the indices show.
                text = body.get('text', '').encode()
                spans = [m.span() for m in re.finditer(rb'[A-Za-z]+', text)][1:]
                reply = json.dumps({'words': [{'start': a, 'end': b, 'p': .5 if text[a:b] == b'river' else .05}
                                              for a, b in spans],
                                    'model': 'fixture', 'ms': 1}).encode()
            self.send_response(200)
            self.send_header('Content-Length', str(len(reply)))
            self.end_headers()
            self.wfile.write(reply)

        def diffuse(self):
            if mode == 'off':
                reply = b'{"available":false,"error":"diffusion not available"}'
                self.send_response(503)
                self.send_header('Content-Length', str(len(reply)))
                self.end_headers()
                self.wfile.write(reply)
                return
            self.send_response(200)
            self.send_header('Content-Type', 'application/x-ndjson')
            self.send_header('Connection', 'close')
            self.end_headers()
            lines = [{'alts': len(ALTERNATIVES), 'tokens': 6, 'steps': 4}]
            for i, text in enumerate(ALTERNATIVES):
                if mode == 'states':
                    lines += [{'alt': i, 'step': s + 1, 'state': f} for s, f in enumerate(states(text))]
                lines.append({'alt': i, 'text': text, 'keep': True})
            lines.append({'done': True, 'model': 'fixture', 'ms': 1})
            try:
                seen = set()
                for line in lines:
                    # Holds before the first and the second rewrite give the replay
                    # wide, stable windows to sample the dissolve and the crystal.
                    time.sleep(delay)
                    alt = line.get('alt')
                    if alt in (0, 1) and alt not in seen:
                        seen.add(alt)
                        time.sleep(hold + .1 * alt)
                    self.wfile.write((json.dumps(line) + '\n').encode())
                    self.wfile.flush()
            except (BrokenPipeError, ConnectionResetError):
                requests.append(('/diffuse-closed', None))
            self.close_connection = True

        def do_GET(self):
            self.send_response(404)
            self.send_header('Content-Length', '0')
            self.end_headers()

        def log_message(self, *args):
            pass

    class Server(ThreadingHTTPServer):
        def handle_error(self, request, client_address):
            pass  # the app exits with keep-alive connections open

    server = Server(('127.0.0.1', 0), Handler)
    thread = Thread(target=server.serve_forever, daemon=True)
    thread.start()
    try:
        yield f'http://127.0.0.1:{server.server_port}', requests
    finally:
        server.shutdown()
        thread.join()
