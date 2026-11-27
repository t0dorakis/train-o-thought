#!/usr/bin/env python3
"""Stock CLI and HTTP shape with tempfile-controlled failures."""
import argparse
import json
import os
import socket
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path


parser = argparse.ArgumentParser()
parser.add_argument('--host', required=True)
parser.add_argument('--port', type=int, required=True)
parser.add_argument('--model', type=Path, required=True)
parser.add_argument('--prompt-cache-size', type=int, choices=[4], required=True)
config = parser.parse_args()


def log(name, entry):
    with (config.model / name).open('a') as stream:
        stream.write(f'{entry}\n')


log('children', os.getpid())
incarnation = len((config.model / 'children').read_text().splitlines())


class Handler(BaseHTTPRequestHandler):
    def reply(self, code, body=b''):
        self.send_response(code)
        self.send_header('Content-Length', str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        assert self.path == '/health'
        broken = (config.model / f'unhealthy-{incarnation}').exists()
        self.reply(503 if broken else 200)

    def do_POST(self):
        assert self.path == '/v1/completions'
        prompt = json.loads(self.rfile.read(int(self.headers['Content-Length'])))['prompt']
        log('calls', prompt)
        if prompt == 'Hello':
            while (config.model / 'cold').exists():
                time.sleep(0.02)
        if prompt == 'wrong model':
            self.reply(404)
            return
        if prompt == 'hang' and incarnation == 1:
            time.sleep(30)
        if prompt == 'fail twice' or (prompt == 'repair' and incarnation == 1):
            # mlx_lm can return 404 for either a dead generation loop or a bad request.
            if prompt == 'repair':
                while (config.model / 'hold-repair').exists():
                    time.sleep(0.02)
            (config.model / f'unhealthy-{incarnation}').touch()
            self.reply(404)
            return
        self.reply(200, (Path(__file__).with_name('mlx-success.json')).read_bytes())

    def log_message(self, *args):
        pass


class Server(ThreadingHTTPServer):
    address_family = socket.AF_INET6


Server((config.host, config.port), Handler).serve_forever()
