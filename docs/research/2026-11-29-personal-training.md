---
title: Training a personal layer on the owner's writing
created: 2026-11-29
updated: 2026-11-29
status: draft
mode: standard
source-count: 37
---

# Training a personal layer on the owner's writing

> Status 2026-11-30: training remains research, not an app feature. Its runtime and export assumptions predate the native GGUF engine.

**Question.** The owner asked: "I'd be interested in training my own model, or post-training a model that already has a good foundation, so it really has my own writing style. Something that can run for a long time on a GPU at home, or a small cloud rental for a couple of days, if that makes sense." This page answers what makes sense for one writer, which tools fit his Mac and a possible NVIDIA card, how the result gets back into the engine, and how we know it beats today's prompt-only setup.

**Method.** Web search and page fetches on 2026-11-29. I opened every source cited below; abstract-only reads say so. Tool facts come from the installed mlx-lm 0.32.2 source in the main checkout's `engine/.venv` (`lora.py`, `fuse.py`, `convert.py`, `server.py`, `tuner/`), from `engine-rs/` and from the model directories under `models/`. Event counts come from a read-only count of the owner's `events.jsonl`; only totals appear here. I downloaded no weights and trained or ran no model, so every speed and hour figure below is an estimate unless a source is named.

**Short answer.** Do not train from scratch. Train a small LoRA adapter on Gemma 4 E2B base, the model the engine already serves, using only the owner's own text, on his Mac first. It costs nothing but his time, and the Mac has enough memory. Keep it only if it beats the prompt-only baseline on held-out text and in the blind test. A home GPU or a short cloud rental helps only for larger sweeps or a bigger model, and the cloud option breaks PRODUCT.md law 3 unless the owner changes it. Learning from Tab and Esc comes last, because the log does not yet record the context a suggestion was made in.

## Recommended path

| Phase | What | Where | Owner effort | Compute cost | Gate to the next phase |
|---|---|---|---|---|---|
| 1. Mac LoRA pilot (week 1) | QLoRA on the served Gemma 4 E2B 4-bit model, owner text only | M4 Max, 36 GB | 1 to 2 evenings to collect and sort text; a few hours of unattended training | $0 | The fused model beats prompt-only on held-out log-probability and wins the blind test |
| 2. Bigger runs (only if phase 1 wins and wants more) | bf16 LoRA sweeps, higher rank, E4B or LFM2.5 trial, German replay | Home NVIDIA card, or a rented GPU | 1 day setup, then unattended | Home: electricity. Cloud: about $5 to $40 in total (see Tooling) | A phase 2 model beats the phase 1 model under the same bar |
| 3. Preference loop (after 4 to 8 weeks of logs) | Weekly KTO or DPO on Tab, Esc and the owner's real continuations | Mac first; NVIDIA if MLX tooling fails | One engine change (needs review), then 10 minutes a week | $0 on the Mac | Each weekly model must beat the current one before it replaces it |

### Phase 1 first commands (Mac)

All training files live in a private folder outside Git. The held-out list is fixed before any training and never changes.

```sh
# 0. Private workspace. Owner texts never go into the repo.
T="$HOME/Documents/Train of Thought/.train-o-thought/training"
mkdir -p "$T/corpus" "$T/v1/data"
# Copy or export your own texts (Markdown or plain text) into "$T/corpus".
# Write the file names of the texts that will NEVER be trained on into
# "$T/heldout.txt", one per line: about 8 if you can spare them, recent, both languages.

cd engine     # from the repo root; uses the locked mlx-lm 0.32.2 environment

# 1. Build train/valid/test rows and count tokens with the served model's tokenizer.
#    test.jsonl holds only the held-out texts; it is for scoring, never for training.
uv run python - "$T" <<'EOF'
import json, random, sys, pathlib
from transformers import AutoTokenizer
T = pathlib.Path(sys.argv[1]); random.seed(0)
tok = AutoTokenizer.from_pretrained("../models/gemma-4-E2B-4bit")
held = set((T / "heldout.txt").read_text().splitlines())
texts = sorted(p for p in (T / "corpus").rglob("*") if p.suffix in {".md", ".txt"})
test = [p for p in texts if p.name in held]; files = [p for p in texts if p.name not in held]
random.shuffle(files); n_valid = max(1, len(files) // 10)
def rows(path, limit=6000):             # about 1,500 tokens per row, cut at paragraphs
    buf = ""
    for para in path.read_text().split("\n\n"):
        if buf and len(buf) + len(para) > limit:
            yield buf; buf = ""
        buf = f"{buf}\n\n{para}" if buf else para
    if buf.strip(): yield buf
for split, group in (("test", test), ("valid", files[:n_valid]), ("train", files[n_valid:])):
    out = [{"text": r} for f in group for r in rows(f)]
    (T / "v1/data" / f"{split}.jsonl").write_text("".join(json.dumps(o, ensure_ascii=False) + "\n" for o in out))
    print(split, len(group), "files", len(out), "rows", sum(len(tok.encode(o["text"])) for o in out), "tokens")
EOF

# 2. Smoke run: proves LoRA training works on the gemma4 model type (unverified so far).
uv run mlx_lm.lora --model ../models/gemma-4-E2B-4bit --train --data "$T/v1/data" \
  --num-layers -1 --batch-size 1 --grad-checkpoint --iters 20 --steps-per-report 5 \
  --adapter-path "$T/v1/smoke"

# 3. Real run: rank 16 on all 35 layers. Set iters to about rows x 3 epochs.
cat > "$T/v1/lora.yaml" <<'EOF'
lora_parameters: {rank: 16, scale: 20.0, dropout: 0.0}
EOF
uv run mlx_lm.lora -c "$T/v1/lora.yaml" --model ../models/gemma-4-E2B-4bit --train \
  --data "$T/v1/data" --num-layers -1 --batch-size 1 --grad-accumulation-steps 8 \
  --grad-checkpoint --learning-rate 2e-5 --iters 600 --steps-per-eval 50 --save-every 50 \
  --adapter-path "$T/v1/adapter"

# 4. Fuse into a new model id. The engine lists every models/ directory with a config.json.
uv run mlx_lm.fuse --model ../models/gemma-4-E2B-4bit --adapter-path "$T/v1/adapter" \
  --save-path ../models/gemma-4-E2B-owner-v1-4bit
```

Then evaluate (see Evaluation), restart the engine so it sees the new model directory, and pick blind with `tot-engine compare`. Its patches can already switch `model`: `compare.rs` sends each variant's model path to the completion server, which loads it on request. Repeat step 3 with learning rates 1e-5 and 5e-5 and keep the best by validation loss and the held-out score. Gemma's own QLoRA guide uses 2e-4 at alpha/rank 2; mlx-lm's `scale` of 20 makes the adapter's output ten times stronger, so I start ten times lower. That is my inference, so the sweep decides.

### Phase 2 first commands (NVIDIA, untested)

Only after phase 1 wins. These lines follow Google's Gemma 4 QLoRA guide (Transformers ≥ 5.10.1, TRL ≥ 0.16.0, PEFT ≥ 0.19.0) but start from the base model and plain text rows. None of it has run here; Gemma 4 loads as a multimodal model in Transformers, so check that the adapter touches only the text decoder.

```sh
# On the GPU machine. Copy only train.jsonl and valid.jsonl from the Mac.
python -m venv ~/tot-train && . ~/tot-train/bin/activate
pip install "transformers>=5.10.1" "trl>=0.16.0" "peft>=0.19.0" accelerate datasets
python - <<'EOF'
from datasets import load_dataset
from peft import LoraConfig
from trl import SFTConfig, SFTTrainer
ds = load_dataset("json", data_files={"train": "data/train.jsonl", "validation": "data/valid.jsonl"})
args = SFTConfig(output_dir="out", num_train_epochs=3, learning_rate=2e-4, bf16=True,
    per_device_train_batch_size=1, gradient_accumulation_steps=8, max_length=2048,
    eval_strategy="steps", eval_steps=50, save_steps=50, report_to="none")
lora = LoraConfig(r=16, lora_alpha=32, lora_dropout=0.0, task_type="CAUSAL_LM",
    target_modules=["q_proj", "k_proj", "v_proj", "o_proj", "gate_proj", "up_proj", "down_proj"])
SFTTrainer(model="google/gemma-4-E2B", args=args, peft_config=lora,
    train_dataset=ds["train"], eval_dataset=ds["validation"]).train()
EOF
# Merge the best checkpoint into bf16 (PEFT merge_and_unload), save it with the
# tokenizer, copy the folder to the Mac, then on the Mac:
cd engine     # from the repo root
uv run mlx_lm.convert --hf-path ~/merged --mlx-path ../models/gemma-4-E2B-owner-v2-4bit \
  -q --q-bits 4 --q-group-size 64 --q-mode affine
```

### Phase 3 first commands

The loop cannot start on today's log (see section 2). The first steps are a count and a plan:

```sh
cd engine-rs     # from the repo root
cargo run --release --locked -- stats --since 168    # displayed and accepted per week
```

Then write a plan for the local context log (section 2) and get it reviewed, because it changes `docs/seam.md`. Once it exists, each labelled event becomes one unpaired row in TRL's standard format ([TRL formats](https://huggingface.co/docs/trl/dataset_formats)):

```json
{"prompt": "<draft tail as the engine sent it>", "completion": " the suggestion", "label": false}
```

Train KTO from the current adapter on the Mac if a tool there accepts raw prompts, or with TRL's `KTOTrainer` on NVIDIA.

## 1. What makes sense at personal scale

**From scratch: no.** nanochat, the cheapest documented full pipeline, needs an 8xH100 node for about 1.5 to 2 hours (about $48), and its author calls the result "a bit like talking to a kindergartener" ([nanochat](https://github.com/karpathy/nanochat)). One person's lifetime of writing is perhaps a few million tokens; pretraining uses billions to trillions. A model trained from scratch would learn his words but not the language and world knowledge that make a continuation sensible. VISION.md already lists "Training our own base model" as not on the path, and this evidence agrees.

**Full fine-tune: not first.** It updates all weights and needs about 32 GB of GPU memory for E2B and 42 GB for E4B, per Google's figures as reported by a secondary article ([summary of Google's guide](https://pasqualepillitteri.it/en/news/37639/gemma-4-fine-tuning-vram-google-guide)). It also forgets more. "LoRA Learns Less and Forgets Less" found that LoRA keeps more of the base model's skills and output diversity than full fine-tuning, at the cost of learning less on the target domain (Biderman et al., abstract, [arXiv 2405.09673](https://arxiv.org/abs/2405.09673)). For a style layer, forgetting less is the point.

**LoRA or QLoRA: yes.** Thinking Machines found that LoRA matches full fine-tuning on small and medium datasets when it covers all layers including the MLP, uses a learning rate about 10 times the full fine-tuning rate, and keeps batches modest ([LoRA Without Regret](https://thinkingmachines.ai/blog/lora/)). StyleTunedLM tuned LoRA adapters on Llama-2-7B for ten authors. The output matched each author lexically and syntactically, perplexity on held-out text fell 7% on average, and the models did not reliably reproduce content. Without masking, though, they reused names from the training books; masking named entities cut that and left style intact. Their data-size study used fractions of 80k tokens per author for three epochs ([arXiv 2409.04574](https://arxiv.org/html/2409.04574)). OPPU (one PEFT module per user) beat prompt-based personalization on seven LaMP tasks (abstract, [arXiv 2402.04401](https://arxiv.org/abs/2402.04401)). Popp et al., cited in the voice-prompting page, report that fine-tuning captures most of the style signal but can cost fluency. QLoRA trains the adapter on top of the 4-bit model, which is exactly what the engine serves.

**DoRA: optional.** mlx-lm 0.32.2 offers `--fine-tune-type dora`. I found no evidence that it helps style transfer, so it is one extra sweep arm after LoRA works.

**Continued pretraining** means training on raw text, which phase 1 already does. The heavier version also trains the embedding and output layers, which Unsloth recommends for new languages or domains ([Unsloth CPT](https://unsloth.ai/docs/basics/continued-pretraining)). English and German are not new to Gemma, so skip it.

**How much owner text.** No source gives a validated minimum for one writer's style. These are working bands, to be checked by the held-out score:

| Owner text (own words only) | Expectation |
|---|---|
| Under 50k tokens (about 35k words) | Prompting with samples is probably as good. Train only as an experiment, at rank 8, one or two epochs. |
| 50k to 500k tokens | A real pilot. StyleTunedLM's data-size study sits here. |
| Over 500k tokens | LoRA has room to learn habits the prompt cannot carry. Consider rank 32 and a phase 2 sweep. |

Step 1 above prints the token count, so the owner knows his band on day one. German usually needs more tokens per word than English, so count instead of estimating.

**When there is little text.**

- *His other writing.* Emails, notes and chats carry his voice too, but in other registers. Add them only if he writes the same way there, and keep each source in its own file group so the held-out score can show whether it helps. Remove quoted replies, signatures and other people's words first; text he did not write teaches someone else's voice.
- *Related corpus.* Other authors pull toward the average, which VISION.md warns against. Use outside text only as replay against forgetting (below), never as style data.
- *Augmentation.* Do not paraphrase his texts with a chat model to get more data. Training on generated text removes the tails of the original distribution ("model collapse", Shumailov et al., abstract, [arXiv 2305.17493](https://arxiv.org/abs/2305.17493)), and the tails hold his voice. Chat paraphrases would also inject the chat style the app exists to avoid.

**Overfitting and verbatim memorization.** Memorization grows with model size, with how often a passage repeats in training, and with the length of the prompt context (Carlini et al., abstract, [arXiv 2202.07646](https://arxiv.org/abs/2202.07646)). Adapter tuning was less exposed to extraction attacks than head-only tuning (Mireshghallah et al., abstract, [arXiv 2205.12506](https://arxiv.org/abs/2205.12506)). In practice: remove duplicates and repeated boilerplate (sign-offs, headers), train two to three epochs at most, keep the checkpoint with the best validation loss rather than the last one, and measure the copy rate (Evaluation). A personal model will repeat his phrases somewhat; the bar is "no more than he repeats himself".

**Catastrophic forgetting and German.** If most training text is English, German can degrade. Two cheap guards help: train on his German texts at their natural share, and keep a German slice in the held-out set so a loss shows up. If the German slice drops, mix in replay text. In continued pretraining, 5% replay of old data was enough for a weak shift and 25% for an English-to-German shift, and even 1% helped (Ibrahim et al., [arXiv 2403.08763](https://arxiv.org/html/2403.08763)). Their setting was much larger than ours, so the numbers are a starting point. FineWeb-2 has a German config (`deu_Latn`) under ODC-By ([dataset card](https://huggingface.co/datasets/HuggingFaceFW/fineweb-2/raw/main/README.md)); a few hundred thousand tokens of it, downloaded once to the Mac, is enough replay. A low LoRA rank also forgets less (Biderman et al.).

**Train on text shaped like the serving prompt.** The engine serves "samples, `\n\n* * *\n\n`, draft". Rows can copy that shape: a short excerpt of another of his texts, the separator, then the chunk. mlx-lm's `text` format scores every token, which is fine because every token is his. Do not use mlx-lm's `completions` format: in 0.32.2 it wraps prompt and completion in the tokenizer's chat template (`tuner/datasets.py`), which is wrong for a base model. The `text` format appends an end-of-text token to each row, so end rows at a paragraph or piece boundary, not mid-sentence.

## 2. Preference post-training from the app's own logs

**What the log holds today.** Each suggestion has `generated`, `displayed` and `feedback` rows that share an id. Feedback outcomes are `tab`, `typed`, `escape`, `deviated` and `superseded` (`docs/seam.md`). Generated rows hold the suggestion and context flags, never the prompt or document text (`engine-rs/README.md`). After two days of mostly development use, the log holds 350 displayed suggestions: 99 `tab`, 2 `typed`, 235 `deviated`, 13 `superseded` and 1 `escape`.

**What a preference loop needs first.** A suggestion without its context is not a training example. So phase 3 starts with one local change. It touches `docs/seam.md` and the engine, so it needs a plan and review:

1. For each generated id, store the prompt's draft tail (for example the last 2,000 characters) in a separate local file with mode 0600, next to `events.jsonl`.
2. On `deviated`, `escape` and `tab`, record what the owner actually wrote at that spot, for example the next 40 characters he typed or a snapshot at the next pause.
3. Record which document spans came from Tab, so later training can exclude model-written text.

**How to turn events into training data.**

| Outcome | Use | Why |
|---|---|---|
| `tab`, `typed` | Desirable example (KTO), or "chosen" when no better text exists | He accepted it. Check that he did not delete it within a minute. |
| `escape` | Undesirable example | An explicit no. |
| `deviated` with `visible_ms` over about 600 ms | Undesirable, weak | He saw it and wrote something else. A short visibility may mean he never read it. |
| `deviated`, plus what he wrote instead | DPO pair: chosen = his real words, rejected = the suggestion | The strongest signal: his voice against the model's guess in the same context. |
| `superseded` | Drop | No decision was made. |

**A warning about accepted text.** Text accepted with Tab is model output. If later rounds train on documents that contain it, the model trains on itself, which is the model-collapse loop above. Exclude Tab spans from SFT data, and prefer pairs whose "chosen" side is text he typed himself.

**Which objective.** KTO needs only a yes or no per output, and its authors report that it matches or beats preference-based methods from 1B to 30B (abstract, [arXiv 2402.01306](https://arxiv.org/abs/2402.01306)). TRL's `KTOTrainer` is built for unpaired data ([TRL KTO](https://huggingface.co/docs/trl/kto_trainer)), with rows like `{"prompt": ..., "completion": ..., "label": true}` ([TRL formats](https://huggingface.co/docs/trl/dataset_formats)). That fits our log, where most events are single verdicts. DPO needs pairs and a frozen reference model ([arXiv 2305.18290](https://arxiv.org/abs/2305.18290)); the "deviated plus his words" rows are natural pairs. ORPO folds SFT and preference into one stage without a reference model (abstract, [arXiv 2403.07691](https://arxiv.org/abs/2403.07691)), which saves memory but mixes the two signals. Personalized preference tuning can erase general knowledge; BAPO anchors training to the base model's own outputs to limit this (abstract, [arXiv 2407.00693](https://arxiv.org/abs/2407.00693)). Start with KTO on top of the phase 1 adapter, with a low learning rate, and keep the held-out SFT score as a guard.

**How many events.** No source gives a threshold for style preferences. One public DPO run gained 5 points from about 2k pairs and 3 epochs, on math, after SFT ([Phil Schmid](https://www.philschmid.de/rl-with-llms-in-2025-dpo)). A GPT-2-scale study found that DPO adds only small gains over strong SFT (abstract, [arXiv 2603.20100](https://arxiv.org/abs/2603.20100)). Cursor's Tab model learns online from accept and reject at over 400 million requests a day, with new checkpoints several times a day ([Cursor](https://cursor.com/blog/tab-rl)); one writer produces about six orders of magnitude less. My working rule: wait for about 1,000 labelled events with context, and expect preference tuning to add less than phase 1. At the rate of the last two days that is 4 to 8 weeks, but those days were mixed development use, so this is a guess.

**The weekly loop.**

1. Sunday: export the last week's labelled events with context (local script, no model).
2. Train KTO for one or two epochs on all events so far, starting from the current adapter, on the Mac.
3. Fuse into `models/gemma-4-E2B-owner-vN-4bit`.
4. Gate: the held-out score and the guards must not get worse than the current model's, and the new model must rank last week's accepted suggestions above the rejected ones more often than the current model does.
5. Blind compare old against new on five fresh drafts; switch only on a win.

Data from the old model is off-policy for the new one. That is acceptable at a weekly cadence, and it is one more reason to expect small steps.

## 3. Tooling per hardware

**Mac (phases 1 and 3).**

- *mlx-lm 0.32.2*, the version the engine already locks. `mlx_lm.lora` does LoRA, DoRA and full training; a quantized `--model` means QLoRA; `--num-layers -1` adapts all layers, the default being the last 16 (`lora.py`, `LORA.md`). Gemma 4 support arrived in 0.31.2, and 0.31.3 fixed KV-shared layers creating unused projections ([releases](https://github.com/ml-explore/mlx-lm/releases)). In E2B, 20 of 35 layers reuse earlier keys and values and have no `k_proj` or `v_proj` (`gemma4_text.py`); the default last 16 layers are all such layers, so use `-1`. `LORA.md` does not list Gemma 4 among tested families, and I found no report of LoRA training on the `gemma4` type in mlx-lm, so the smoke run in step 2 is the real check.
- *Speed.* `LORA.md` reports about 250 tokens per second for a 7B model with 4 layers on an M1 Max; I found no controlled M4 Max figure. Hours = tokens x epochs / tokens per second, and the first report lines of the smoke run give the rate. At an assumed 500 tokens per second, 300k tokens x 3 epochs takes about 30 minutes and 3M tokens about 5 hours.
- *Memory.* E2B 4-bit takes 2.5 GB on disk and E4B 3.9 GB. Both fit with room to spare in 36 GB; `--grad-checkpoint` and batch size 1 lower the peak further.
- *Preference training on the Mac.* mlx-lm itself has no DPO or KTO. mlx-lm-lora adds DPO, ORPO, CPO and more, with `--train-mode dpo` and `{"prompt","chosen","rejected"}` rows, but no KTO ([README](https://raw.githubusercontent.com/Goekdeniz-Guelmez/mlx-lm-lora/main/README.md)). mlx-tune lists KTO as stable ([README](https://github.com/ARahim3/mlx-tune)). Neither page says whether it wraps prompts in a chat template, as mlx-lm's own `completions` format does. Check the tokenized rows before trusting either on a base model. If they wrap, use TRL on NVIDIA or write the KTO loss in MLX, which is one loss function over log-probabilities.

**NVIDIA at home or rented (phase 2).**

- *Unsloth.* The official Gemma 4 guide gives E2B LoRA at 8 to 10 GB, E4B LoRA at 17 GB and E2B RL at 9 GB, and suggests E4B QLoRA over E2B LoRA ([Unsloth Gemma 4](https://unsloth.ai/docs/models/gemma-4/train)). Its examples load the `-it` chat models; we must name the base `google/gemma-4-E2B`, which our MLX model's README lists as its source.
- *TRL plus PEFT.* Google's own QLoRA walkthrough uses Transformers, TRL, PEFT and bitsandbytes: rank 16, alpha 32, all seven projections, 2e-4, and a peak under 10 GB for E2B at 2,048 tokens and batch 2. It also starts from `-it`, then merges into a bf16 reload ([Gemma QLoRA](https://gemma.ai/tuning/qlora/)). TRL's standard format takes plain strings for language modeling, preference pairs and unpaired KTO rows, which suits a base model ([TRL formats](https://huggingface.co/docs/trl/dataset_formats)).
- *Axolotl.* Maintained, with Gemma 4 since 0.16.1 and the latest release 0.21.1 (27 October), including DPO and KTO fixes ([releases](https://github.com/axolotl-ai-cloud/axolotl/releases)). Its YAML configs suit repeatable sweeps.
- *torchtune.* Not maintained: Meta stopped active development in July 2025 and later pointed to torchforge ([issue 2883](https://github.com/meta-pytorch/torchtune/issues/2883)). Do not start there.

**What fits per card** (from the figures above; the rest is my estimate):

| VRAM | E2B | E4B | Other |
|---|---|---|---|
| 8 GB | QLoRA at 1,024 to 2,048 tokens, batch 1; bf16 LoRA is tight | Too tight | Fine for E2B sweeps, but the Mac already does this |
| 12 GB | bf16 LoRA | QLoRA (about 9 to 10 GB) | |
| 16 GB | bf16 LoRA with longer rows; KTO with a 4-bit reference model | QLoRA, comfortable | LFM2.5-2.6B LoRA likely fits |
| 24 GB | bf16 LoRA at high rank; DPO with a bf16 reference | bf16 LoRA (about 17 GB) | Full fine-tune of E2B (about 32 GB) still does not fit |

A 16 to 24 GB card adds little over the Mac for E2B. It earns its place for E4B in bf16, for many-arm sweeps run overnight, and for TRL's KTO if the MLX tools fail.

**Cloud prices** (list prices on 2026-11-29, per GPU-hour; RunPod and Modal bill per second):

| Provider | RTX 4090 24 GB | A100 80 GB | H100 80 GB | Source |
|---|---|---|---|---|
| RunPod | $0.34 community, $0.89 secure | $1.19 to $1.39 community, $2.09 to $2.19 secure | $1.99 to $2.69 community, $2.89 to $4.39 secure | [runpod.io/pricing](https://www.runpod.io/pricing) |
| Lambda | n/a | A100 40 GB: $1.99 | $3.79 PCIe, $4.89 SXM | [lambda.com/pricing](https://lambda.com/pricing) |
| Modal | n/a | $2.50 | $3.95 | [modal.com/pricing](https://modal.com/pricing) |
| Vast.ai | Marketplace prices, often below RunPod community; check the live grid | | | Its own page shows no fixed rates, only on-demand, interruptible and reserved types ([vast.ai/pricing](https://vast.ai/pricing)) |

**A realistic rental.** A sweep of six E2B bf16 LoRA runs on up to 3M tokens at three epochs is perhaps 1 to 2 hours per run on one 24 GB card or an A100 (my estimate; I found no benchmark). That costs about $3 to $15 on RunPod 4090s and about $15 to $40 on secure A100s or H100s. A rental of "a couple of days" is not needed for E2B. It would make sense only for a full fine-tune of E4B, which I do not recommend.

**Bringing a trained model back into the app.**

1. *From MLX (phases 1 and 3).* `mlx_lm.fuse` merges the adapter. Without `--dequantize` it dequantizes each layer, adds the update and re-quantizes with the same bits and group size (`tuner/lora.py`). The result is a 4-bit directory that the engine lists as a new model id after a restart. Re-quantizing can drown a small update; mlx-tune warns that its 4-bit merge "can lose a weak LoRA delta". So score the fused 4-bit model, never the adapter in full precision.
2. *Cleaner variant.* Download the bf16 base once (`mlx_lm.convert --hf-path google/gemma-4-E2B --mlx-path ../models/.conversion/gemma-4-E2B-bf16`), train LoRA on it, fuse with `--dequantize`, then run `mlx_lm.convert --hf-path <fused> --mlx-path ../models/gemma-4-E2B-owner-v1-4bit -q --q-bits 4 --q-group-size 64 --q-mode affine`. The adapter then learns against exact weights, and quantization happens once.
3. *From NVIDIA (untested).* Merge the PEFT adapter into the bf16 base (`merge_and_unload`), save safetensors with the tokenizer, copy the folder to the Mac, and run the same `mlx_lm.convert -q` line. That Transformers saves Gemma 4 in a layout `mlx_lm.convert` reads is likely, since our MLX model came from the same Hugging Face repo, but unchecked. GGUF is not needed: the engine runs MLX, and `mlx_lm.fuse --export-gguf` supports only Llama, Mistral and Mixtral anyway.
4. *Adapter without fusing.* `mlx_lm.server` accepts `--adapter-path` (`server.py`), but the engine's supervisor does not pass it today (`supervisor.rs`). Fusing needs no engine change and adds no per-token cost, so fuse.

A known pitfall: fused Gemma 4 E2B checkpoints once failed to load across mlx-lm and mlx-swift-lm because the two disagreed on the keys of KV-shared layers ([issue 1210](https://github.com/ml-explore/mlx-lm/issues/1210), closed in a cleanup without a confirmed fix). We load only in Python, but the first fused model must pass `tot-engine bench` before anything else.

## 4. Which base model

| Model | License | German | MLX | Latency here | Verdict |
|---|---|---|---|---|---|
| Gemma 4 E2B base | Apache 2.0 ([model card](https://gemma.ai/models/gemma-4/model-card/)) | Pretrained on 140+ languages, 262K vocabulary | `gemma4`, served today | 113 ms p50 (ARCHITECTURE.md) | **Fine-tune this first.** Same latency, same engine path, the cleanest license. |
| Gemma 4 E4B base | Apache 2.0 | Same tokenizer | Installed | 180 ms p50; 25% first-word match against E2B's 55% in one 20-cut run | Phase 2 only, and only if a tuned E4B stays under the 300 ms target |
| LFM2.5-2.6B base | LFM Open License v1.0: free below $10M annual revenue, personal use fine, fine-tunes allowed with notices ([license](https://huggingface.co/LiquidAI/LFM2.5-2.6B-Base/blob/main/LICENSE)) | German among 16 languages, 128K vocabulary; the card recommends it for fine-tuning ([card](https://huggingface.co/LiquidAI/LFM2.5-2.6B-Base)) | `lfm2`, installed as a trial | Not measured with the current engine | A cheap second arm in phase 1: same commands, different `--model` |

E2B has 2.3B effective parameters but 5.1B with embeddings. LoRA in mlx-lm adapts only the transformer layers, so the large per-layer embeddings stay untouched and the adapter stays small. A tuned model may also need fewer prompt samples, and a shorter prompt is faster on the first, uncached request. Measure that too.

## 5. Evaluation: what "beats the baseline" means

The baseline is today's production setup: Gemma 4 E2B base 4-bit with the owner's chosen `prompt.md` and samples. Every candidate is the final fused 4-bit model, exactly as the engine serves it.

**Data rules.**

- The held-out texts in `heldout.txt` are chosen before training. They stay out of the training data, and out of `{{voice}}` during evaluation. A held-out text that sits in the samples scores copying, not voice.
- At least one held-out text is German, and its score is reported separately.
- About eight held-out texts let the bootstrap resample whole texts. With fewer, resample cuts and say so, as the voice-prompting page does.
- After four weeks, add a "future" set: texts written after the training date. This is the honest test of a personal model.

**Metrics.**

1. *Held-out log-probability (primary).* Use the method in [voice prompting](2026-11-29-voice-prompting.md#measurement): leave-one-out cuts, the exact engine prompt from `/context`, the mean log-probability of the true next five words, and a bootstrap interval over texts. Score three arms on the same cuts: baseline (base plus samples), tuned plus samples, and tuned without samples. The scoring script that page calls later work must take the model directory as an argument. Until it exists, `mlx_lm.lora --test` on the `test.jsonl` from step 1 gives a quick signal (`--adapter-path ""` scores the base). It scores raw text without the prompt, so it cannot decide on its own.
2. *First-word match.* `tot-engine bench` per model, with the same texts and token setting.
3. *Copy rate.* The share of suggestions of three or more words whose whole word sequence appears verbatim in the training corpus, next to the same rate for his real continuations of the held-out texts against his other texts. A rate above his own means memorization.
4. *Forgetting.* Log-probability on a fixed slice of generic English and German text (for example from FineWeb-2) must not drop by more than a small margin. I suggest 2%, to be tuned.
5. *Latency.* `tot-engine bench` p50 within 10% of the baseline and under PRODUCT.md's 300 ms.
6. *Blind test.* `tot-engine compare` with `{"model":"gemma-4-E2B-4bit"}` against `{"model":"gemma-4-E2B-owner-v1-4bit"}` on fresh drafts.

**The bar.** Adopt a tuned model only if all five hold:

1. Its held-out log-probability interval against the baseline excludes zero overall, and the German slice is not worse.
2. First-word match is not lower.
3. The copy rate is not above his own reuse.
4. The forgetting and latency guards hold.
5. It wins the blind test, for example 20 or more of 30 picks (one-sided binomial p of about 0.05).

Then run it for a week and check that Tab acceptance per displayed suggestion in `tot-engine stats` does not fall. Only aggregate numbers go into Git.

## 6. Privacy

**On the Mac (phases 1 and 3).** Nothing leaves the machine. Keep the corpus, data files, adapters and fused models out of Git: training data lives under `$TOT_HOME/.train-o-thought/training/`, and fused models under `models/`, which Git already ignores. Do not pass `--report-to`, which sends logs to wandb or swanlab, and never use `--upload-repo`. A fused model carries traces of his text and can leak phrases, so treat it like the texts themselves.

**On a home GPU.** PRODUCT.md law 3 forbids cloud services, not his own hardware, but VISION.md's direction test asks whether the text stays on his Mac. Copy over the local network or an encrypted drive, delete the data on the PC after training, and keep cloud sync off on the PC during the run.

**In the cloud.** This departs from PRODUCT.md law 3 ("No text, draft, or training data goes to a cloud service") and from VISION.md's "keep my text on my Mac". The owner must change that line first. If he does:

- Choose a vetted data-centre tier: RunPod Secure Cloud, or Vast.ai's "Secure Cloud" filter. Vast itself warns that individual hosts have weaker security and recommends encrypting data before upload and destroying instances afterwards ([Vast security FAQ](https://docs.vast.ai/documentation/reference/faq/security)).
- Upload only the prepared `train.jsonl` and `valid.jsonl`, encrypted (for example with `age`), and decrypt them into RAM (`/dev/shm`) on the instance. Never upload the held-out texts.
- Use the container disk only: no network volume, no Hugging Face uploads, no wandb.
- Download the merged model and check its checksum. Then terminate (not stop) the instance, delete any volume, and confirm in the provider console that nothing is left and billing has stopped.
- Know the limit: the host can read memory while the job runs. Encryption protects data at rest and in transit, not in use.

## Open questions for the owner

1. How much of your own writing can you collect, and in which languages and kinds (essays, notes, emails, chats)? Step 1 prints the token count.
2. Which texts should form the fixed held-out set? They stay out of training for good.
3. Do you have an NVIDIA card, and how much VRAM? Below 16 GB it adds little over the Mac for E2B.
4. Will you allow cloud training at all? It needs a change to PRODUCT.md law 3.
5. Do emails and chats count as your voice, or only writing you published or kept?
6. May the engine store the draft tail and your real continuation locally, so the preference loop can start? That is a seam change and needs review.

## Not used as evidence

- "Fine-Tuning Gemma 4 on a Mac Mini" (Medium, Able Wong): returned 403, not read.
- "AI models collapse when trained on recursively generated data" (Nature, 2024): redirected to a login; the arXiv abstract of the same work is cited instead.
- Third-party Vast.ai and RTX 4090 price trackers (markaicode, altstreet, aiminingco): seen in search summaries only, so the price table gives no Vast numbers.
- A sonnet-generation DPO study that a search summary said collapsed at 325 pairs from 65 prompts: the abstract I opened (arXiv 2603.20100) does not state those numbers.
- The KTO trainer's guidance on weighting imbalanced desirable and undesirable examples: the fetched TRL page was cut off before that section.
- An insiderllm guide's M4 Max LoRA speed (about 380 tokens per second): method unknown.
