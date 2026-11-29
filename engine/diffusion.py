"""Masked text diffusion on MLX: infill, renoise, continue and the engine's rewrite.

The models are ordinary mlx-lm Qwen2/Qwen3 checkpoints whose attention runs
without a causal mask. Dream shifts logits right by one position (it was
initialised from an autoregressive model and keeps "token i is predicted at
i-1"); the dLLM A2D models predict each token at its own position.
"""

from __future__ import annotations

import json
import random
import re
import time
from dataclasses import dataclass, field
from pathlib import Path

import mlx.core as mx
from mlx_lm import load

MASK_GLYPH = "\u2591"  # light shade, one per masked token in traces
BEFORE_TOKENS = 192  # rewrite window: context kept on each side of the span
AFTER_TOKENS = 96
MAX_SPAN_TOKENS = 64
MAX_STEPS = 16
GAP = re.compile(r"\[gap(?::(\d+))?\]")
SPAN = re.compile(r"\[\[(.*?)\]\]", re.S)


@dataclass
class Family:
    mask_id: int
    shift: bool
    eos_ids: tuple[int, ...]
    prefix: str  # hidden lead-in; Dream needs a token at position 0 because of the shift


FAMILIES = {
    # Dream-v0-Base-7B: <|mask|> 151666, <|endoftext|> 151643 doubles as pad.
    "dream": Family(mask_id=151666, shift=True, eos_ids=(151643,), prefix="<|beginoftext|>"),
    # dllm-hub A2D Qwen3: <|mask|> is the tokenizer's mask token (looked up at load).
    # It was tuned on chat data only: raw prose collapses into ",,,," unless the
    # text sits inside an assistant turn, so the frame opens one.
    "a2d": Family(mask_id=-1, shift=False, eos_ids=(151643, 151645), prefix="<|im_start|>assistant\n"),
}


@dataclass
class Result:
    op: str
    text: str
    generated: str
    tokens: int
    steps: int
    seq_len: int
    ms: int
    ms_per_step: float
    trace: list[str] = field(default_factory=list)

    def to_json(self) -> dict:
        return self.__dict__


class Diffuser:
    def __init__(self, model_dir: str, family: str):
        path = Path(model_dir).resolve(strict=True)
        self.model, self.tok = load(str(path))
        self.fam = FAMILIES[family]
        if self.fam.mask_id < 0:
            mid = self.tok.convert_tokens_to_ids("<|mask|>")
            if not isinstance(mid, int) or mid < 0:
                raise ValueError("tokenizer has no <|mask|> token")
            self.fam = Family(mid, self.fam.shift, self.fam.eos_ids, self.fam.prefix)
        self.name = path.name
        self.vocab = self.model.args.vocab_size

    # -- model -------------------------------------------------------------
    def logits(self, ids: list[int]) -> mx.array:
        """Bidirectional forward pass: no attention mask, no KV cache."""
        inner = self.model.model
        h = inner.embed_tokens(mx.array([ids]))
        for layer in inner.layers:
            h = layer(h, None, None)
        h = inner.norm(h)
        if self.model.args.tie_word_embeddings:
            out = inner.embed_tokens.as_linear(h)
        else:
            out = self.model.lm_head(h)
        out = out[0].astype(mx.float32)
        if self.fam.shift:
            out = mx.concatenate([out[:1], out[:-1]], axis=0)
        return out

    def encode(self, s: str) -> list[int]:
        return self.tok.encode(s, add_special_tokens=False) if s else []

    # -- sampler -----------------------------------------------------------
    def denoise(self, ids: list[int], span: tuple[int, int], steps: int, *, alg: str = "entropy",
                temperature: float = 0.0, top_p: float | None = None, eps: float = 1e-3,
                seed: int = 0, trace: bool = True, ban_eos: bool = False,
                view: tuple[int, int] | None = None):
        """Unmask every masked position of ids inside span over steps passes.

        Port of Dream's _sample (generation_utils.py): linear timesteps from 1 to
        eps; at step i a share 1 - s/t of the remaining masks is committed, chosen
        by confidence (maskgit_plus: top probability; entropy: negative entropy).
        """
        mx.random.seed(seed)
        x = list(ids)
        a, b = span
        va, vb = view or span  # what the trace shows
        steps = max(1, steps)
        ts = [1 - (1 - eps) * i / steps for i in range(steps + 1)]
        states: list[str] = [self.render(x, va, vb)] if trace else []
        t0 = time.perf_counter()
        done_steps = 0
        for i in range(steps):
            masked = [p for p in range(a, b) if x[p] == self.fam.mask_id]
            if not masked:
                break
            logits = self.logits(x)[mx.array(masked)]
            if ban_eos:
                bad = mx.zeros((self.vocab,))
                for e in self.fam.eos_ids:
                    bad[e] = -1e9
                logits = logits + bad
            # Never emit the mask token itself.
            logits[:, self.fam.mask_id] = -1e9
            conf, x0 = sample(logits, temperature, top_p, alg)
            n = len(masked)
            t, s = ts[i], ts[i + 1]
            # Dream's schedule, but every pass commits at least one token, so
            # steps is exactly the number of forward passes.
            k = n if i == steps - 1 else max(1, int(n * (1 - s / t) + 1e-6))
            if k > 0:
                order = mx.argsort(-conf)[:k]
                mx.eval(order, x0)
                x0l = x0.tolist()
                for j in order.tolist():
                    x[masked[j]] = x0l[j]
            done_steps += 1
            if trace:
                states.append(self.render(x, va, vb))
        ms = (time.perf_counter() - t0) * 1000
        return x, states, ms, done_steps

    def render(self, x: list[int], a: int, b: int) -> str:
        """Decode x[a:b], one glyph per still-masked token; EOS shown as nothing."""
        out, run = [], []
        for t in x[a:b]:
            if t == self.fam.mask_id:
                if run:
                    out.append(self.tok.decode(run))
                    run = []
                out.append(MASK_GLYPH)
            elif t not in self.fam.eos_ids:
                run.append(t)
        if run:
            out.append(self.tok.decode(run))
        return "".join(out)

    def _result(self, op, before, x, a, b, after_ids, states, ms, steps) -> Result:
        gen_ids = x[a:b]
        if op == "continue":  # a base model ends a text with EOS, then pads
            for j, t in enumerate(gen_ids):
                if t in self.fam.eos_ids:
                    gen_ids = gen_ids[:j]
                    break
        gen_ids = [t for t in gen_ids if t not in self.fam.eos_ids]
        generated = self.tok.decode(gen_ids)
        after = self.tok.decode(after_ids) if after_ids else ""
        return Result(op, before + generated + after, generated, b - a, steps, len(x),
                      round(ms), round(ms / max(steps, 1), 1), states)

    def _frame(self, before: str) -> list[int]:
        return self.encode(self.fam.prefix) + self.encode(before)

    # -- engine: rewrite one span ----------------------------------------------
    def _layer(self, layer, h, offset, ctx=None):
        """One Qwen2 block without a mask. ctx holds the cached keys and values of
        the context left and right of h; returns the new h and h's own keys/values."""
        attn = layer.self_attn
        x = layer.input_layernorm(h)
        B, L, _ = x.shape
        q = attn.q_proj(x).reshape(B, L, attn.n_heads, -1).transpose(0, 2, 1, 3)
        k = attn.k_proj(x).reshape(B, L, attn.n_kv_heads, -1).transpose(0, 2, 1, 3)
        v = attn.v_proj(x).reshape(B, L, attn.n_kv_heads, -1).transpose(0, 2, 1, 3)
        q, k = attn.rope(q, offset=offset), attn.rope(k, offset=offset)
        kk, vv = k, v
        if ctx is not None:
            kk = mx.concatenate([ctx[0], k, ctx[2]], axis=2)
            vv = mx.concatenate([ctx[1], v, ctx[3]], axis=2)
        o = mx.fast.scaled_dot_product_attention(q, kk, vv, scale=attn.scale, mask=None)
        h = h + attn.o_proj(o.transpose(0, 2, 1, 3).reshape(B, L, -1))
        return h + layer.mlp(layer.post_attention_layernorm(h)), k, v

    def _head(self, h) -> mx.array:
        inner = self.model.model
        h = inner.norm(h)
        out = inner.embed_tokens.as_linear(h) if self.model.args.tie_word_embeddings else self.model.lm_head(h)
        return out[0].astype(mx.float32)

    def _prefill(self, ids: list[int], a: int, b: int):
        """Full pass over the all-masked sequence. Returns the logits for the span
        and, per layer, the keys and values of the context outside x[a-1:b].

        Dual cache (Fast-dLLM): later steps recompute only x[a-1:b] and reuse the
        context's keys and values from this pass. Position a-1 is recomputed because
        Dream predicts token i at i-1."""
        h = self.model.model.embed_tokens(mx.array([ids]))
        ctx = []
        for layer in self.model.model.layers:
            h, k, v = self._layer(layer, h, 0)
            ctx.append((k[:, :, : a - 1], v[:, :, : a - 1], k[:, :, b:], v[:, :, b:]))
        logits = self._head(h)[a - 1 : b - 1]
        mx.eval(logits, ctx)
        return logits, ctx

    def _span_logits(self, x: list[int], a: int, b: int, ctx) -> mx.array:
        h = self.model.model.embed_tokens(mx.array([x[a - 1 : b]]))
        for layer, c in zip(self.model.model.layers, ctx):
            h, _, _ = self._layer(layer, h, a - 1, c)
        return self._head(h)[: b - a]

    def segments(self, ids: list[int], strip_space: bool) -> list:
        """A state for the app: decoded runs of settled tokens as strings, and the
        number of still-masked tokens between them as integers. EOS shows as nothing."""
        out: list = []
        run: list[int] = []
        for t in ids:
            if t == self.fam.mask_id:
                if run:
                    out.append(self.tok.decode(run))
                    run = []
                if out and isinstance(out[-1], int):
                    out[-1] += 1
                else:
                    out.append(1)
            elif t not in self.fam.eos_ids:
                run.append(t)
        if run:
            out.append(self.tok.decode(run))
        if strip_space and out and isinstance(out[0], str) and out[0].startswith(" "):
            out[0] = out[0][1:]
        return [s for s in out if s != ""]

    def rewrite(self, before: str, span: str, after: str, emit, cancelled=lambda: False,
                alternatives: int = 3, before_tokens: int = BEFORE_TOKENS,
                after_tokens: int = AFTER_TOKENS, max_steps: int = MAX_STEPS, cached: bool = True) -> None:
        """Regenerate span so it fits both sides, several times, and emit every state.

        Each alternative replaces exactly the characters of span: its leading and
        trailing whitespace stay. Emits {"alts","tokens","steps"} first, then
        {"alt","step","state"} per step, {"alt","text","keep"} per alternative and
        {"done":true,...} last. keep is false for a repeat or the original."""
        if not self.fam.shift:
            raise ValueError("rewrite supports the Dream family only")
        core = span.strip()
        if not core:
            raise ValueError("empty span")
        lead = span[: len(span) - len(span.lstrip())]
        trail = span[len(span.rstrip()):]
        left = before + lead
        # BPE words carry their leading space: let the span own it.
        moved = left.endswith(" ")
        if moved:
            left = left[:-1]
        n = len(self.encode((" " if moved else "") + core))
        if n > MAX_SPAN_TOKENS:
            raise ValueError("span too long")
        head = self.encode(self.fam.prefix) + (self.encode(left)[-before_tokens:] if before_tokens else [])
        tail = self.encode(trail + after)[:after_tokens]
        a, b = len(head), len(head) + n
        ids = head + [self.fam.mask_id] * n + tail
        steps = max(1, min(n, max_steps))
        emit({"alts": alternatives, "tokens": n, "steps": steps})
        t0 = time.perf_counter()
        logits0, ctx = self._prefill(ids, a, b)
        ts = [1 - (1 - 1e-3) * i / steps for i in range(steps + 1)]
        seen = {core}
        for j in range(alternatives):
            # The first alternative is the model's most likely span; the others sample.
            temperature, top_p = (0.0, None) if j == 0 else (0.8, 0.95)
            mx.random.seed(j)
            x = list(ids)
            for i in range(steps):
                if cancelled():
                    emit({"done": True, "cancelled": True})
                    return
                masked = [p for p in range(a, b) if x[p] == self.fam.mask_id]
                if not masked:
                    break
                if i == 0:
                    logits = logits0
                elif cached:
                    logits = self._span_logits(x, a, b, ctx)
                else:  # exact: a full pass per step, for comparisons
                    logits = self.logits(x)[a:b]
                logits = logits[mx.array([p - a for p in masked])]
                logits[:, self.fam.mask_id] = -1e9
                conf, x0 = sample(logits, temperature, top_p, "entropy")
                k = len(masked) if i == steps - 1 else max(1, int(len(masked) * (1 - ts[i + 1] / ts[i]) + 1e-6))
                order = mx.argsort(-conf)[:k]
                mx.eval(order, x0)
                x0l = x0.tolist()
                for q in order.tolist():
                    x[masked[q]] = x0l[q]
                emit({"alt": j, "step": i + 1, "state": self.segments(x[a:b], moved)})
            gen = [t for t in x[a:b] if t not in self.fam.eos_ids]
            text = self.tok.decode(gen).strip()
            keep = bool(text) and text not in seen
            seen.add(text)
            emit({"alt": j, "text": lead + text + trail, "keep": keep})
        emit({"done": True, "model": self.name, "ms": round((time.perf_counter() - t0) * 1000)})

    # -- operations ----------------------------------------------------------
    def infill(self, text: str, tokens: int = 12, steps: int | None = None, **kw) -> Result:
        """text holds one [gap] or [gap:N]; the gap is filled with N tokens."""
        m = GAP.search(text)
        if not m:
            raise ValueError("infill text needs a [gap] marker")
        n = int(m.group(1) or tokens)
        before, after = text[: m.start()], text[m.end():]
        # BPE words carry their leading space: let the gap own it.
        before = before[:-1] if before.endswith(" ") else before
        head, tail = self._frame(before), self.encode(after)
        ids = head + [self.fam.mask_id] * n + tail
        a, b = len(head), len(head) + n
        x, states, ms, done = self.denoise(ids, (a, b), steps or n, **kw)
        return self._result("infill", before, x, a, b, tail, states, ms, done)

    def renoise(self, text: str, strength: float = 1.0, tokens: int | None = None,
                steps: int | None = None, **kw) -> Result:
        """text marks one span as [[...]]. strength 1 regenerates all of it;
        lower values re-mask that share of its tokens at random and keep the rest.
        tokens (only with strength 1) lets the new span be longer or shorter."""
        m = SPAN.search(text)
        if not m:
            raise ValueError("renoise text needs a [[span]]")
        before, span, after = text[: m.start()], m.group(1), text[m.end():]
        if before.endswith(" ") and not span.startswith(" "):
            before, span = before[:-1], " " + span
        head, mid, tail = self._frame(before), self.encode(span), self.encode(after)
        rng = random.Random(kw.get("seed", 0))
        if strength >= 1:
            mid = [self.fam.mask_id] * (tokens or len(mid))
        else:
            # Re-mask whole words, never half a word.
            words, starts = [], [j for j, t in enumerate(mid) if j == 0 or self.tok.decode([t]).startswith((" ", "\n"))]
            for j, st in enumerate(starts):
                words.append(range(st, starts[j + 1] if j + 1 < len(starts) else len(mid)))
            for w in rng.sample(words, max(1, round(len(words) * strength))):
                for p in w:
                    mid[p] = self.fam.mask_id
        ids = head + mid + tail
        a, b = len(head), len(head) + len(mid)
        n_masked = sum(1 for t in mid if t == self.fam.mask_id)
        x, states, ms, done = self.denoise(ids, (a, b), steps or n_masked, **kw)
        return self._result("renoise", before, x, a, b, tail, states, ms, done)

    def continue_(self, text: str, tokens: int = 16, steps: int | None = None,
                  block: int | None = None, **kw) -> Result:
        """Append tokens. block splits the span into left-to-right blocks that are
        denoised one after another (LLaDA's semi-autoregressive mode); later
        blocks stay masked but visible while earlier ones resolve."""
        head = self._frame(text)
        ids = head + [self.fam.mask_id] * tokens
        a, b = len(head), len(ids)
        steps = steps or tokens
        block = block or tokens
        n_blocks = -(-tokens // block)
        per = max(1, steps // n_blocks)
        x, states, ms, done = ids, [], 0.0, 0
        for j in range(n_blocks):
            x, st, m, dn = self.denoise(x, (a + j * block, min(b, a + (j + 1) * block)), per,
                                        view=(a, b), **kw)
            states += st if j == 0 else st[1:]
            ms += m
            done += dn
            if any(t in self.fam.eos_ids for t in x[a:a + (j + 1) * block]):
                break  # the text ended; leave later blocks unfilled
        x = [t if t != self.fam.mask_id else self.fam.eos_ids[0] for t in x]
        return self._result("continue", text, x, a, b, [], states, ms, done)


def sample(logits: mx.array, temperature: float, top_p: float | None, alg: str):
    """Return (confidence, token) per row, after Dream's sample_tokens."""
    if temperature > 0:
        logits = logits / temperature
    if top_p is not None and top_p < 1:
        srt = -mx.sort(-logits, axis=-1)  # descending
        cum = mx.cumsum(mx.softmax(srt, axis=-1), axis=-1)
        # keep the smallest set whose mass reaches top_p (always keep the best)
        cutoff_idx = mx.sum(cum < top_p, axis=-1, keepdims=True)
        cutoff = mx.take_along_axis(srt, cutoff_idx, axis=-1)
        logits = mx.where(logits < cutoff, -1e9, logits)
    probs = mx.softmax(logits, axis=-1)
    if temperature > 0:
        x0 = mx.random.categorical(logits, axis=-1)
    else:
        x0 = mx.argmax(probs, axis=-1)
    if alg == "entropy":
        conf = mx.sum(probs * mx.log(probs + 1e-10), axis=-1)
    elif alg == "maskgit_plus":
        conf = mx.take_along_axis(probs, x0[:, None], axis=-1)[:, 0]
    elif alg == "random":
        conf = mx.random.uniform(shape=x0.shape)
    else:
        raise ValueError(f"unknown alg {alg}")
    return conf, x0


def run(d: Diffuser, req: dict) -> dict:
    op = req["op"]
    kw = {k: req[k] for k in ("steps", "alg", "temperature", "top_p", "seed", "trace", "ban_eos")
          if k in req}
    if op == "continue" and "block" in req:
        kw["block"] = req["block"]
    if op == "infill":
        r = d.infill(req["text"], tokens=req.get("tokens", 12), **kw)
    elif op == "renoise":
        r = d.renoise(req["text"], strength=req.get("strength", 1.0), tokens=req.get("tokens"), **kw)
    elif op == "continue":
        r = d.continue_(req["text"], tokens=req.get("tokens", 16), **kw)
    else:
        raise ValueError("op must be infill, renoise or continue")
    out = r.to_json()
    out["model"] = d.name
    return out


if __name__ == "__main__":
    import sys
    d = Diffuser(sys.argv[1], sys.argv[2])
    print(json.dumps(run(d, json.loads(sys.argv[3])), ensure_ascii=False, indent=1))
