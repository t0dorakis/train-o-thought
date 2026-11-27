#!/bin/sh
# Starts the engine. It runs the fast model server itself and restarts it if it breaks. Ctrl+C stops both.
set -eu
cd "$(dirname "$0")"
ROOT="$(cd .. && pwd)"
export TOT_FAST_MODEL_DIR="${TOT_FAST_MODEL_DIR:-$ROOT/models/gemma-4-E2B-4bit}"
export TOT_FAST_MODEL="$(basename "$TOT_FAST_MODEL_DIR")"
export TOT_SLOW_MODEL="${TOT_SLOW_MODEL-$(ls -d "$HOME"/.cache/huggingface/hub/models--VisualInference--Inkling-2-Mini-MLX-4bit/snapshots/*/ 2>/dev/null | head -1)}"
exec uv run python serve.py
