#!/bin/sh
# Starts the fast model server and the engine. Ctrl+C stops both.
set -eu
cd "$(dirname "$0")"
ROOT="$(cd .. && pwd)"
FAST="${TOT_FAST_MODEL_DIR:-$ROOT/models/gemma-4-E2B-4bit}"
export TOT_FAST_MODEL="$(basename "$FAST")"
export TOT_SLOW_MODEL="${TOT_SLOW_MODEL-$(ls -d "$HOME"/.cache/huggingface/hub/models--VisualInference--Inkling-2-Mini-MLX-4bit/snapshots/*/ 2>/dev/null | head -1)}"
uv run mlx_lm.server --model "$FAST" --host 127.0.0.1 --port 8081 --prompt-cache-size 4 &
FAST_PID=$!
trap 'kill $FAST_PID 2>/dev/null' EXIT INT TERM
until curl -s -o /dev/null http://127.0.0.1:8081/health; do sleep 0.5; done
# warm the fast model once
curl -s -o /dev/null http://127.0.0.1:8081/v1/completions -H 'Content-Type: application/json' -d '{"prompt":"Hello","max_tokens":1}'
uv run python serve.py
