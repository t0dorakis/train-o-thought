"""Word tools on the fast base model, in-process: alternatives with probabilities, and surprisal."""

import math
import re
import threading

import mlx.core as mx
from mlx_lm import load

WORD = re.compile(r"[^\W\d_](?:[\w'’-]*\w)?", re.UNICODE)
MAX_BEFORE_CHARS = 1500
STOP = set("a an the of to in on at by for from with about around into onto over under and or but nor so yet as than that this these those it its he she they we you i me him her them us my his their our your is was were be been are am do did does has had have not no der die das den dem des ein eine einen einem einer und oder aber im in an auf aus bei mit nach von vor zu zum zur für über unter um ist war sind hat habe ich du er sie es wir ihr nicht auch so als wie".split())
MAX_SURPRISE_CHARS = 6000


class Words:
    def __init__(self, path: str, lock: threading.Lock):
        self.model, self.tok = load(path)
        self.hf = self.tok._tokenizer
        self.lock = lock
        vocab = self.hf.convert_ids_to_tokens(list(range(len(self.hf))))
        # tokens that start a new word ("▁word") and contain letters
        self.word_start = mx.array([bool(t) and t.startswith("▁") and any(c.isalpha() for c in t) for t in vocab])
        self.vocab = vocab

    def _logprobs(self, ids: list[int]) -> mx.array:
        logits = self.model(mx.array([ids]))[0].astype(mx.float32)
        return logits - mx.logsumexp(logits, axis=-1, keepdims=True)

    def _fit(self, ids: list[int], words: list[str], after: str, lead_space: bool) -> list[float]:
        """log p(word + next few words | before), batched, for each candidate word."""
        bos = self.tok.bos_token_id
        seqs, starts = [], []
        for w in words:
            short = " ".join(after.split()[:3])
            sep = after[: len(after) - len(after.lstrip())] or ("" if after[:1] in ",.;:!?" else " ")
            cont = self.tok.encode((" " if lead_space else "") + w + (sep + short if short and after[:1] not in ",.;:!?" else after[:1]))
            if cont and cont[0] == bos:
                cont = cont[1:]
            seqs.append(ids + cont)
            starts.append(len(ids))
        width = max(len(s) for s in seqs)
        pad = [s + [0] * (width - len(s)) for s in seqs]
        logits = self.model(mx.array(pad)).astype(mx.float32)
        lp = logits - mx.logsumexp(logits, axis=-1, keepdims=True)
        scores = []
        for i, s in enumerate(seqs):
            idx = mx.array(s[starts[i]:])
            rows = lp[i, starts[i] - 1 : len(s) - 1]
            scores.append(float(mx.take_along_axis(rows, idx[:, None], axis=-1).sum()))
        return scores

    def alternatives(self, before: str, word: str, k: int = 8, after: str = "") -> dict:
        """Words that could stand where 'word' stands, given the text before it."""
        before = before[-MAX_BEFORE_CHARS:]
        ctx = before.rstrip(" ")
        lead_space = before.endswith(" ") or before == ""
        ids = self.tok.encode(ctx)
        with self.lock:
            lp = self._logprobs(ids)[-1]
            masked = mx.where(self.word_start if lead_space else mx.ones_like(self.word_start), lp, -mx.inf)
            top = mx.argsort(-masked)[: k * 5].tolist()
            first = [float(mx.exp(lp[t])) for t in top]
            # extend all candidates together, one batched forward per extra token
            seqs = [[t] for t in top]
            probs = list(first)
            done = [False] * len(top)
            for _ in range(3):
                batch = mx.array([ids + sq for sq in seqs])
                logits = self.model(batch)[:, -1].astype(mx.float32)
                nlp = logits - mx.logsumexp(logits, axis=-1, keepdims=True)
                nxt = mx.argmax(nlp, axis=-1).tolist()
                for i, n in enumerate(nxt):
                    if done[i]:
                        seqs[i].append(seqs[i][-1])  # keep batch rectangular; ignored later
                        continue
                    piece = self.vocab[n]
                    if piece.startswith("▁") or not any(c.isalpha() for c in piece.replace("▁", "")):
                        done[i] = True
                        seqs[i].append(seqs[i][-1])
                        continue
                    seqs[i].append(n)
                    probs[i] *= float(mx.exp(nlp[i, n]))
                if all(done):
                    break
            cands = []
            for i, sq in enumerate(seqs):
                real, prev = [sq[0]], sq[0]
                for t in sq[1:]:
                    if t == prev and len(real) == len([x for x in real]):  # padding repeats
                        pass
                    prev = t
                # rebuild the real tokens: padding repeats the last token, so stop at the first repeat
                real = [sq[0]]
                for t in sq[1:]:
                    if t == real[-1]:
                        break
                    real.append(t)
                w = self.hf.decode(real).strip()
                if WORD.fullmatch(w):
                    cands.append((w, probs[i]))
            p_orig = self.score_word(ids, word, lead_space)
            # rerank the best unique candidates by how well they fit the words after
            uniq, seen0 = [], {word.lower()}
            for cw, cp in sorted(cands, key=lambda x: -x[1]):
                if cw.lower() in seen0 or (word.lower() not in STOP and cw.lower() in STOP):
                    continue
                seen0.add(cw.lower())
                uniq.append(cw)
                if len(uniq) >= k * 6:
                    break
            if after.strip() and uniq:
                fit = self._fit(ids, [word] + uniq, after, lead_space)
                m = max(fit)
                z = sum(math.exp(f - m) for f in fit)
                share = [math.exp(f - m) / z for f in fit]
                p_orig = share[0]
                cands = list(zip(uniq, share[1:]))
        content = word.lower() not in STOP
        seen, out = set(), []
        for w, p in sorted(cands, key=lambda x: -x[1]):
            key = w.lower()
            if key in seen or key == word.lower() or (content and key in STOP):
                continue
            seen.add(key)
            if word[:1].isupper() and not w[:1].isupper():
                w = w[:1].upper() + w[1:]
            out.append({"word": w, "p": round(p, 5)})
            if len(out) >= k:
                break
        return {"alternatives": out, "p_original": round(p_orig, 5)}

    def score_word(self, ids: list[int], word: str, lead_space: bool) -> float:
        w_ids = self.tok.encode((" " if lead_space else "") + word)
        # drop a BOS the tokenizer may add
        bos = self.tok.bos_token_id
        if w_ids and w_ids[0] == bos:
            w_ids = w_ids[1:]
        lp = self._logprobs(ids + w_ids)
        n = len(ids)
        s = sum(float(lp[n - 1 + i, w_ids[i]]) for i in range(len(w_ids)))
        return float(mx.exp(mx.array(s)))

    def surprise(self, text: str) -> list[dict]:
        """Probability of every word in text given what comes before it. Offsets are UTF-8 byte offsets."""
        offset_chars = max(0, len(text) - MAX_SURPRISE_CHARS)
        part = text[offset_chars:]
        enc = self.hf(part, return_offsets_mapping=True, add_special_tokens=True)
        ids, offs = enc["input_ids"], enc["offset_mapping"]
        with self.lock:
            lp = self._logprobs(ids)
            tok_lp = [0.0] + mx.take_along_axis(lp[:-1], mx.array(ids[1:])[:, None], axis=-1)[:, 0].tolist()
        words = []
        ti = 0
        for m in WORD.finditer(part):
            s, e = m.span()
            total, any_tok = 0.0, False
            while ti < len(ids) and offs[ti][1] <= s:
                ti += 1
            j = ti
            while j < len(ids) and offs[j][0] < e:
                if offs[j][1] > offs[j][0]:
                    total += tok_lp[j]
                    any_tok = True
                j += 1
            if not any_tok or (s == 0 and offset_chars == 0):
                continue
            bs = len(text[: offset_chars + s].encode())
            be = bs + len(part[s:e].encode())
            words.append({"start": bs, "end": be, "p": round(float(mx.exp(mx.array(total))), 5)})
        return words
