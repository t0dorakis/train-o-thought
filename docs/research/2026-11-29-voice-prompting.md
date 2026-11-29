---
title: Prompting a base model to continue in the owner's voice
created: 2026-11-29
updated: 2026-11-29
status: draft
mode: standard
source-count: 28
---

# Prompting a base model to continue in the owner's voice

**Question.** The owner asked: "How does the model even know the initial text should be treated as my voice?" He also asked what popular writing-improvement skills can teach us. This page answers both. It ends with candidate `prompt.md` templates and a way to choose between them without leaking his texts into Git.

**Method.** Web search and page fetches on 2026-11-29. I opened every linked page. Several papers were read at the abstract only; those entries say so and cite only the abstract. Code facts come from `engine-rs/src/prompt.rs`, `models.rs`, `bench.rs`, `compare.rs` and `engine/words.py` on branch `fb-voice`.

**Short answer.** The model does not know. A base model only predicts the next token of one long document. The label "This is my normal writing style" is not an instruction it obeys; it is one more line of that document. The samples help for a mechanical reason: transformers continue patterns they saw earlier in the context. They help most when the whole prompt reads like a document where the owner's next words are the natural continuation, for example a collection of pieces by one writer whose last piece is unfinished. Whether the current labels help or hurt is an open question, and we can measure it.

## How the current prompt reaches the model

The owner's template renders as: label line, samples joined by `\n\n* * *\n\n`, the separator, a second label line, then the last 6,000 characters of the draft (trailing spaces and tabs removed). Three engine facts matter for any template:

- Nothing may follow `{{draft}}`. The model continues from the end of the prompt. The engine does not trim `prompt.md`: a newline after `{{draft}}` (many editors add one on save) goes into every prompt after the draft, so the model starts a new line instead of finishing the sentence. Check the owner's file for a trailing newline before any test.
- Texts are joined in path order (sorted relative paths under `samples/`), so the alphabetically last text sits right before the draft. Renaming files is the only way to reorder them.
- With no text switched on, the engine drops `{{voice}}` and the separator right after it. The current template then becomes "This is my normal writing style:" followed directly by "And this is what we write right now" and the draft.
- `shape()` keeps only the first non-blank line and cuts at `**` or `* *`. So `* * *` cannot leak into a suggestion, but `---`, `#` headers or other markers in a new template could appear as ghost text at a paragraph start.

## A. What writing skills encode

I read each skill's own `SKILL.md` or README.

- **stop-slop** (Hardik Pandya). A single skill file with eight rules: cut filler and adverbs; avoid formulas such as binary contrasts and dramatic fragments; use active voice with a human subject; be specific; address the reader directly; vary rhythm, prefer two items to three, drop em dashes; state facts without softening; cut quotable lines. It scores drafts on five 1-10 dimensions and revises below 35/50. [github.com/hardikpandya/stop-slop](https://github.com/hardikpandya/stop-slop/blob/main/SKILL.md)
  - *For ToT:* "state facts without softening" matches the vision. The rest is an editor's checklist for chat output, and none of it can go into a base-model prompt.
- **humanizer** (blader). 26 named AI patterns in five groups (staging, rhythm, inflation, formatting, chatbot leftovers), built on Wikipedia's list. Two rules stand out: a writer's sample overrides the patterns (em dashes stay if the writer uses them), and personal writing keeps its "opinions, uncertainty, mixed feelings, humor, and asides". [github.com/blader/humanizer](https://github.com/blader/humanizer/blob/main/SKILL.md)
  - *For ToT:* the owner's text is the authority, even over anti-AI rules. Never "clean" his habits.
- **Wikipedia: Signs of AI writing.** A volunteer-kept field guide: inflated significance, vague attributions, stock vocabulary, avoidance of plain "is", negative parallelism, the rule of three, chatbot remarks, markup debris. It warns that the signs are descriptive, not prescriptive, that humans and detectors are poor judges, and that fixing surface signs leaves the real problem in place. [en.wikipedia.org](https://en.wikipedia.org/wiki/Wikipedia:Signs_of_AI_writing)
  - *For ToT:* a ban list does not make text sound like anyone in particular. These signs are useful as a bench guard on suggestions (see Measurement), not as prompt text.
- **the-elements-of-style / writing-clearly-and-concisely** (obra). Strunk's 18 rules: active voice, positive form, concrete language, omit needless words, emphatic words at the end. [github.com/obra/the-elements-of-style](https://github.com/obra/the-elements-of-style/blob/main/skills/writing-clearly-and-concisely/SKILL.md)
  - *For ToT:* one general "good style" pulls every writer toward the same place. Use such rules only as goals the owner picks himself ("shorter sentences"), as VISION.md item 3 says.
- **Anthropic skills: internal-comms and doc-coauthoring.** internal-comms keeps one example file per message type and tells the model to follow it. doc-coauthoring asks the writer for feedback rather than direct edits "to learn their style", and checks drafts with a fresh reader. [internal-comms](https://github.com/anthropics/skills/blob/main/skills/internal-comms/SKILL.md), [doc-coauthoring](https://github.com/anthropics/skills/blob/main/skills/doc-coauthoring/SKILL.md)
  - *For ToT:* even chat-model skills steer by examples, not adjectives. Our Tab and Esc feedback is the same learning signal, for a later personal layer.
- **Voice-profile skills:** write-like-me (Marcus Nelson), claude-voice-analyzer, unslop. Each reads 3 to 8 of the writer's samples and writes a rule profile: sentence length, vocabulary, openings and endings, words the writer never uses, how they state opinions, personal tics "that must never be cleaned out". [write-like-me](https://github.com/marcusnelson/write-like-me-claude-skill), [voice-analyzer](https://github.com/aplaceforallmystuff/claude-voice-analyzer), [unslop](https://github.com/asavvin-pixel/unslop)
  - *For ToT:* a profile is a description, and a base model reads a description as text to continue, not as rules. The raw samples are the stronger signal (Jemama and Kumar below). A profile could feed the mirror view, never the completion prompt.

**What applies where.**

| Principle | Chat model | Base completion prompt | Fits the vision? |
|---|---|---|---|
| Ban lists of AI tells | Works as instruction | Likely harmful: listed words may prime themselves (my inference, untested) | Only as a measurement guard |
| Writer's sample overrides rules | Yes | Yes, it is the whole mechanism | Yes |
| Keep opinions, specifics, asides | Yes | Comes from the samples | Yes |
| Don't soften claims | Yes | Comes from the samples | Yes |
| One "good style" (Strunk) | Yes | No effect | Conflicts, unless the owner picks it as a goal |
| Rule profile from samples | Yes | Read as text, weak | Mirror view only |
| Detect, rewrite, re-check loops | Yes | Not applicable | Conflicts: the owner rethinks |

## B. Making a base model continue one author's voice

**Why samples work at all.**

- **In-context Learning and Induction Heads** (Olsson et al., Anthropic, 2022; abstract). Attention heads that complete [A][B] ... [A] with [B] form at the same time in-context learning appears, and the paper argues they may drive most of it. [arXiv 2209.11895](https://arxiv.org/abs/2209.11895)
  - *For ToT:* this is the honest answer to the owner's question. The model reuses patterns from earlier in the context; it does not "know" they are his voice.
- **Prompt Programming for Large Language Models** (Reynolds and McDonell, 2021). Write prompts that a human would plausibly continue in the desired way, and make them "inconsistent with undesired continuations". Examples can hurt: one example read as part of a consecutive narrative did worse than none ("semantic contamination"). [arXiv 2102.07350](https://arxiv.org/abs/2102.07350)
  - *For ToT:* the prompt should read like a real document by one writer. "And this is what we write right now" reads like a note to a helper, which makes chat-like or meta continuations more likely.
- *Background:* **GPT-3 Creative Fiction** (Gwern Branwen). The line "A new essay by Gwern Branwen (gwern.net):" produced convincing imitations without fine-tuning, and typos in a prompt can make the model predict a worse writer. [gwern.net/gpt-3](https://gwern.net/gpt-3)
  - *For ToT:* the apparent author of the document shapes the output. A name works for Gwern because he is in the training data; for the owner, a name can only signal "one person wrote all of this", which is a hypothesis to test.

**Metadata and framing.**

- **CTRL** (Keskar et al., Salesforce, 2019). Control codes "derived from structure that naturally co-occurs with raw text", such as domain or subreddit, steer style and content. [arXiv 1909.05858](https://arxiv.org/abs/1909.05858)
  - *For ToT:* the codes worked because the model was trained with them. Ours were not.
- **Metadata Conditioning Accelerates Language Model Pre-training** (Gao et al., ICML 2025; abstract). Prepending URLs during training lets a prompt steer the model with real or invented metadata at inference. [arXiv 2501.01956](https://arxiv.org/abs/2501.01956)
  - *For ToT:* metadata steers best when the model saw it in training, which is unknown for Gemma 4 and LFM2.5.
- **URLs Help, Topics Guide** (Fan et al., NeurIPS 2025; abstract). Topic and format metadata are "effective for steering outputs". [arXiv 2505.16570](https://arxiv.org/abs/2505.16570)
  - *For ToT (all three):* Gemma and LFM were not trained with these codes, so a header steers only as far as similar headers appeared in ordinary web text. It is cheap to test, and its gain must be measured.
- **In-context Pretraining** (Shi et al., 2023; abstract). Training on sequences of related documents improves in-context learning (+8%) and faithfulness to prior context (+16%). [arXiv 2310.10638](https://arxiv.org/abs/2310.10638)
  - *For ToT:* models learn to use related earlier documents. A prompt that presents samples and draft as one connected collection plays to that.

**How many samples, and where.**

- **How Well Do LLMs Imitate Human Writing Style?** (Jemama and Kumar, IEEE UEMCON 2025). Five instruct models (Llama, Qwen, Mixtral). Style-match accuracy was under 7% from a statistical style profile alone, 68-95% from one paragraph, 91-100% from two, and 97-100% when the model continued the author's own half essay. Caveats: instruct models only, the "completion" condition was an instructed continuation, the classifier is the authors' own, and the paper contradicts itself on some numbers. [arXiv 2509.24930](https://arxiv.org/abs/2509.24930)
  - *For ToT:* the owner's own draft is the strongest style signal. Evidence from instruct models only; for our base models this is a hypothesis. Samples help most when the draft is short.
- **Catch Me If You Can? Not Yet** (Wang et al., EMNLP 2025 Findings). Six chat models (GPT-4o, Gemini, Gemma-3-27B and others) with instruction-style prompts, 400+ authors, five samples each. 5-shot beat 0-shot, but blogs and forums stayed hard (blog verification 17-21%). Going from 2 to 10 samples changed little. Samples picked for similar content made attribution worse (Enron 69 to 36). Giving the model the start of the real text raised the share judged human. [arXiv 2509.14543](https://arxiv.org/abs/2509.14543)
  - *For ToT:* more sample text is not automatically better, and samples on the same topic as the draft can hurt. Test the share setting rather than maxing it.
- **How Well Can LLMs Impersonate Individual Authors?** (Gupta and Ishihara, 2026 preprint; abstract). The best imitator, Gemini 3 Pro, "extensively copied and reused sentences and phrases" from the samples, more than human authors reuse their own. Consistent samples predicted success best. [arXiv 2611.05771](https://arxiv.org/abs/2611.05771)
  - *For ToT:* good style scores can hide copying. Measure verbatim reuse next to any style score.
- **Lost in the Middle** (Liu et al., TACL 2024; abstract). Models use information at the start or end of a long context best and the middle worst. [arXiv 2307.03172](https://arxiv.org/abs/2307.03172)
  - *For ToT:* the draft already sits at the end. Whether the most typical sample should come last, right before the draft, is a hypothesis for the sweep; the paper tested retrieval, not style.
- **Learning to Break the Loop** (Xu et al., NeurIPS 2022; abstract) and **Repetition In Repetition Out** (Li et al., NeurIPS 2023; abstract). The more often a sentence already appears in the context, the more likely the model repeats it, and repetition in data drives degeneration. [arXiv 2206.02369](https://arxiv.org/abs/2206.02369), [arXiv 2310.10226](https://arxiv.org/abs/2310.10226)
  - *For ToT:* repeated boilerplate across samples (sign-offs, headers, the same opening) invites loops and copying.- **Low-Resource Authorship Style Transfer** (Patel et al., 2022-2024; abstract). With 16 Reddit posts (~500 words) per author, an in-context method was the strongest baseline, but no method mastered non-famous authors. [arXiv 2212.08986](https://arxiv.org/abs/2212.08986)
  - *For ToT:* the owner is a non-famous author, so expect prompting alone to fall short of his full voice.
- **Predicting Steering Vectors and Adapter Weights for Few-Shot Author-Style Transfer** (Popp et al., W-NUT 2026; abstract). Fine-tuning captures most of the style signal but "forfeits fluency"; a hypernetwork that predicts LoRA adapters gave the best trade-off. [arXiv 2610.03163](https://arxiv.org/abs/2610.03163)
  - *For ToT:* prompting has a ceiling for everyday authors. A personal layer (VISION item 2) is the next step after the prompt, and it must win the same blind test.

**Base versus instruct.**

- **The Unlocking Spell on Base LLMs** (Lin et al., 2023; abstract). Base and aligned models decode nearly identically at most positions; the differences sit mostly on stylistic tokens. [arXiv 2312.01552](https://arxiv.org/abs/2312.01552)
  - *For ToT:* alignment changes style first, which is what we want to keep from the owner. The earlier research page covers the base-model evidence (Padmakumar and He; Reinhart et al.).
- No source I opened compares base and instruct models on imitating a given person's voice. The imitation papers above test chat or instruct models only.
  - *For ToT:* our own measurement below is the first evidence for base models on the owner's voice.

**Our models.**

- **Gemma 4** model card: pre-trained and instruction-tuned variants, 128K context for E2B, pre-trained on 140+ languages. No guidance for raw completion with the pre-trained model. [gemma.ai model card](https://gemma.ai/models/gemma-4/model-card/), [google/gemma-4-E2B](https://huggingface.co/google/gemma-4-E2B)
  - *For ToT:* broad multilingual pretraining makes German samples usable; English labels around them may still pull the language.
- **LFM2.5-2.6B-Base**: 2.69B parameters, 131K context, 34T tokens, 16 languages including German; the card recommends it only for fine-tuning and documents only the chat template. [Hugging Face](https://huggingface.co/LiquidAI/LFM2.5-2.6B-Base)
  - *For ToT:* no vendor documents a raw-completion prompt format, and context length is not the limit. The best template has to be measured per model.

## Candidate templates

Each candidate is a complete `prompt.md`. `AUTHOR` in D is a placeholder the owner types locally; it stays out of Git. Keep the engine separator `\n\n* * *\n\n`: it reads as a section break inside one document, `shape()` already strips it, and changing it is a code change. None of them may end with a newline after `{{draft}}`.

**A. Baseline (current).**

```
This is my normal writing style:

{{voice}}

* * *

And this is what we write right now

{{draft}}
```

*Hypothesis:* labels tell the model which part is "voice". Expected weakness: the labels are instructions to a helper, which no natural document contains, and they stay in the prompt when no text is on.

**B. Bare collection (the engine default).**

```
{{voice}}

* * *

{{draft}}
```

*Hypothesis:* labels add nothing a base model can use. Pieces separated by section breaks already read as one writer's collection, and the draft is its newest piece. This also tests label-language bias when the owner writes German.

**C. One-author collection with a preface.**

```
Collected essays and notes. Everything below was written by the same person, oldest first. The last piece is new and not finished yet.

* * *

{{voice}}

* * *

{{draft}}
```

*Hypothesis:* a preface like an anthology note states the one-author frame once, inside the document, far from the caret. It should beat A because it describes the document instead of instructing a helper, and beat B on short drafts.

**D. Author metadata header.**

```
Author: AUTHOR
Collection: essays and notes, unedited drafts included

* * *

{{voice}}

* * *

{{draft}}
```

*Hypothesis:* metadata conditioning (CTRL, MeCo, Gwern's byline) makes the model hold one writer across sections. Risk: the owner is not in the training data, so the name may add only noise. The `Author:` line pattern could also leak as a suggestion at a paragraph start; the bench guard checks this.

**E. Writer's own notebook labels.**

```
From my notebook:

{{voice}}

* * *

New piece, not finished:

{{draft}}
```

*Hypothesis:* labels help when they sound like the writer's own document rather than a request. A versus E isolates wording from the presence of labels.

**Orthogonal settings to sweep with the winner:** text share (0.25, 0.5, 1.0) and a "no texts on" control, which shows how much the samples add at all. Per-text titles or dates would need an engine change to the join; do not try them until the template result is in.

## Measurement

Goal: pick a template by numbers, with the owner's text never leaving his Mac. Only aggregate numbers go into Git.

**1. Held-out log-probability (primary).**

- *Data.* The owner's switched-on texts, read locally. Use leave-one-out: for each text, {{voice}} is all other switched-on texts at their current share, and the held-out text supplies the draft. A text must never be both sample and draft, or the score rewards copying.
- *Cuts.* Bench's rule (word boundaries after 800 characters, up to 20 per text) plus short-draft cuts at about 200 characters and at the first sentence end. Framing matters most when the draft is short, so report short and long cuts separately.
- *Target.* For each cut, get the exact prompt from a private engine: `POST /context` with the draft returns ordered `parts`; join their `text`. This uses the engine's own rendering and `doc_tail` (the draft loses its trailing space). The target is the true next text after the cut: a leading space, then the next five words. Score prompt plus target in one pass with `Words.score` in `engine/words.py`, which returns per-token log-probabilities with byte spans. Count only tokens that start at or after the cut. Every template scores identical target bytes.
- *Statistic.* Per cut, take mean log-probability per target token under each template minus baseline A. Report the mean difference with a 95% bootstrap interval that resamples whole texts, since cuts from one text are correlated. With fewer than about eight texts on, resampling texts is too coarse: resample cuts instead and say so next to the result. For comparisons across models, use bits per target byte.
- *Tooling gap.* The words worker's `score` op rejects text over 6,000 characters, and full prompts with samples are longer. So the scoring needs one local script, run in the engine's uv environment, that takes the `/context` prompt, imports `Words` and calls `score` directly. No engine change is needed; the script itself is later work and holds no owner text. `TOT_WORDS_MODEL` picks the scoring model; `Words` loads through `mlx_lm.load`, but scoring the LFM and nano-imp trials is untested.

**2. First-word match (secondary).** Run `tot-engine bench` once per template and held-out text, at the owner's current completion length (`tokens` 4, 8, 12 or 24, the same for all runs): first-word and first-three-word match against the real text. Each template needs its own private `TOT_HOME` with its own `prompt.md` and `TOT_SAMPLES` pointing at a real copy of the texts (symlinked files are skipped). Texts start switched off, so switch them on through `POST /settings` and switch the held-out text off. Bench writes generated rows only to that private home. Bench cuts only after 800 characters, so its match rate says nothing about short drafts; the log-probability score covers those.

**3. Guards on the generated suggestions from bench.**

- *Copying:* the share of suggestions with at least three words (after shaping) whose whole word sequence appears verbatim in the samples, next to the same rate for the owner's real continuations of the same length. Suggestions are only 4 to 24 tokens, so longer runs would almost never fire. A rate clearly above his own means copying.
- *Leakage:* suggestions that start with label or header text from the template.
- *AI tells:* counts of the Wikipedia patterns in suggestions against the owner's real text.

**4. Blind taste test (final say).** `tot-engine compare` cannot switch templates today: its patches are settings (model, temperature, tokens, texts), and the template always comes from `$TOT_HOME/prompt.md`. A small extension, such as a `prompt` file path in a compare line, would let the owner pick blind between the top two templates on his own fresh drafts. Until then, the blind test covers only settings.

**Decision rule.** Adopt a template only if its log-probability interval against A excludes zero (on short cuts, at least, without loss on long ones), its first-word match is not lower, the guards are no worse, and it wins or ties the blind test. Until `compare` can switch templates, the interim rule replaces the blind test with the owner's own use: switch `prompt.md` to the winner for a week and compare Tab acceptance per displayed suggestion from `tot-engine stats` against the week before. Revert if acceptance drops. What goes into Git: template letter, model id, number of texts and cuts, mean differences with intervals, match rates and guard rates. No text, no per-cut rows, no file names.

## Not used as evidence

- StoryScope (Russell et al., UMD and Google DeepMind, 2026, arXiv 2604.03136): seen only as cited in the unslop README, which says structure-based detection barely dropped after surface edits.
- The Gemma 4 card's per-layer details (sliding window size, layer layout): seen only in a summarised fetch, not used for a recency claim.
- Other humanizer and stop-slop forks, and voice-skill repos seen only in search listings (voice-skill-builder, myvoice-skill, voiceprint).
