"""Score prompt.md templates on held-out owner text with a local MLX base model.

Owner text stays outside Git: every path, the author name and all outputs are
arguments. The script holds only the candidate templates from
docs/research/2026-11-29-voice-prompting.md and an exact Python copy of the
engine's prompt rendering (engine-rs/src/{prompt,settings,voice}.rs).

Modes:
  render    print the prompt the engine would build for a TOT_HOME and samples dir
  validate  check that one-pass cached scoring equals a fresh pass per cut
  score     leave-one-out log-prob of the true next 5 words, plus greedy 12-token
            suggestions (first-word match, copy rate, label leakage), rows as JSONL
  report    aggregate rows into means and paired bootstrap intervals vs template A
  examples  sampled suggestions per template on given drafts

Run with the engine venv: engine/.venv/bin/python experiments/voice-prompt/score.py
"""

import argparse
import copy
import json
import math
import os
import random
import re
import sys
import time
from collections import defaultdict

SEPARATOR = "\n\n* * *\n\n"
DOC_CHARS = 6000
VOICE, DRAFT = "{{voice}}", "{{draft}}"

TEMPLATES = {
    "A": "This is my normal writing style:\n\n{{voice}}\n\n* * *\n\nAnd this is what we write right now\n\n{{draft}}",
    "B": "{{voice}}\n\n* * *\n\n{{draft}}",
    "C": "Collected essays and notes. Everything below was written by the same person, oldest first. "
         "The last piece is new and not finished yet.\n\n* * *\n\n{{voice}}\n\n* * *\n\n{{draft}}",
    "D": "Author: AUTHOR\nCollection: essays and notes, unedited drafts included\n\n* * *\n\n{{voice}}\n\n* * *\n\n{{draft}}",
    "E": "From my notebook:\n\n{{voice}}\n\n* * *\n\nNew piece, not finished:\n\n{{draft}}",
}
# Label text that must never start a suggestion (leakage guard).
LABELS = ["This is my", "And this is what", "Collected essays", "Everything below", "Author:",
          "Collection:", "From my notebook", "New piece", "* * *"]
WORD = re.compile(r"[\w’'-]+")


# ---------- exact engine copies ----------

def is_space(c):
    # Rust char::is_whitespace plus U+001C..U+001F (prompt.rs is_space).
    return c.isspace() or "\x1c" <= c <= "\x1f"


def rstrip_space(s):
    i = len(s)
    while i and is_space(s[i - 1]):
        i -= 1
    return s[:i]


def lstrip_space(s):
    i = 0
    while i < len(s) and is_space(s[i]):
        i += 1
    return s[i:]


def strip_space(s):
    return lstrip_space(rstrip_space(s))


def body(raw: bytes) -> str:
    """voice.rs body(): drop invalid UTF-8, universal newlines, trim."""
    text = raw.decode("utf-8", errors="ignore").replace("\r\n", "\n").replace("\r", "\n")
    return strip_space(text)


def share_cut(text, share):
    """settings.rs share_cut()."""
    if share == 1.0:
        return text
    limit = int(len(text) * share)
    if limit >= len(text):
        return text
    prefix, nxt = text[:limit], text[limit]
    if is_space(nxt) or (prefix and is_space(prefix[-1])):
        return rstrip_space(prefix)
    for i in range(len(prefix) - 1, -1, -1):
        if is_space(prefix[i]):
            return rstrip_space(prefix[:i])
    return ""


def doc_tail(text):
    """prompt.rs doc_tail()."""
    text = text.rstrip(" \t")
    if len(text) > DOC_CHARS:
        tail = text[len(text) - DOC_CHARS:]
        return tail.split(" ", 1)[1] if " " in tail else tail
    return text


def render(template, draft, texts):
    """prompt.rs render(); texts = [(path, cut)] in path order, each switched on and nonempty."""
    parts = []
    while True:
        found = None
        start = 0
        while found is None:
            i = template.find("{{", start)
            if i < 0:
                break
            for word in (VOICE, DRAFT):
                if template.startswith(word, i):
                    found = (i, word)
                    break
            start = i + 1
        if found is None:
            break
        i, word = found
        if i > 0:
            parts.append(template[:i])
        template = template[i + len(word):]
        if word == DRAFT:
            parts.append(doc_tail(draft))
        elif not texts:
            if template.startswith(SEPARATOR):
                template = template[len(SEPARATOR):]
        else:
            for j, (_, cut) in enumerate(texts):
                if j:
                    parts.append(SEPARATOR)
                parts.append(cut)
    if template:
        parts.append(template)
    return "".join(parts)


def shape(raw, text, max_sentences=1, hit_limit=False):
    """prompt.rs shape()."""
    stop = "\n" if max_sentences == 1 else "\n\n"
    if max_sentences == 1:
        line = raw
        while "\n" in line:
            first, rest = line.split("\n", 1)
            if strip_space(first):
                break
            line = rest
        raw = line
    if stop in raw:
        line, hit_limit = raw.split(stop, 1)[0], False
    else:
        line = raw
    line = line.replace("\n", " ")
    s = line
    for i, ch in enumerate(line):
        if ch != "*":
            continue
        nxt = line[i + 1] if i + 1 < len(line) else None
        if nxt == "*" or (nxt is not None and is_space(nxt) and line[i + 2:i + 3] == "*"):
            s = line[:i - 1] if i > 0 and is_space(line[i - 1]) else line[:i]
            break
    if hit_limit and " " in strip_space(s):
        t = rstrip_space(s)
        if " " in t:
            s = t.rsplit(" ", 1)[0]
    count = 0
    for i, ch in enumerate(s):
        if ch in ".!?…":
            after = s[i + 1:].lstrip("\"'”’)")
            if not after or ("A" <= after[0] <= "Z") or after[0] in "ÄÖÜ" or is_space(after[0]):
                count += 1
                if count == max(1, max_sentences):
                    s = s[:len(s) - len(after)]
                    break
    if text.endswith((" ", "\t", "\n")):
        s = lstrip_space(s)
    return rstrip_space(s)


def engine_texts(samples_dir, settings):
    """settings.rs Choices::active() over voice.rs files(): sorted relative paths, symlinks skipped."""
    found = []
    stack = [samples_dir]
    while stack:
        d = stack.pop()
        try:
            entries = list(os.scandir(d))
        except OSError:
            continue
        for e in entries:
            if e.is_dir(follow_symlinks=False):
                stack.append(e.path)
            elif e.is_file(follow_symlinks=False) and os.path.splitext(e.name)[1] in (".md", ".txt"):
                found.append(e.path)
    out = []
    for path in sorted(found, key=lambda p: os.path.relpath(p, samples_dir)):
        rel = os.path.relpath(path, samples_dir)
        choice = settings.get("texts", {}).get(rel, {})
        if not choice.get("on", False):
            continue
        cut = share_cut(body(open(path, "rb").read()), float(choice.get("share", 1.0)))
        if cut:
            out.append((rel, cut))
    return out


# ---------- data ----------

def paragraphs(text):
    return [p for p in (strip_space(x) for x in re.split(r"\n[ \t]*\n", text)) if p]


def grams(text, n):
    w = re.findall(r"\w+", text.lower())
    return {tuple(w[i:i + n]) for i in range(len(w) - n + 1)}


def filter_leak(text, held_out, n=4):
    """Drop every sentence of text that shares an n-gram with held_out, also across joins."""
    bad = grams(held_out, n)
    paras = []
    for para in paragraphs(text):
        kept = [s for s in re.split(r"(?<=[.!?…])\s+", para) if not (grams(s, n) & bad)]
        i = 0
        while i + 1 < len(kept):
            if grams(kept[i] + " " + kept[i + 1], n) & bad:
                del kept[i + 1]
            else:
                i += 1
        if kept:
            paras.append(" ".join(kept))
    out = "\n\n".join(paras)
    assert not (grams(out, n) & bad)
    return out


def cut_points(p, step=6):
    """Word-boundary cuts (char index after a single space between words, as bench.rs) with at
    least 5 words after. Short: first sentence end plus cuts at chars 100-400. Long: bench's
    region (char > 800, > 80 chars left), at most 20. Cuts are >= step words apart so the
    5-word targets never overlap."""
    bounds = []  # (char index of cut, word index)
    w = 0
    for j in range(1, len(p) - 1):
        if p[j] == " " and not is_space(p[j - 1]) and not is_space(p[j + 1]):
            w += 1
            bounds.append((j + 1, w))
    nwords = w + 1
    bounds = [(c, wi) for c, wi in bounds if nwords - wi >= 5]

    def pick(cands, taken):
        out = []
        for c, wi in cands:
            if all(abs(wi - t) >= step for t in taken + [x[1] for x in out]):
                out.append((c, wi))
        return out

    first = [(c, wi) for c, wi in bounds if c >= 20 and p[c - 2] in ".!?"][:1]
    short = first + pick([b for b in bounds if 100 <= b[0] <= 400], [wi for _, wi in first])
    long_ = [b for b in bounds if b[0] - 1 > 800 and len(p) - (b[0] - 1) > 80]
    long_ = pick(long_, [wi for _, wi in short])
    if len(long_) > 20:
        long_ = [long_[(2 * i + 1) * len(long_) // 40] for i in range(20)]
    cuts = [(c, "short") for c, _ in sorted(short)] + [(c, "long") for c, _ in long_]
    out = []
    for c, kind in cuts:
        m = re.match(r"\S+(?:\s+\S+){4}", p[c:])
        out.append({"cut": c, "kind": kind, "target": p[c - 1:c + m.end()]})
    return out


def conditions(owner, distilled, only):
    """Voice builders: name -> fn(k) returning [(path, cut)] for held-out paragraph k."""
    paras = owner
    conds = {}

    def rest(k):
        return "\n\n".join(p for i, p in enumerate(paras) if i != k)

    def one(share):
        return lambda k: [("owner/text.md", share_cut(rest(k), share))]

    def six(share):
        return lambda k: [(f"owner/p{i}.md", share_cut(p, share)) for i, p in enumerate(paras)
                          if i != k and share_cut(p, share)]

    for share in (1.0, 0.5, 0.25):
        conds[f"one@{share}"] = one(share)
        conds[f"six@{share}"] = six(share)
    conds["none"] = lambda k: []
    for name, text in distilled.items():
        def fab(k, text=text, name=name):
            return [(f"{name}/voice.md", filter_leak(text, paras[k]))]

        def matched(k, fab=fab):
            f, o = fab(k)[0][1], rest(k)
            return [("owner/text.md", share_cut(o, min(1.0, len(f) / len(o))))]
        conds[f"{name}-filtered"] = fab
        conds[f"owner@{name}-budget"] = matched
    return {k: v for k, v in conds.items() if not only or k in only}


# ---------- model ----------

class Scorer:
    def __init__(self, path):
        import mlx.core as mx
        from mlx_lm import load
        from mlx_lm.models.cache import make_prompt_cache
        self.mx, self.make_cache = mx, make_prompt_cache
        self.model, self.tok = load(path)
        self.hf = self.tok._tokenizer
        self.eos = set(self.tok.eos_token_ids)

    def ids(self, text):
        return self.hf(text, add_special_tokens=True)["input_ids"]

    def check_server_encoding(self, text):
        # mlx_lm.server raw completion encodes with tokenizer.encode(request.prompt).
        return list(self.tok.encode(text)) == list(self.ids(text))

    def run(self, ids, breaks, want, gen_tokens=12, chunk=2048):
        """One forward pass over ids. want: positions t whose token log-prob given ids[:t] is
        returned. breaks: prefix lengths where a greedy continuation forks off the cache."""
        mx = self.mx
        cache = self.make_cache(self.model)
        lps, gens = {}, {}
        end = max([len(ids) if not want else max(want) + 1] + list(breaks))
        stops = sorted(set(breaks) | {end})
        pos, last = 0, None
        for stop in stops:
            while pos < stop:
                n = min(chunk, stop - pos)
                logits = self.model(mx.array([ids[pos:pos + n]]), cache=cache)[0]
                rows = [t for t in range(pos + 1, pos + n + 1) if t in want]
                if rows:
                    lp = logits[mx.array([t - 1 - pos for t in rows])].astype(mx.float32)
                    lp = lp - mx.logsumexp(lp, axis=-1, keepdims=True)
                    tgt = mx.array([ids[t] for t in rows])[:, None]
                    lps.update(zip(rows, mx.take_along_axis(lp, tgt, axis=-1)[:, 0].tolist()))
                last = logits[-1]
                mx.eval(last)
                pos += n
            if stop in breaks:
                gens[stop] = self.generate(copy.deepcopy(cache), last, gen_tokens)
        return lps, gens

    def generate(self, cache, last, n, temperature=0.0, keys=None):
        mx = self.mx
        out, logits = [], last
        for i in range(n):
            if temperature > 0:
                tok = int(mx.random.categorical(logits.astype(mx.float32) / temperature, key=keys[i]).item())
            else:
                tok = int(mx.argmax(logits).item())
            if tok in self.eos:
                return out, "stop"
            out.append(tok)
            if i + 1 < n:
                logits = self.model(mx.array([[tok]]), cache=cache)[0, -1]
        return out, "length"

    def continuation(self, prompt_ids, gen):
        head = prompt_ids[-6:]
        a, b = self.hf.decode(head), self.hf.decode(head + gen)
        return b[len(a):] if b.startswith(a) else self.hf.decode(gen)


# ---------- modes ----------

def cmd_render(a):
    template = open(os.path.join(a.home, "prompt.md"), encoding="utf-8").read()
    try:
        settings = json.load(open(os.path.join(a.home, ".train-o-thought", "settings.json")))
    except FileNotFoundError:
        settings = {}
    draft = open(a.draft, encoding="utf-8").read()
    sys.stdout.write(render(template, draft, engine_texts(a.samples, settings)))


def load_owner(a):
    owner = []
    for path in a.owner:
        owner += paragraphs(body(open(path, "rb").read()))
    distilled = {}
    for spec in a.distilled or []:
        name, path = spec.split("=", 1)
        distilled[name] = body(open(path, "rb").read())
    return owner, distilled


def words_in(seq, hay):
    n = len(seq)
    return n > 0 and any(hay[i:i + n] == seq for i in range(len(hay) - n + 1))


def plan_cuts(scorer, full, head, ids, cuts):
    plan = []
    for c in cuts:
        pc = full[:head + c["cut"] - 1]
        ip, is_ = scorer.ids(pc), scorer.ids(pc + c["target"])
        ok = is_ == ids[:len(is_)] and ip == is_[:len(ip)]
        plan.append((c, ip, is_, ok))
    return plan


def cmd_score(a):
    owner, distilled = load_owner(a)
    conds = conditions(owner, distilled, set(a.conditions.split(",")) if a.conditions else set())
    templates = {k: v.replace("AUTHOR", a.author) for k, v in TEMPLATES.items() if k in a.templates}
    scorer = Scorer(a.model)
    model_id = os.path.basename(a.model.rstrip("/"))
    done = set()
    if os.path.exists(a.out):
        for line in open(a.out, encoding="utf-8"):
            r = json.loads(line)
            done.add((r["model"], r["cond"], r["template"], r["para"]))
    out = open(a.out, "a", encoding="utf-8")
    t0 = time.time()
    cuts = {k: cut_points(p) for k, p in enumerate(owner)}
    for cond, build in conds.items():
        for tname, template in templates.items():
            for k, p in enumerate(owner):
                if (model_id, cond, tname, k) in done or not cuts[k]:
                    continue
                texts = build(k)
                full = render(template, p, texts)
                assert full.endswith(p) and template.endswith(DRAFT)
                head = len(full) - len(p)
                ids = scorer.ids(full)
                assert scorer.check_server_encoding(full)
                sample_words = [w.lower() for _, t in texts for w in WORD.findall(t)]
                plan = plan_cuts(scorer, full, head, ids, cuts[k])
                want = {t for c, ip, is_, ok in plan if ok for t in range(len(ip), len(is_))}
                breaks = [len(ip) for c, ip, is_, ok in plan if ok]
                lps, gens = scorer.run(ids, breaks, want, gen_tokens=a.gen_tokens)
                for c, ip, is_, ok in plan:
                    row = {"model": model_id, "cond": cond, "template": tname, "para": k,
                           "kind": c["kind"], "cut": c["cut"], "valid": ok,
                           "nbytes": len(c["target"].encode()), "voice_chars": sum(len(t) for _, t in texts),
                           "prompt_tokens": len(ip)}
                    if ok:
                        vals = [lps[t] for t in range(len(ip), len(is_))]
                        gen, finish = gens[len(ip)]
                        raw = scorer.continuation(ip, gen)
                        sug = shape(raw, p[:c["cut"] - 1], 1, finish == "length" and len(gen) >= a.gen_tokens)
                        got = [w.lower() for w in WORD.findall(sug)]
                        true = [w.lower() for w in WORD.findall(p[c["cut"]:])]
                        n = len(got)
                        row.update({
                            "ntok": len(vals), "lp_sum": sum(vals), "raw": raw, "suggestion": sug,
                            "fw": bool(got) and got[0] == true[0],
                            "f3": n >= 3 and got[:3] == true[:3],
                            "nwords": n,
                            "copy_sugg": n >= 3 and words_in(got, sample_words),
                            "copy_true": n >= 3 and words_in(true[:n], sample_words),
                            "leak": any(strip_space(sug).startswith(x) for x in LABELS),
                        })
                    out.write(json.dumps(row, ensure_ascii=False) + "\n")
                out.flush()
                print(f"{time.time() - t0:7.0f}s {model_id} {cond} {tname} p{k} cuts={len(plan)} "
                      f"invalid={sum(not x[3] for x in plan)} tokens={len(ids)}", flush=True)


def cmd_validate(a):
    """Cached one-pass scores and greedy forks must equal a fresh pass per cut."""
    owner, distilled = load_owner(a)
    scorer = Scorer(a.model)
    p = owner[a.para]
    texts = conditions(owner, distilled, {"one@1.0"})["one@1.0"](a.para)
    full = render(TEMPLATES["A"], p, texts)
    head = len(full) - len(p)
    ids = scorer.ids(full)
    allc = cut_points(p)
    cs = allc[:: max(1, len(allc) // a.n)][:a.n]
    plan = [x for x in plan_cuts(scorer, full, head, ids, cs) if x[3]]
    want = {t for _, ip, is_, _ in plan for t in range(len(ip), len(is_))}
    lps, gens = scorer.run(ids, [len(ip) for _, ip, _, _ in plan], want)
    worst, same, per_cut = 0.0, 0, []
    for _, ip, is_, _ in plan:
        lp2, g2 = scorer.run(is_, [len(ip)], set(range(len(ip), len(is_))), chunk=8192)
        span = range(len(ip), len(is_))
        worst = max([worst] + [abs(lps[t] - lp2[t]) for t in span])
        per_cut.append(abs(sum(lps[t] - lp2[t] for t in span) / len(span)))
        same += gens[len(ip)][0] == g2[len(ip)][0]
    print(json.dumps({"cuts": len(plan), "max_abs_token_lp_diff": worst, "greedy_identical": same,
                      "per_cut_mean_abs_diff": sum(per_cut) / len(per_cut), "per_cut_max_abs_diff": max(per_cut),
                      "server_encoding_matches": scorer.check_server_encoding(full),
                      "bos_first": ids[0] == scorer.hf.bos_token_id}))


def boot(diffs, clusters, iters=10000, seed=0):
    rng = random.Random(seed)
    n = len(diffs)
    cut = sorted(sum(diffs[rng.randrange(n)] for _ in range(n)) / n for _ in range(iters))
    by = defaultdict(list)
    for d, c in zip(diffs, clusters):
        by[c].append(d)
    keys = list(by)
    cl = []
    for _ in range(iters):
        flat = [d for _ in keys for d in by[keys[rng.randrange(len(keys))]]]
        cl.append(sum(flat) / len(flat))
    cl.sort()
    lo, hi = int(0.025 * iters), int(0.975 * iters) - 1
    return (cut[lo], cut[hi]), (cl[lo], cl[hi])


def cmd_report(a):
    rows = [json.loads(x) for path in a.rows for x in open(path, encoding="utf-8")]
    invalid = sum(not r["valid"] for r in rows)
    rows = [r for r in rows if r["valid"]]
    groups = defaultdict(dict)
    for r in rows:
        groups[(r["model"], r["cond"])][(r["template"], r["para"], r["cut"])] = r
    tick = "\x60"
    only = set(a.only.split(",")) if a.only else None
    lines = [f"Invalid (token boundary) rows dropped: {invalid}."]
    for (model, cond), g in sorted(groups.items()):
        if only and cond not in only:
            continue
        tmpls = sorted({k[0] for k in g})
        keys = sorted({(k[1], k[2]) for k in g})
        keys = [x for x in keys if all((t,) + x in g for t in tmpls)]
        lines.append(f"\n**{model}, voice {tick}{cond}{tick}**: {len(keys)} cuts from "
                     f"{len({x[0] for x in keys})} held-out paragraphs, mean voice "
                     f"{sum(g[(tmpls[0],) + x]['voice_chars'] for x in keys) / len(keys):.0f} chars\n")
        lines.append("| Template | Log-prob/token | Bits/byte | Diff vs A, all [95% CI cuts] [95% CI paragraphs] "
                     "| Diff short [CI cuts] | Diff long [CI cuts] | First word | First 3 | Copy sugg / owner | Leak |")
        lines.append("|---|---:|---:|---|---|---|---:|---:|---|---:|")
        m = lambda r: r["lp_sum"] / r["ntok"]
        for t in tmpls:
            rs = [g[(t,) + x] for x in keys]
            mean = sum(map(m, rs)) / len(rs)
            bpb = sum(-r["lp_sum"] / math.log(2) / r["nbytes"] for r in rs) / len(rs)
            cells = []
            for kind in (None, "short", "long"):
                sel = [x for x in keys if kind is None or g[(t,) + x]["kind"] == kind]
                if t == "A" or "A" not in tmpls or not sel:
                    cells.append("-")
                    continue
                d = [m(g[(t,) + x]) - m(g[("A",) + x]) for x in sel]
                ci, cl = boot(d, [x[0] for x in sel], iters=a.iters)
                cell = f"{sum(d) / len(d):+.3f} (n={len(d)}) [{ci[0]:+.3f}, {ci[1]:+.3f}]"
                if kind is None:
                    cell += f" [{cl[0]:+.3f}, {cl[1]:+.3f}]"
                cells.append(cell)
            fw = sum(r["fw"] for r in rs) / len(rs)
            f3 = sum(r["f3"] for r in rs) / len(rs)
            elig = [r for r in rs if r["nwords"] >= 3]
            cs = sum(r["copy_sugg"] for r in elig) / max(1, len(elig))
            ct = sum(r["copy_true"] for r in elig) / max(1, len(elig))
            lines.append(f"| {t} | {mean:.3f} | {bpb:.3f} | {cells[0]} | {cells[1]} | {cells[2]} | {fw:.0%} | {f3:.0%} "
                         f"| {cs:.0%} / {ct:.0%} (n={len(elig)}) | {sum(r['leak'] for r in rs)} |")
    if a.ref:
        lines.append(f"\n**Voice settings vs {tick}{a.ref}{tick}, same template, paired by cut**\n")
        lines.append("| Model | Template | Voice | Cuts | Diff, all [95% CI cuts] [95% CI paragraphs] | Diff short [CI cuts] "
                     "| Diff long [CI cuts] | First word |")
        lines.append("|---|---|---|---:|---|---|---|---:|")
        m = lambda r: r["lp_sum"] / r["ntok"]
        for model in sorted({k[0] for k in groups}):
            ref = groups.get((model, a.ref))
            if not ref:
                continue
            for t in a.settings_templates:
                for (mm, cond), g in sorted(groups.items()):
                    if mm != model or cond == a.ref:
                        continue
                    keys = [k for k in g if k[0] == t and k in ref]
                    if not keys:
                        continue
                    cells = []
                    for kind in (None, "short", "long"):
                        sel = [k for k in keys if kind is None or g[k]["kind"] == kind]
                        d = [m(g[k]) - m(ref[k]) for k in sel]
                        ci, cl = boot(d, [k[1] for k in sel], iters=a.iters)
                        cell = f"{sum(d) / len(d):+.3f} [{ci[0]:+.3f}, {ci[1]:+.3f}]"
                        cells.append(cell + (f" [{cl[0]:+.3f}, {cl[1]:+.3f}]" if kind is None else ""))
                    fw = sum(g[k]["fw"] for k in keys) / len(keys)
                    lines.append(f"| {model} | {t} | {cond} | {len(keys)} | {cells[0]} | {cells[1]} | {cells[2]} | {fw:.0%} |")
    print("\n".join(lines))


def cmd_examples(a):
    owner, _ = load_owner(a)
    texts = [("owner/text.md", "\n\n".join(owner))]
    scorer = Scorer(a.model)
    mx = scorer.mx
    result = {}
    for tname, template in TEMPLATES.items():
        template = template.replace("AUTHOR", a.author)
        for draft in a.draft:
            prompt = render(template, draft, texts)
            ids = scorer.ids(prompt)
            got = []
            for seed in range(a.n):
                cache = scorer.make_cache(scorer.model)
                for i in range(0, len(ids), 256):
                    logits = scorer.model(mx.array([ids[i:i + 256]]), cache=cache)[0, -1]
                keys = mx.random.split(mx.random.key(seed), a.tokens)
                gen, finish = scorer.generate(cache, logits, a.tokens, temperature=a.temperature, keys=keys)
                got.append(shape(scorer.continuation(ids, gen), draft, 1, finish == "length"))
            result.setdefault(tname, {})[draft] = got
            print(tname, repr(draft[-40:]), got, flush=True)
    json.dump(result, open(a.out, "w", encoding="utf-8"), ensure_ascii=False, indent=1)


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="mode", required=True)
    r = sub.add_parser("render")
    r.add_argument("--home", required=True)
    r.add_argument("--samples", required=True)
    r.add_argument("--draft", required=True, help="file holding the draft text")
    for name in ("score", "validate", "examples"):
        s = sub.add_parser(name)
        s.add_argument("--model", required=True, help="model directory")
        s.add_argument("--owner", nargs="+", required=True, help="owner-written texts, split into paragraphs")
        s.add_argument("--distilled", nargs="*", help="NAME=PATH model-written voice texts (a separate condition)")
        s.add_argument("--author", default="AUTHOR", help="name for template D")
    sc = sub.choices["score"]
    sc.add_argument("--out", required=True)
    sc.add_argument("--templates", default="ABCDE")
    sc.add_argument("--conditions", default="", help="comma list; empty runs all")
    sc.add_argument("--gen-tokens", type=int, default=12)
    v = sub.choices["validate"]
    v.add_argument("--para", type=int, default=0)
    v.add_argument("--n", type=int, default=4)
    ex = sub.choices["examples"]
    ex.add_argument("--draft", nargs="+", required=True)
    ex.add_argument("--out", required=True)
    ex.add_argument("--n", type=int, default=3)
    ex.add_argument("--tokens", type=int, default=12)
    ex.add_argument("--temperature", type=float, default=0.6)
    rp = sub.add_parser("report")
    rp.add_argument("rows", nargs="+")
    rp.add_argument("--iters", type=int, default=10000)
    rp.add_argument("--ref", default="", help="also compare every voice setting with this one")
    rp.add_argument("--settings-templates", default="AB")
    rp.add_argument("--only", default="", help="comma list of voice settings for the per-template tables")
    a = ap.parse_args()
    {"render": cmd_render, "score": cmd_score, "validate": cmd_validate, "report": cmd_report,
     "examples": cmd_examples}[a.mode](a)


if __name__ == "__main__":
    main()
