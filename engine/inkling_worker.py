"""Inkling inference only. Rust owns prompts, budgets, and response shaping."""

import json
import os
import sys
from pathlib import Path

MAX_REQUEST = 1024 * 1024


def main():
    # Keep even native-library stdout off the wire. The duplicate is protocol-only.
    with os.fdopen(os.dup(sys.stdout.fileno()), 'w', encoding='utf-8') as wire:
        sys.stdout.flush()
        os.dup2(sys.stderr.fileno(), sys.stdout.fileno())

        def send(frame):
            print(json.dumps(frame, allow_nan=False), file=wire, flush=True)

        if len(sys.argv) != 2:
            raise SystemExit('expected one local Inkling model directory')
        path = Path(sys.argv[1]).resolve(strict=True)
        if not (path / 'config.json').is_file():
            raise SystemExit('expected a local Inkling model with config.json')

        from mlx_vlm import generate, load

        # MLX binds streams to their creating thread: load and generate on this thread.
        model, processor = load(str(path))
        send({'ready': True})
        while line := sys.stdin.buffer.readline(MAX_REQUEST + 1):
            if len(line) > MAX_REQUEST or not line.endswith(b'\n'):
                raise SystemExit('invalid Inkling request frame length')
            try:
                request = json.loads(line.decode('utf-8'))
                if request['op'] != 'generate':
                    raise ValueError('unknown operation')
                out = generate(
                    model, processor, prompt=request['prompt'], max_tokens=request['max_tokens'],
                    temperature=request['temperature'], verbose=False,
                )
                send({'text': out.text, 'generation_tokens': out.generation_tokens})
            except Exception as exc:
                # Don't return exception messages that may include the prompt.
                send({'error': type(exc).__name__})


if __name__ == '__main__':
    main()
