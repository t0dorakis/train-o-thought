---
title: Why AI writing is mediocre, and what that means for Train of Thought
created: 2026-11-29
updated: 2026-11-29
status: draft
mode: standard
source-count: 34
---

# Why AI writing is mediocre

**Question.** The owner said (translated from German): "It is mainly about writing texts here that AI normally can't write, because AI models tend to write mediocre text without strong opinions." He also remembered a study showing that LLMs are extremely bad at rethinking. This page collects 2025-2026 evidence on both points, plus older background papers.

**Method.** Web search and page fetches on 2026-11-29. I opened every linked page below (the arXiv abstract page or the publisher page) and took numbers only from what I read there. Papers marked *background* are from 2023-2024. Sources I saw only in search listings are named at the end and are not used as evidence.

**Short answer.** The research backs the owner. Instruction-tuned and RLHF-trained models write more alike, more neutral and more predictable than people, and base models less so. Models also commit early and rarely recover, unless something outside the model pushes them. Both findings point to the same design: a base model completes in the owner's voice, and the owner holds the opinion and does the rethinking.

## 1. AI text converges on the average

- **Artificial Hivemind** (Jiang et al., NeurIPS 2025 Datasets and Benchmarks, oral). On 26K real open-ended queries, different models give strikingly similar answers, within a model and across models. [arXiv 2510.22954](https://arxiv.org/abs/2510.22954)
  - *For ToT:* switching to another chat model does not fix sameness. The voice has to come from the owner's texts.
- **The Shrinking Landscape of Linguistic Diversity** (Sourati et al., Nature Human Behaviour 2026). Over 880,000 texts: LLM polishing keeps the content but cuts the variance of writing complexity by 21% to 50%, and styles become more uniform. [arXiv 2502.11266](https://arxiv.org/abs/2502.11266)
  - *For ToT:* never "polish" or rewrite the owner's sentences. Offer words; leave the style alone.
- **Echoes in AI** (Xu et al., PNAS 2025). GPT-4 and LLaMA-3 stories reuse the same plot elements across independent generations; human stories on the same prompts vary far more. [Microsoft Research page](https://www.microsoft.com/en-us/research/publication/echoes-in-ai-quantifying-lack-of-plot-diversity-in-llm-outputs/)
  - *For ToT:* the surprise view is the right tool. A word the model expects is the kind of word a model would write.
- **Large language models are homogeneously creative** (Wenger and Kenett, PNAS Nexus 2026). 22 LLMs match 102 people on single creativity scores, but their answers vary far less as a group (Alternative Uses variability 0.459 against 0.699). Higher temperature helps a little and then turns into gibberish. [PMC13010328](https://pmc.ncbi.nlm.nih.gov/articles/PMC13010328/)
  - *For ToT:* a turned-up temperature is not a voice. Do not sell it as "creative mode".
- **Argument Collapse** (Kim et al., 2026 preprint). In NYT debates, 65.3% of human main arguments are unique within a debate against 3.4% of LLM main arguments. Asking for diversity recovers only about half. [arXiv 2606.01736](https://arxiv.org/abs/2606.01736)
  - *For ToT:* the argument is the owner's job. Suggestions continue his line of thought; they never propose the thesis.
- **Narrative Flattening** (Li et al., EMNLP 2026). Post-training makes fiction more uniform: strong emotions turn neutral, stylistic diversity shrinks, literary fiction is compressed most. [arXiv 2605.27878](https://arxiv.org/abs/2605.27878)
  - *For ToT:* stay on base models for completion.
- **LLMs Exhibit Significantly Lower Uncertainty in Creative Writing Than Professional Writers** (Sui, COLM 2026). Across 28 LLMs, human writing is less predictable; instruction-tuned and reasoning models widen the gap against their base models, most in creative writing. [arXiv 2602.16162](https://arxiv.org/abs/2602.16162)
  - *For ToT:* predictability is measurable. The surprise view already shows it per word.
- **AI Suggestions Homogenize Writing Toward Western Styles** (Agarwal et al., CHI 2025). With AI suggestions, Indian participants drifted toward Western styles in content and form. [arXiv 2409.11360](https://arxiv.org/abs/2409.11360)
  - *For ToT:* inline suggestions pull the writer, not only the text. They must come from the owner's own texts, also for German.
- **Does AI Homogenize Student Thinking?** (Inoshita et al., 2026 preprint). 6,875 essays: AI help raised quality while the variance of essay structure fell 70% to 78%. Perspective plurality went up, so the effect is mixed. [arXiv 2603.21228](https://arxiv.org/abs/2603.21228)
- **The Homogenizing Effect of LLMs on Human Expression and Thought** (Sourati, Ziabari and Dehghani, 2025 review). Argues that dominant styles crowd out other voices as everyone uses the same models. [arXiv 2508.01491](https://arxiv.org/abs/2508.01491)
- *Background:* **Does Writing with Language Models Reduce Content Diversity?** (Padmakumar and He, ICLR 2024). Co-writing with InstructGPT reduced diversity; co-writing with the base GPT-3 did not. [arXiv 2309.05196](https://arxiv.org/abs/2309.05196)
  - *For ToT:* the closest direct evidence for a base model as the completion model.
- *Counter-evidence:* **How AI Ideas Affect the Creativity, Diversity, and Evolution of Human Ideas** (Ashkinaze et al., Collective Intelligence 2025). In an 800-person experiment, AI exposure raised collective idea diversity but not individual creativity: "AI made ideas different, not better." [arXiv 2401.13481](https://arxiv.org/abs/2401.13481)

## 2. AI text avoids opinions and agrees with the writer

- **How LLMs Distort Our Written Language** (Abdulhai et al., 2026 preprint). Heavy LLM use led to a nearly 70% increase in essays that stayed neutral on the question asked. LLM peer reviews scored papers a full point higher. [arXiv 2603.18161](https://arxiv.org/abs/2603.18161)
  - *For ToT:* the clearest evidence for the owner's claim. The app never softens a claim, and the owner keeps the opinion.
- **Loop-Back Authority in LLM Agent Teams** (Agachan et al., 2026 preprint). Reports from hierarchical agent teams had 53% more hedge words ("may", "could") than reports from flat teams, and each extra revision cost 0.14 points of clarity on a 1-5 scale. First drafts were equal, so the authors put the gap on the revision step. [arXiv 2609.14767](https://arxiv.org/abs/2609.14767)
  - *For ToT:* machine revision adds hedges. Revision stays with the owner.
- **ELEPHANT: social sycophancy** (Cheng et al., 2025). Across 11 models, LLMs protect the user's self-image 45 percentage points more than humans, and in moral conflicts they affirm both sides in 48% of cases. [arXiv 2505.13995](https://arxiv.org/abs/2505.13995)
- **Sycophantic AI Decreases Prosocial Intentions and Promotes Dependence** (Cheng et al., 2025). Models affirm users' actions 50% more than humans do, and people rate the flattering answers higher and trust them more. [arXiv 2510.01395](https://arxiv.org/abs/2510.01395)
  - *For ToT:* the app does not praise drafts. Praise feels good and teaches nothing.
- **SycEval** (Fanous et al., AIES 2025). Sycophancy appeared in 58.19% of tested cases, and it persists 78.5% of the time once it starts. [arXiv 2502.08177](https://arxiv.org/abs/2502.08177)

## 3. Base models write less like an assistant

- **Base Models Beat Aligned Models at Randomness and Creativity** (West and Potts, 2025). Aligned models become predictable on tasks that need randomness or originality, and better benchmark scores go with worse results there. [arXiv 2505.00047](https://arxiv.org/abs/2505.00047)
- **Do LLMs write like humans?** (Reinhart et al., PNAS 2025). Style differences from human text are larger for instruction-tuned models than for base models. [arXiv 2410.16107](https://arxiv.org/abs/2410.16107)
  - *For ToT:* Gemma 4 E2B **base** is the right completion model. Keep the base model when models change.
- **Verbalized Sampling** (Zhang et al., 2025). Traces mode collapse to a typicality bias in human preference data; asking for several answers with probabilities raises creative-writing diversity 1.6x to 2.1x. [arXiv 2510.01171](https://arxiv.org/abs/2510.01171)
  - *For ToT:* word alternatives already show several options with probabilities, which is the same idea.
- **Catch Me If You Can? Not Yet** (Wang et al., EMNLP 2025 Findings). With a few examples in the prompt, models imitate everyday authors well in news and email and poorly in blogs and forums. [arXiv 2509.14543](https://arxiv.org/abs/2509.14543)
  - *For ToT:* own texts in the prompt are a start, not proof of voice. The blind tests in VISION.md stay necessary before and after any personal layer.
- *Background:* **Understanding the Effects of RLHF on LLM Generalisation and Diversity** (Kirk et al., ICLR 2024). RLHF significantly reduces output diversity compared with supervised fine-tuning. [arXiv 2310.06452](https://arxiv.org/abs/2310.06452)

## 4. Models are bad at rethinking

- **LLMs Get Lost In Multi-Turn Conversation** (Laban et al., ICLR 2026). In 200,000+ simulated conversations, every top model did worse when the task arrived in pieces: 39% lower on average, with unreliability up 112%. Models "make assumptions in early turns and prematurely attempt to generate final solutions, on which they overly rely"; when they take a wrong turn, they "get lost and do not recover". [arXiv 2505.06120](https://arxiv.org/abs/2505.06120)
  - *For ToT:* a model that drafts first anchors on its draft. The owner's thought leads, and the model only continues it.
- **How Overconfidence in Initial Choices and Underconfidence Under Criticism Modulate Change of Mind in LLMs** (Kumaran et al., Google DeepMind and UCL, 2025). This study cuts both ways. Gemma 3, GPT-4o and o1-preview hold on to an answer they can see (choice-supportive bias), yet overweight contrary advice, even wrong advice. [arXiv 2507.03120](https://arxiv.org/abs/2507.03120); press coverage: [Computerworld](https://www.computerworld.com/article/4023989/llms-bow-to-pressure-changing-answers-when-challenged-deepmind-study.html)
  - *For ToT:* neither stubbornness nor caving is rethinking. The owner decides.
- **Self-Correction Bench** (Tsui, COLM 2026). Across 14 models, a 64.5% "blind spot": models fix an error when someone else made it but not the same error in their own output. Appending "Wait" cuts the blind spot by 89.3%. [arXiv 2507.02778](https://arxiv.org/abs/2507.02778)
- **Clarification Is Not Correction: LLMs Fail to Let Go** (Lin et al., 2026 preprint). "In many conversations the model does not forget, it commits too early." A later clarification is treated as extra context, not as a correction, and the same information in a different order gives different results. [arXiv 2609.25337](https://arxiv.org/abs/2609.25337)
- **Lost at the Beginning of Reasoning** (Liao et al., 2025). The first reasoning step has a disproportionate influence on the final answer. [arXiv 2506.22058](https://arxiv.org/abs/2506.22058)
- **The Illusion of Insight in Reasoning Models** (d'Aliberti and Horta Ribeiro, 2026). Over 1M+ reasoning traces, mid-reasoning shifts are rare, do not grow with training, and seldom improve accuracy. [arXiv 2601.00514](https://arxiv.org/abs/2601.00514)
- *Background:* **Large Language Models Cannot Self-Correct Reasoning Yet** (Huang et al., ICLR 2024). Without outside feedback, models struggle to correct themselves, and performance can even drop after self-correction. [arXiv 2310.01798](https://arxiv.org/abs/2310.01798)
- *Background:* **When Can LLMs Actually Correct Their Own Mistakes?** (Kamoi et al., TACL 2024). No prior work shows self-correction from prompted feedback alone; self-correction works with reliable external feedback. [arXiv 2406.01297](https://arxiv.org/abs/2406.01297)
  - *For ToT:* the owner is the external feedback. The app can show what to look at (surprise, alternatives); it does not judge.
- *Background:* **Belief Revision: The Adaptability of LLMs Reasoning** (Wilie et al., 2024). About 30 models generally fail to revise beliefs on new information; the ones that update well over-update when nothing changed. [arXiv 2406.19764](https://arxiv.org/abs/2406.19764)

## 5. Writing with AI and the writer's own thinking

- **Your Brain on ChatGPT** (Kosmyna et al., 2025). Over four months, essay writers who used an LLM underperformed at neural, linguistic and behavioural levels against writers without help. [arXiv 2506.08872](https://arxiv.org/abs/2506.08872)
  - *For ToT:* a few words at a time keeps the thinking with the owner. Whole drafts would take it away.

## The "LLMs are extremely bad at rethinking" study

No paper uses that exact phrase, and German searches (heise, The Decoder) found no article with the "rethinking" wording. My best candidates, most likely first. The confidence numbers are my judgment, not measured:

1. **Laban et al., "LLMs Get Lost In Multi-Turn Conversation"** (Microsoft and Salesforce, May 2025, ICLR 2026). It was widely covered in German too, for example The Decoder on 2025-05-28: ["KI-Chatbots werden in längeren Gesprächen dramatisch unzuverlässiger"](https://the-decoder.de/ki-chatbots-werden-in-laengeren-gespraechen-dramatisch-unzuverlaessiger/). Its core claim, "they get lost and do not recover", matches "bad at rethinking" best. Confidence: medium, about 50%.
2. **Huang et al., "Large Language Models Cannot Self-Correct Reasoning Yet"** (2023, ICLR 2024). The classic citation for "models cannot rethink their own answer". Confidence: about 20%.
3. **Kumaran et al., DeepMind change-of-mind study** (July 2025). Press framed it as models that "bow to pressure" or are stubborn. Confidence: about 15%.
4. **Tsui, "Self-Correction Bench"** (2025): models fix others' errors but not their own. Confidence: about 10%.

## What this means, in one list

1. Complete with a base model, never an instruction-tuned one.
2. Take the voice from the owner's own texts, and prove it in blind tests.
3. Show the predictable: the surprise view and word alternatives make the average visible.
4. The owner holds the opinion. The app never softens, praises or rewrites the argument.
5. The owner does the rethinking. Models anchor on their first draft and do not recover, so the model never writes the draft.

## Not used as evidence

Seen only in search listings or summaries, so not cited above: Doshi and Hauser, "Generative AI enhances individual creativity but reduces the collective diversity of novel content" (Science Advances 2024; the publisher, UCL and PMC pages refused the fetch); Moon et al. on college admissions essays; Re² (arXiv 2603.07197) and its "point of no return"; "Off-Trajectory Reasoning" (ICLR 2026); Naveed and Fain, "Mind the Accuracy-Approval Gap" (arXiv 2611.16722); Matthews and Hamilton, "Language Models are Lazy Poets" (arXiv 2610.24223, abstract opened but findings beyond scale not read).
