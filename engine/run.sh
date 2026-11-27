#!/bin/sh
# Launch the Rust engine directly so signals reach the process that owns the workers.
set -eu
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
BIN="$ROOT/engine-rs/target/release/tot-engine"
if [ ! -x "$BIN" ]; then
    echo 'Build the engine first: cd engine-rs && cargo build --release --locked' >&2
    exit 1
fi

export TOT_MODELS_DIR="${TOT_MODELS_DIR:-$ROOT/models}"
export TOT_ENGINE_PORT="${TOT_ENGINE_PORT:-8765}"
if [ "${TOT_FAST_URL+x}" != x ]; then
    # Same port on IPv6 loopback for the worker, IPv4 loopback for the app.
    export TOT_FAST_MANAGED_PORT="${TOT_FAST_MANAGED_PORT:-$TOT_ENGINE_PORT}"
    export TOT_FAST_MODEL_DIR="${TOT_FAST_MODEL_DIR:-$TOT_MODELS_DIR/${TOT_FAST_MODEL:-gemma-4-E2B-4bit}}"
fi
if [ -n "${TOT_FAST_MODEL_DIR:-}" ]; then
    export TOT_FAST_MODEL="${TOT_FAST_MODEL:-$(basename "$TOT_FAST_MODEL_DIR")}"
fi
export TOT_WORDS_PYTHON="${TOT_WORDS_PYTHON-$ROOT/engine/.venv/bin/python}"
if [ "${TOT_SLOW_MODEL+x}" != x ]; then
    cache="${HF_HUB_CACHE:-${HF_HOME:-$HOME/.cache/huggingface}/hub}"
    for snapshot in "$cache"/models--VisualInference--Inkling-2-Mini-MLX-4bit/snapshots/*; do
        if [ -f "$snapshot/config.json" ]; then
            export TOT_SLOW_MODEL="$snapshot"
            break
        fi
    done
fi
exec "$BIN"
