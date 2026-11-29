"""Build an MLX 4-bit checkpoint from verified local registry files."""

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


def hf_name(gguf):
    base, kind = gguf.rsplit(".", 1)
    if base.startswith("blk."):
        _, i, part = base.split(".", 2)
        return f"model.layers.{i}.{BLOCK_NAMES[part]}.{kind}"
    return f"{GGUF_NAMES[base]}.{kind}"


def copy_tokenizer(src, out):
    for name in TOKENIZER_FILES:
        if (src / name).exists():
            (out / name).unlink(missing_ok=True)
            shutil.copyfile(src / name, out / name)
    cfg = json.loads((out / "tokenizer_config.json").read_text())
    cfg.pop("auto_map", None)
    cfg["tokenizer_class"] = "Qwen2Tokenizer"
    (out / "tokenizer_config.json").write_text(json.dumps(cfg, indent=1, ensure_ascii=False))


def dream(gguf, hf, out_dir, bits=4):
    out, src = Path(out_dir), Path(hf)
    out.mkdir(parents=True, exist_ok=True)
    weights, meta = mx.load(str(gguf), return_metadata=True)
    if str(meta.get("general.architecture")) != "dream":
        raise ValueError("expected a Dream GGUF")
    group = 64
    converted, shard = {}, 0
    for name in sorted(k for k in weights if not k.endswith((".scales", ".biases"))):
        w = weights[name]
        stem = name.rsplit(".", 1)[0]
        if w.dtype == mx.uint32 and stem + ".scales" in weights:
            w = mx.dequantize(w, weights[stem + ".scales"], weights[stem + ".biases"],
                              group_size=32, bits=8)
        w = w.astype(mx.bfloat16)
        target = hf_name(name)
        if target.endswith(".weight") and w.ndim == 2 and "norm" not in target and bits < 16:
            q, s, b = mx.quantize(w, group_size=group, bits=bits)
            stem = target.removesuffix(".weight")
            converted.update({target: q, stem + ".scales": s, stem + ".biases": b})
        else:
            converted[target] = w
        mx.eval(converted)
        if sum(v.nbytes for v in converted.values()) > 2_000_000_000:
            mx.save_safetensors(str(out / f"model-{shard:05d}.safetensors"), converted, {"format": "mlx"})
            converted, shard = {}, shard + 1
    if converted:
        mx.save_safetensors(str(out / f"model-{shard:05d}.safetensors"), converted, {"format": "mlx"})
    cfg = json.loads((src / "config.json").read_text())
    for k in ("auto_map", "architectures"):
        cfg.pop(k, None)
    cfg["model_type"] = "qwen2"
    if bits < 16:
        cfg["quantization"] = {"group_size": group, "bits": bits}
    (out / "config.json").write_text(json.dumps(cfg, indent=1))
    copy_tokenizer(src, out)


def prepare(mode, src, out):
    if mode == "dream":
        dream(next(src.glob("*.gguf")), src, out)
    elif mode in ("lfm", "nano"):
        from mlx_lm.convert import convert

        # Keep the verified source unmodified so a conversion retry is offline.
        view = out.with_suffix(".source")
        if view.exists():
            shutil.rmtree(view)
        view.mkdir()
        try:
            for path in src.iterdir():
                if path.name != "config.json":
                    (view / path.name).symlink_to(path.resolve())
            cfg = json.loads((src / "config.json").read_text())
            if mode == "nano":
                rope = dict(cfg["rope_parameters"])
                cfg["rope_theta"] = rope.pop("rope_theta")
                cfg["rope_scaling"] = rope
            (view / "config.json").write_text(json.dumps(cfg))
            convert(str(view), mlx_path=str(out), quantize=True, q_bits=4)
        finally:
            shutil.rmtree(view)
    else:
        raise ValueError(f"unknown model preparation mode: {mode}")
    if (src / "LICENSE").is_file():
        shutil.copyfile(src / "LICENSE", out / "LICENSE")
    if (src / "README.md").is_file():
        shutil.copyfile(src / "README.md", out / "UPSTREAM.md")


if __name__ == "__main__":
    prepare(sys.argv[1], Path(sys.argv[2]), Path(sys.argv[3]))
