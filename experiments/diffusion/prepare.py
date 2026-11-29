"""Build the local MLX model directories the prototype loads.

  python prepare.py dream <Q8_0.gguf> <dream_hf_snapshot_with_tokenizer> <out_dir> [bits]
      GGUF (llama.cpp "dream" arch, Q8_0) -> mlx-lm qwen2 checkpoint, re-quantized
      to 4-bit (group 64) by default. Weights are processed one tensor at a time.
  python prepare.py a2d <hf_snapshot> <out_dir>
      dllm A2D Qwen3: symlink the weights and rewrite config.json as model_type qwen3.

Out dirs live under models/.diffusion/, which the engine's model scan skips
(it only looks at direct children of models/ that hold a config.json).
"""

import json
import shutil
import sys
from pathlib import Path

import mlx.core as mx

TOKENIZER_FILES = ["vocab.json", "merges.txt", "tokenizer.json", "special_tokens_map.json",
                   "added_tokens.json", "tokenizer_config.json", "chat_template.jinja"]

GGUF_NAMES = {
    "token_embd": "model.embed_tokens",
    "output_norm": "model.norm",
    "output": "lm_head",
}
BLOCK_NAMES = {
    "attn_norm": "input_layernorm",
    "attn_q": "self_attn.q_proj",
    "attn_k": "self_attn.k_proj",
    "attn_v": "self_attn.v_proj",
    "attn_output": "self_attn.o_proj",
    "ffn_norm": "post_attention_layernorm",
    "ffn_gate": "mlp.gate_proj",
    "ffn_up": "mlp.up_proj",
    "ffn_down": "mlp.down_proj",
}


def hf_name(gguf: str) -> str:
    base, kind = gguf.rsplit(".", 1)
    if base.startswith("blk."):
        _, i, part = base.split(".", 2)
        return f"model.layers.{i}.{BLOCK_NAMES[part]}.{kind}"
    return f"{GGUF_NAMES[base]}.{kind}"


def copy_tokenizer(src: Path, out: Path):
    for f in TOKENIZER_FILES:
        if (src / f).exists():
            (out / f).unlink(missing_ok=True)
            shutil.copyfile(src / f, out / f)
    cfg = json.loads((out / "tokenizer_config.json").read_text())
    cfg.pop("auto_map", None)  # DreamTokenizer is a Qwen2 BPE; no remote code
    cfg["tokenizer_class"] = "Qwen2Tokenizer"
    (out / "tokenizer_config.json").write_text(json.dumps(cfg, indent=1, ensure_ascii=False))


def dream(gguf: str, hf: str, out_dir: str, bits: int = 4):
    out, src = Path(out_dir), Path(hf)
    out.mkdir(parents=True, exist_ok=True)
    weights, meta = mx.load(gguf, return_metadata=True)
    arch = str(meta.get("general.architecture"))
    if arch != "dream":
        raise SystemExit(f"expected a dream GGUF, got {arch}")
    group = 64
    converted, shard, n = {}, 0, 0
    names = sorted(k for k in weights if not k.endswith((".scales", ".biases")))
    for name in names:
        w = weights[name]
        stem = name.rsplit(".", 1)[0]
        if w.dtype == mx.uint32 and stem + ".scales" in weights:  # natively quantized (Q8_0 -> group 32, 8 bit)
            w = mx.dequantize(w, weights[stem + ".scales"], weights[stem + ".biases"],
                              group_size=32, bits=8)
        w = w.astype(mx.bfloat16)
        target = hf_name(name)
        quantize = target.endswith(".weight") and w.ndim == 2 and "norm" not in target
        if quantize and bits < 16:
            q, s, b = mx.quantize(w, group_size=group, bits=bits)
            stem = target[: -len(".weight")]
            converted.update({target: q, stem + ".scales": s, stem + ".biases": b})
        else:
            converted[target] = w
        mx.eval(converted)
        n += 1
        if sum(v.nbytes for v in converted.values()) > 2_000_000_000:
            mx.save_safetensors(str(out / f"model-{shard:05d}.safetensors"), converted, {"format": "mlx"})
            converted, shard = {}, shard + 1
    if converted:
        mx.save_safetensors(str(out / f"model-{shard:05d}.safetensors"), converted, {"format": "mlx"})
    del weights
    cfg = json.loads((src / "config.json").read_text())
    for k in ("auto_map", "architectures"):
        cfg.pop(k, None)
    cfg["model_type"] = "qwen2"
    if bits < 16:
        cfg["quantization"] = {"group_size": group, "bits": bits}
    (out / "config.json").write_text(json.dumps(cfg, indent=1))
    copy_tokenizer(src, out)
    print(f"{n} tensors -> {out}")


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
