# Voice experiment (#19)

The experiment only. It does not change the engine prompt, editor settings, or current voice. Run from the repository root with the engine's Python environment (`mlx-lm` 0.32.2 as measured). Use the local **base** `gemma-4-E2B-4bit` directory. No server other than the owned loopback worker on 8795 is used.

```sh
umask 077
research=.mephisto-proof
mkdir -p "$research"
home="$HOME/Documents/Train of Thought"
samples="$home/samples"
model="$HOME/dev/train-o-thought/models/gemma-4-E2B-4bit"
slot="$HOME/dev/_scratch/mephisto/model-slot"
python -m unittest discover -s engine/experiments/voice -v

# Explicit consent only: this command sends the named voice sources to Claude
# Code's configured provider. Never include the held-out drafts here.
python engine/experiments/voice/distil.py --source "$samples/thesis/thesis.md" \
  --samples "$samples" --model "$model" --ranking "$research/ranking.json"

# Local only. Use a new output directory on each run.
python engine/experiments/voice/replay.py --home "$home" --samples "$samples" \
  --model "$model" --slot "$slot" --out "$research/full"
```

Use only drafts that were not distilled or already present in the thesis voice. If using additional English prose for distillation, keep it outside the evaluation directory or put it under `samples/`. Distillation asks Fable for ranked IDs, then joins the original spans without accepting model-authored text. The four nested budgets are measured with Gemma's own tokenizer (no special tokens); the script refuses to replace existing voice folders. `thesis` is loaded in newest-file order under the original 12,000-character cap. Keep the source, voices, rankings and replay output out of Git.

- **Paired replay:** seed 19 draws 200 distinct prefixes across Markdown drafts, excluding hidden directories and `samples/`. Eligible cuts are after a word before whitespace, with at least five preceding words (including the word at the cut) and three following words. `--pilot` can use fewer; it is not the 200-cut experiment. Adjacent cuts from one draft aren't independent evidence.
- **Serving:** one isolated locked worker; greedy base completions, original separator and 6,000-character draft tail, newline stop, 12 output tokens, Tab shaping. Penalty 1.1 and 1.3 use the MLX server's 20-token repetition context and are tried on the top unpenalized variant. The ranking maximizes word overlap, then literal prefix match, then minimizes draft repetition and empty rate. Penalty choice from the same cuts is exploratory and needs a fresh holdout before changing defaults.
- **Scores:** exact = non-empty insertion is a literal prefix of the draft suffix (including spaces and punctuation). First = case-folded first-word match. Overlap = multiset word overlap divided by output word count against the same number of actual next words, zero for empty/no-word output. Repeat/copy = any case-folded contiguous word trigram in the last 500 draft characters / in the assembled voice, respectively; these are overlap flags, not proof of copying. Loop = a repeated trigram inside the suggestion. Empty = no shaped insertion. All rates include all cuts. Median latency is the non-streaming localhost completion + shaping, excluding the nearby-prefix warm-up at `cut - 40` characters when possible; not keystroke-to-first-word latency.
- **Receipts:** `summary.json` provides the table data; `rows.jsonl` provides paired examples by `(draft, offset)`. Keep raw output local. Report any corpus/style or cache caveats with the metrics.
