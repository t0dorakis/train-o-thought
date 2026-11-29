"""Word tools on the fast base model, in-process: alternatives with probabilities, and surprisal."""

import copy

import mlx.core as mx
from mlx_lm import load
from mlx_lm.models.cache import make_prompt_cache

def byte_spans(text, offsets, scores):
    # The fast tokenizer returns Unicode character indices, not UTF-8 offsets.
    byte_at = [0]
    for char in text:
        byte_at.append(byte_at[-1] + len(char.encode("utf-8")))
    return [(byte_at[s], byte_at[e], lp)
            for (s, e), lp in zip(offsets, scores, strict=True)
            if 0 <= s < e < len(byte_at)]


class Words:
    def __init__(self, path: str):
        self.model, self.tok = load(path)
        self.hf = self.tok._tokenizer
        vocab = self.hf.convert_ids_to_tokens(list(range(len(self.hf))))
        # tokens that start a new word ("▁word") and contain letters
        self.word_start = mx.array([bool(t) and t.startswith("▁") and any(c.isalpha() for c in t) for t in vocab])
        self.vocab = vocab
        self.lm = self.model.language_model if hasattr(self.model, "language_model") else self.model
        self.heads = {}

    def _candidate_prompt(self, prefix: str, suffix: str):
        full = self.tok.encode(prefix + suffix)
        # Keep at most the two language heads. An exact token prefix, not a text
        # prefix, is the condition for reuse. Never extend a cached KV in place.
        if prefix not in self.heads:
            ids = self.tok.encode(prefix)
            cache = make_prompt_cache(self.lm)
            mx.eval(self.lm(mx.array([ids]), cache=cache))
            if len(self.heads) == 2:
                del self.heads[next(iter(self.heads))]
            self.heads[prefix] = (ids, cache)
        ids, cache = self.heads[prefix]
        if len(full) <= len(ids) or full[:len(ids)] != ids:
            return full, make_prompt_cache(self.lm)
        return full[len(ids):], copy.deepcopy(cache)

    def candidates(self, prefix: str, suffix: str, pool: int) -> list:
        rest, cache = self._candidate_prompt(prefix, suffix)
        lp = self._lp(self.lm(mx.array([rest]), cache=cache)[0, -1])
        top = mx.argsort(-mx.where(self.word_start, lp, -mx.inf))[:pool].tolist()
        n = len(top)
        for c in cache:
            if getattr(c, "keys", None) is not None:
                c.keys = mx.repeat(c.keys, n, 0)
                c.values = mx.repeat(c.values, n, 0)
        seqs = [[t] for t in top]
        score = [float(lp[t]) for t in top]
        done = [False] * n
        cur = mx.array(top)[:, None]
        for _ in range(3):
            nl = self._lp(self.lm(cur, cache=cache)[:, -1])
            nxt = mx.argmax(nl, -1).tolist()
            for i, t in enumerate(nxt):
                piece = self.vocab[t]
                if not done[i] and (piece.startswith("▁") or not any(ch.isalpha() for ch in piece)):
                    done[i] = True
                if not done[i]:
                    seqs[i].append(t)
                    score[i] += float(nl[i, t])
            if all(done):
                break
            cur = mx.array(nxt)[:, None]
        return [(self.hf.decode(s), l) for s, l in zip(seqs, score)]

    def score(self, text: str) -> list:
        """Token spans in UTF-8 bytes, with each token scored by its predecessor."""
        enc = self.hf(text, return_offsets_mapping=True, add_special_tokens=True)
        ids = enc["input_ids"]
        cache = make_prompt_cache(self.model)
        scores = []
        # Bound the logits buffer (Gemma has a large vocabulary); retain KV
        # across chunks so a boundary does not change the conditioning context.
        for i in range(0, len(ids) - 1, 256):
            targets = ids[i + 1:i + 257]
            logits = self.model(mx.array([ids[i:i + len(targets)]]), cache=cache)[0].astype(mx.float32)
            selected = mx.take_along_axis(logits, mx.array(targets)[:, None], axis=-1)[:, 0]
            scores.extend((selected - mx.logsumexp(logits, axis=-1)).tolist())
        return byte_spans(text, enc["offset_mapping"][1:], scores)

    @staticmethod
    def _lp(x):
        x = x.astype(mx.float32)
        return x - mx.logsumexp(x, axis=-1, keepdims=True)
