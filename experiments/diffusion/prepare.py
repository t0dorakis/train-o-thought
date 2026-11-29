"""Build the local MLX model directories the prototype loads.

  python prepare.py dream <Q8_0.gguf> <dream_hf_snapshot_with_tokenizer> <out_dir> [bits]
      GGUF (llama.cpp "dream" arch, Q8_0) -> mlx-lm qwen2 checkpoint, re-quantized
      to 4-bit (group 64) by default. Weights are processed one tensor at a time.
  python prepare.py a2d <hf_snapshot> <out_dir>
      dllm A2D Qwen3: symlink the weights and rewrite config.json as model_type qwen3.

Experiment outputs live under models/.diffusion/. The app registry recognizes
the existing Dream directory there, but does not expose the A2D speed probe.
"""

import json
import shutil
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "engine"))
from prepare_model import dream, copy_tokenizer


def a2d(hf: str, out_dir: str):
    src, out = Path(hf).resolve(), Path(out_dir)
    out.mkdir(parents=True, exist_ok=True)
    for f in src.iterdir():
        if f.suffix == ".safetensors":
            dst = out / f.name
            if not dst.exists():
                dst.symlink_to(f.resolve())
    cfg = json.loads((src / "config.json").read_text())
    for k in ("auto_map", "architectures", "layer_types"):
        cfg.pop(k, None)
    cfg["model_type"] = "qwen3"
    (out / "config.json").write_text(json.dumps(cfg, indent=1))
    copy_tokenizer(src, out)
    print(f"linked -> {out}")


if __name__ == "__main__":
    kind = sys.argv[1]
    if kind == "dream":
        dream(sys.argv[2], sys.argv[3], sys.argv[4], int(sys.argv[5]) if len(sys.argv) > 5 else 4)
    elif kind == "a2d":
        a2d(sys.argv[2], sys.argv[3])
    else:
        raise SystemExit(__doc__)
