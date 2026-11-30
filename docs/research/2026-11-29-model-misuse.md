---
title: Using and misusing unusual models to write
created: 2026-11-29
updated: 2026-11-29
status: draft
mode: standard
source-count: 46
---

# Using and misusing unusual models to write

> Status 2026-11-30: the concept pages remain research; the shipped Dream interaction is selection rewrite, not a switch away from Tab completion.

**Question.** The owner asked (translated): "Create a few artifacts on how unusual models could be used or misused to write texts. A free research topic." He also wants to switch between Tab completion and a diffusion model, and asked whether diffusion needs a different kind of creative interaction.

**Method.** Web search and page fetches on 2026-11-29. Entries marked *(opened)* rest on the linked page, which I fetched and read. Entries marked *(search only)* rest on search-result text; the page refused automated fetches or I did not open it. The source count covers opened pages only. Models already covered in [Weirder models](2026-11-29-weird-models.md) (Talkie, vec2text, the diffusion models, SAEs for Gemma 4 E2B) are linked there; this page adds artists, tools and interaction ideas. I ran no model. Three concept pages (diffusion desk, loom, misuse lab) were built from canned data alongside this page and are not part of the repository.

**Short answer.** The most interesting misuse is not a stranger model. It is a stranger interface to an ordinary one. Artists who get results from language models treat them as material: they branch them (Loom), constrain them (Oulipo filters), bend their sound space (Allison Parrish), feed them odd corpora (Robin Sloan, Ross Goodwin, Talkie) or carve their output by hand (ReRites, Vauhini Vara). Most of these fit Train of Thought only when the owner stays the one who chooses. A diffusion model needs a different gesture than Tab: Tab extends to the right of the caret from the left context, while diffusion fills a marked span from both sides and can revise it. The interaction becomes "mark, then pick", like word alternatives, not "pause, then accept".

## Ideas for ToT, ranked

| # | Idea | Source of the idea | Vision |
|---|---|---|---|
| 1 | **Diffusion as a selection tool.** Mark a span or leave a gap; it re-noises and settles into 3 alternatives that fit both sides; Up and Down pick, Enter keeps. Tab stays the default for writing forward. | Gemini Diffusion "editing", Dream infilling, LLaDA step visualisers | Fits if it only rewrites what the owner marks. Rewriting unmarked text would break "I stay the author". |
| 2 | **A loom for the next sentence.** One key opens 3 to 5 base-model continuations as a small tree with probabilities. The owner reads branches, prunes, and copies words by hand. | janus's Loom, WebLoom, Obsidian Loom | Fits as a thinking aid. It must never insert a whole branch silently. |
| 3 | **Constraint mode (Oulipo).** A switch bans a letter, a word list or the owner's own tics at the logit level, so ghost text obeys the rule. | Constrained Text Generation Studio, Gatsby lipogram paper | Fits. It makes writing harder in a chosen way, as Robin Sloan and Kyle Booten want. |
| 4 | **Rank slider.** Ghost text from the 1st, 5th or 50th most likely word. The surprise view's data, turned into a writing control. | GLTR's rank buckets, XTC sampler (weird-models page) | Fits. |
| 5 | **Sound of surprise.** The Space key's tone follows the surprisal of the word just finished. | No prior project found (see "searched, found nothing") | Fits ("mirror"). |

Departures, for toys only: a 1930 ghost writer (Talkie), steering a mood, and blending two sentences through embeddings each add a voice that is not the owner's.

## 1. Branching interfaces for base models

- **Loom** (janus / Moire, 2021) *(opened)*. A branching interface for co-writing with GPT-3. Visualize mode draws the "multiverse" as a tree; read mode shows one path as linear text. Each node stores its prompt, model and token log probabilities, including counterfactual ones. [generative.ink post](https://generative.ink/posts/loom-interface-to-the-multiverse/), [socketteer/loom](https://github.com/socketteer/loom) (tree view, read mode, N continuations per node, a "block multiverse" wavefunction view).
  - *Idea for ToT:* a tree for the next sentence, opened on demand, with probabilities as the 9 px index the app already uses.
- **Obsidian Loom** (cosmicoptima) *(opened)*. Reimplements Loom as an Obsidian plugin: several completions from any cursor point, a sidebar tree, hotkeys to split, merge and move between siblings. [GitHub](https://github.com/cosmicoptima/loom)
  - *Idea for ToT:* Loom works inside a plain-text editor; it needs no canvas.
- **WebLoom** *(opened)*. A static web app for tree-based completions from base models, connecting to OpenRouter or any OpenAI-compatible local server such as LM Studio. [GitHub](https://github.com/lyramakesmusic/webloom)
  - *Idea for ToT:* the engine's local MLX server could feed a loom without new infrastructure.
- **Robin Sloan, "Writing with the machine"** (May 2016) *(opened)*. Inline autocomplete in the Atom editor from an RNN trained on old sci-fi magazines. He wanted writing to become stranger and harder, not easier, and called it "writing with a deranged but very well-read parrot on your shoulder". [robinsloan.com](https://www.robinsloan.com/notes/writing-with-the-machine/)
  - *Idea for ToT:* the closest ancestor of ToT's Tab. His corpus switch is the "model switcher" idea.
- **Botnik predictive keyboard** (2017) *(opened)*. Writers used a predictive keyboard trained on all seven Harry Potter books to draft text; the best pieces were woven into a viral chapter. [VICE](https://www.vice.com/en/article/a-bot-wrote-a-very-weird-chapter-of-harry-potter/), [Wikipedia](https://en.wikipedia.org/wiki/Botnik_Studios)
  - *Idea for ToT:* a keyboard of word choices is a Tab completion with three options; the human assembles.

## 2. Seeing what the model expected

- **GLTR** (Gehrmann, Strobelt, Rush, ACL 2019 demo) *(opened abstract and repo)*. Colours each word by its rank in GPT-2's prediction to spot generated text. The bucket colours are documented elsewhere (search only: top 10, top 100, top 1,000, rest). [arXiv 1906.04043](https://arxiv.org/abs/1906.04043), [GitHub](https://github.com/HendrikStrobelt/detecting-fake-text)
  - *Idea for ToT:* the surprise view is GLTR turned from detector into mirror. Ranks may read better than percentages.
- **Ecco** (Jay Alammar, 2021) *(search only)*. A Python library that shows candidate tokens with probabilities and neuron activations in notebooks. [GitHub](https://github.com/jalammar/ecco)
- **Logprob visualisers** *(search only)*. Several small browser tools colour tokens by log probability and list the least confident ones, for example [Logprobs Visualizer](https://codeswap.net/llm/logprobs-visualizer/).
  - *Idea for ToT:* nothing new to copy; ToT already does this in a quieter way.

## 3. Sound and spelling

- **Allison Parrish, phonetic similarity vectors** (2017) *(search only; the AAAI page blocked the fetch)*. Vectors built from phonetic features of words, so that sound similarity becomes arithmetic. She used them for random walks through lines of Gutenberg poetry. [Paper PDF](https://chuck.stanford.edu/chai/data/aparrish/parrish-2017-aaai.pdf), [Deconstruct 2018 talk](https://www.deconstructconf.com/2018/allison-parrish-making-poetic-discoveries-with-computational-interpolation)
  - *Idea for ToT:* word alternatives that sound like the original word, for rhythm and rhyme.
- **Nonsense Laboratory** (Parrish with Google Arts & Culture, 2021) *(opened)*. Five tools: Mixer (blends the sounds of words into a new word), Respeller, Mouthfeel Tuner, Sequencer and Explorer. [experiments.withgoogle.com](https://experiments.withgoogle.com/nonsense-laboratory)
  - *Idea for ToT:* a "mouthfeel" lens on a sentence: which words are hard to say.
- **22 Compasses** (Parrish, 2019 to 2021) *(opened)*. Poems built by blending the sounds of words in the gaps between categories, using her spelling and pronunciation model Pincelate and adjusting its hidden state. [NVIDIA AI Art Gallery](https://www.nvidia.com/en-us/research/ai-art-gallery/artists/allison-parrish/)
- **"Language models can only write poetry"** (Parrish, 2021) *(opened)*. Model output cites language rather than asserting anything, so it is poetry rather than prose; only a person who arranges it writes a poem. [posts.decontextualize.com](https://posts.decontextualize.com/language-models-poetry/)
  - *Idea for ToT:* the strongest argument for the vision's rule that the owner holds the opinion.

## 4. Constraints, combinatorics and cut-up

- **Constrained Text Generation Studio** (Roush et al., 2023) *(opened abstract)*. Filters the vocabulary before each token: letter bans, syllable counts, partial anagrams. Title: "Most Language Models can be Poets too". [arXiv 2306.15926](https://arxiv.org/abs/2306.15926)
  - *Idea for ToT:* an Oulipo switch on Tab completion. MLX's `logit_bias` covers single tokens; letter bans need a logits processor.
- **Gatsby without the 'E'** (Balasubramanian et al., 2025) *(opened abstract)*. Rewrote *The Great Gatsby* as a lipogram with LLMs. Banning up to 3.6% of the most common letters barely changed meaning; fidelity fell predictably with stricter bans. [arXiv 2505.20501](https://arxiv.org/abs/2505.20501)
- **Kyle Booten, *Gyms*** (2025) *(opened)*. Poems written with and against nine algorithmic word gyms that make writing more strenuous. Also *Salon des Fantômes* (2024), a salon where he was the only human. [UConn page](https://english.uconn.edu/person/kyle-booten/)
  - *Idea for ToT:* a gym mode where the model blocks the words it expects most, so the owner has to find another.
- **Cut-ups with commercial AI** (James and Polina Mackay, 2024) *(opened)*. ChatGPT can make cut-ups only with a human guiding each step; it smooths the result with connecting words and pushes toward bland norms. [electronic book review](https://electronicbookreview.com/publications/experiments-in-generating-cut-up-texts-with-commercial-ai/)
  - *Idea for ToT:* do the cut-up mechanically and let a base model only *score* each seam, never repair it.
- **Lillian-Yvonne Bertram, *Travesty Generator*** (Noemi Press, 2019) *(opened)*. Code and permutation algorithms generate poems about Black death and survival. [Noemi Press](https://www.noemipress.org/catalog/poetry/travesty-generator/)
- **Nick Montfort, *Megawatt*** (NaNoGenMo 2014) *(opened)*. A Python program that extends the most systematic passages of Beckett's *Watt* with Beckett's own methods. [nickm.com](https://nickm.com/post/2014/11/megawatt/). **NaNoGenMo** asks for code that generates a novel of 50,000 words or more, shared with its source. [GitHub](https://github.com/NaNoGenMo/2024)
- **Tracery** (Kate Compton et al., 2015) *(search only)*. A JSON grammar language for generative text, used for Twitter bots and Twine. [Paper](https://www.galaxykate.com/pdfs/ComptonKybartasMateas15-Tracery%20An%20Author-Focused%20Generative%20Text%20Tool.pdf)
- **Infinite Craft** (Neal Agarwal, January 2024) *(opened)*. Players combine two elements; a new pair is sent to an LLM and the result is saved, so a pair always gives the same answer. [Wikipedia](https://en.wikipedia.org/wiki/Infinite_Craft)
  - *Idea for ToT:* combine two of the owner's own sentences and ask a base model for the next one. A toy, since the result is not his.

## 5. Steering and latent space

- **Activation Addition** (Turner et al., 2023) *(opened abstract)*. A steering vector from the difference between two prompts' activations, for example "Love" minus "Hate", added during the forward pass. [arXiv 2308.10248](https://arxiv.org/abs/2308.10248)
- **Golden Gate Claude** (Anthropic, May 2024) *(opened)*. Turning up one feature made Claude 3 Sonnet bend every answer toward the bridge; a love story became "a tale of a car who can't wait to cross its beloved bridge on a foggy day". [anthropic.com](https://www.anthropic.com/news/golden-gate-claude)
- **repeng** (vgel) *(opened)*. Control vectors trained in under a minute. The "trippy" vector on Mistral-7B turns serious at -2.2 and psychedelic, then gibberish, at +2.2. [GitHub](https://github.com/vgel/repeng)
  - *Idea for ToT:* a stepped "plain / as is / stranger" control, never a free knob; the useful range is narrow.
- **Neuronpedia steering** *(opened)*. Pick a feature, set its strength with a slider, and compare default and steered replies side by side. [docs](https://docs.neuronpedia.org/steering). Google PAIR's [SAE explorable](https://pair.withgoogle.com/explorables/sae/) *(opened)* explains the same idea with Gemma Scope.
  - *Idea for ToT:* side-by-side default and steered ghost text is the honest way to show steering.
- **Linus Lee: Prism, Contra, The Hidden Life of Embeddings** *(opened)*. Interpretable directions in latent space, used to steer and decode text, for example along length or sentiment. [thesephist.com/research](https://thesephist.com/research/)
- **vec2text** *(opened)*. The README's "Interpolation" section mixes two embeddings with `torch.lerp` and inverts the mix back to text. Details in [Weirder models](2026-11-29-weird-models.md). [GitHub](https://github.com/vec2text/vec2text)
  - *Idea for ToT:* a toy that walks from one of the owner's sentences to another in seven steps. It departs from his voice in the middle.

## 6. Diffusion and other non-left-to-right writing

- **Gemini Diffusion** (Google DeepMind) *(opened)*. Refines noise step by step and corrects errors during generation; the page claims it excels at editing; about 1,479 tokens per second plus 0.84 s overhead. [deepmind.google](https://deepmind.google/models/gemini-diffusion/)
- **Dream 7B** (HKU, 2025) *(opened)*. Infills text around a fixed ending and can generate in arbitrary order. [blog](https://hkunlp.github.io/blog/2025/dream/)
- **Diffusion LM live visualiser** *(opened)*. Streams real LLaDA-8B states as `[MASK]` positions resolve into tokens over refinement steps. [GitHub](https://github.com/AB7-cpu/Diffusion-Language-Model-Visualization)
- **LLaDA 2.1 token editing** *(opened abstract)*. "Speeding Up Text Diffusion via Token Editing": weaves token-to-token editing into mask-to-token decoding, so the model can fix tokens it already produced. [arXiv 2602.08676](https://arxiv.org/abs/2602.08676)
- **Mercury** (Inception) *(search only)*. A commercial diffusion LLM whose streaming replaces the whole answer at each step instead of appending.

**What this means for the interaction.** Tab and diffusion differ in what you give and what you get:

| | Tab (autoregressive) | Diffusion |
|---|---|---|
| You give | a pause at the caret | a marked span or a gap |
| It reads | text to the left | text on both sides |
| It returns | words to the right, one stream | the whole span at once, revised over steps |
| You choose with | Tab or Esc | Up and Down among alternatives, Enter to keep |
| Fits | writing forward | rethinking a phrase the owner picked |

The safe design keeps Tab as the writing mode and makes diffusion a selection tool, close to the existing word alternatives. The steps themselves are worth showing briefly: low-confidence positions resolve last, which is a second kind of surprise view.

## 7. Odd corpora and time shifts

- **Talkie 1930** (Radford, Levine, Duvenaud, April 2026) *(opened)*. 13B models trained on pre-1931 English, with a FineWeb twin as a control. Asked for an SVG of a pelican on a bicycle, the demo replied that one "was generated in 1860". [GitHub](https://github.com/talkie-lm/talkie), [Simon Willison](https://simonwillison.net/2026/Apr/28/talkie/). Running it here: see [Weirder models](2026-11-29-weird-models.md).
  - *Idea for ToT:* a time-travel lens on one sentence, as a toy. Departs from the owner's voice.
- **Ross Goodwin, *1 the Road*** (2018) *(opened)*. A camera, microphone and GPS fed an LSTM in a car driven from New York to New Orleans; it printed the text on receipt paper. Trained on three corpora of about 20 million words: poetry, science fiction and "bleak" writing. [Wikipedia](https://en.wikipedia.org/wiki/1_the_Road)
- **Sunspring** (Oscar Sharp and Ross Goodwin, 2016) *(opened)*. A short film whose script came from an LSTM that named itself Benjamin. [Wikipedia](https://en.wikipedia.org/wiki/Sunspring)
- **Janelle Shane, AI Weirdness** *(opened)*. GPT-2 345M named mushrooms from 28 real species: "Cookie Parlor", "Bloodstained Cauldron", "Sticky Toms". [aiweirdness.com](https://www.aiweirdness.com/a-neural-net-names-mushrooms-19-09-19/)
- **Karpathy, "The Unreasonable Effectiveness of RNNs"** (2015) *(opened)*. A 3-layer char-RNN trained on all of Shakespeare produced near-Shakespearean dialogue. [karpathy.github.io](https://karpathy.github.io/2015/05/21/rnn-effectiveness/)
  - *Idea for ToT:* the owner's corpus is the odd corpus. A model trained only on his texts is the vision's personal layer.

## 8. Co-written works and their method

- **Vauhini Vara, "Ghosts"** (The Believer, 2021) *(search only)*. Nine attempts at the story of her sister's death; each time she wrote more and GPT-3 less. [Lit Hub](https://lithub.com/chatbot-vs-writer-vauhini-vara-on-the-perils-and-possibilities-of-artificial-intelligence/)
  - *Idea for ToT:* the model's share of a text could be shown to the owner, privately, as a mirror. DESIGN.md says accepted text is unmarked, so this would be an opt-in view.
- **K Allado-McDowell, *Pharmako-AI*** (Ignota, 2020) *(opened)*. Long prompts and GPT-3 replies kept in order, human text in serif and model text in sans serif. [Slate](https://slate.com/technology/2020/11/interview-k-allado-mcdowell-pharmako-ai.html)
- **Sasha Stiles, *Technelegy*** (2021) *(search only)*. Poems written with GPT-2 and GPT-3 primed on her own poetry, set in two fonts. [Wikipedia](https://en.wikipedia.org/wiki/Sasha_Stiles)
- **David Jhave Johnston, *ReRites*** (Anteism, 2019) *(opened)*. Neural network output from a poetry corpus, edited by hand each morning for a year. [Wikipedia](https://en.wikipedia.org/wiki/ReRites)
  - *Idea for ToT:* "carving" is the right verb for what the owner does with suggestions.
- **Lillian-Yvonne Bertram, *A Black Story May Contain Sensitive Content*** (2024) *(opened)*. Uses GPT-3 Davinci alongside "Warpland", a model trained on Gwendolyn Brooks's work. [Cleveland Review of Books](https://clereviewofbooks.com/lillian-yvonne-bertram-a-black-story/)
- **Mario Klingemann, *Appropriate Response*** (2020) *(opened)*. Kneel at a prie-dieu and a split-flap display shows a sentence from a custom GPT-2. [Google Arts & Culture](https://artsandculture.google.com/incognito/asset/appropriate-response-mario-klingemann/ngHnlGW4WB60RQ?hl=en)
- **Infinite Backrooms** (Andy Ayrey) *(opened)*. An archive of conversations between two Claude instances with no human input. [infinitebackrooms.com](https://www.infinitebackrooms.com/). **The Infinite Conversation** (Giacomo Miceli, 2022) *(opened)*: an endless synthetic Herzog and Žižek dialogue, built to show deepfake risk. [jamez.it](https://jamez.it/project/the-infinite-conversation/)
  - *Idea for ToT:* none; these remove the writer, which the vision rules out.
- **Gwern, "GPT-3 Creative Fiction"** (2020 to 2023) *(opened)*. Poetry, parody and puns from raw GPT-3; frames prompts as programs that should read like natural text. [gwern.net](https://gwern.net/gpt-3)
- **Wordcraft** (Google, 2021) *(opened abstract)*. A collaborative story editor built on a dialog model. [arXiv 2107.07430](https://arxiv.org/abs/2107.07430)
- **Sudowrite** *(opened)*. Tools for fiction: Write (continues in your voice from the Story Bible), Rewrite, Describe (sensory detail), Expand, Brainstorm (11 categories), First Draft, Chat. [sudowrite.com](https://sudowrite.com/blog/how-sudowrite-works/)
  - *Idea for ToT:* Describe is close to word alternatives; First Draft is exactly what the vision rules out.

## Searched, found nothing

- **Surprisal turned into sound** for writing: no project found. The nearest is research using surprisal to shape synthetic speech prosody (search only).
- **Network bending** (Terence Broad, 2020 to 2021) exists for image and audio models; I found no text version.
- **Glitch tokens** such as SolidGoldMagikarp make models misbehave (search only; the LessWrong page did not load). No writing tool built on them was found.

## Notes on sources

- Search only: Parrish 2017 paper (fetch blocked), GLTR colour buckets, Ecco, logprob visualisers, Tracery, Mercury, Vara, Stiles, glitch tokens.
- Read at the abstract only: arXiv 1906.04043, 2306.15926, 2505.20501, 2308.10248, 2107.07430, 2602.08676.
- Search results disagreed on: Infinite Craft's model (Wikipedia names Llama 2 and Mistral), ReRites corpus size (Wikipedia says 600,000 lines), Pharmako-AI's publisher (Slate names Ignota). Where a primary page settled it, this page follows that page.
