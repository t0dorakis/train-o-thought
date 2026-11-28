"""Adapt Nano's local Transformers config to mlx-lm 0.32.2's Llama loader."""

import argparse
import json
from pathlib import Path

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("config", type=Path)
path = parser.parse_args().config.resolve()
models = Path(__file__).resolve().parents[2] / "models"
if not path.is_relative_to(models) or path.name != "config.json":
    parser.error("expected a config.json inside this worktree's models/")
config = json.loads(path.read_text())
rope = config.get("rope_parameters", {})
if config.get("model_type") != "llama" or rope.get("rope_type") != "llama3":
    parser.error("expected a Llama 3 RoPE config")
config["rope_theta"] = rope["rope_theta"]
config["rope_scaling"] = {k: v for k, v in rope.items() if k != "rope_theta"}
path.write_text(json.dumps(config, indent=2) + "\n")
