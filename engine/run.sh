#!/bin/sh
# Launch the Rust engine directly so signals reach the process that owns the workers.
set -eu
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
BIN="$ROOT/engine-rs/target/release/tot-engine"
if [ ! -x "$BIN" ]; then
    echo 'Build the engine first: cd engine-rs && cargo build --release --locked' >&2
    exit 1
fi

exec "$BIN"
