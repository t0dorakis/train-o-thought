# Word choice and surprise

Hovering a word underlines it; clicking it opens a column of alternatives with their probabilities. Up and Down preview a word in place, Enter keeps it and Esc restores the original. Cmd+P shows how likely the model found each word.

## Sub-features

- `hover`: a 1 px underline under the word.
- `missing`: `word-download-glyph` reads `↓ 3.4 GB`; click `word-download` to install, then the same element shows progress. On success `word-list` opens if still on that word.
- `menu`: the click opens `word-list` with `label-N` choices and `index-N` percentages.
- `keep`: Down then Enter replaces the word as one undo step.
- `restore`: Down then Esc puts the original back.
- `surprise`: Cmd+P shows `surprise-<byte>` percentages and a caption.

## How to get to it (user POV)

- Move the pointer over a word, then click it.
- Cmd+P anywhere in the editor; Cmd+P again hides it.

## Driving it with look

Preconditions: baseline; `--fake-suggest` stubs `/alternatives` and `/surprise` too. In 1080x720, `walking` in the draft below is key `8:15` with its centre near x 297, y 126.

- **Open the menu:** hover and click the word.
  `.agents/skills/verify/scripts/look words 'We were walking at the river.' '[{"t":0.2,"type":"move","x":297,"y":126},{"t":0.4,"type":"click","x":297,"y":126}]' 1.6 --fake-suggest ' river'`
  Proof: `word-list` present, `label-0` is `walking`, then `waiting`, `standing`, `sitting`; look at `app/proof/work/look/words.png`.
- **Keep a choice:** add Down and Enter.
  `.agents/skills/verify/scripts/look keep 'We were walking at the river.' '[{"t":0.2,"type":"move","x":297,"y":126},{"t":0.4,"type":"click","x":297,"y":126},{"t":0.6,"type":"key","name":"Down"},{"t":0.8,"type":"key","name":"Enter"}]' 1.1 --fake-suggest ' river'`
  Proof: `draft after: 'We were waiting at the river.'`.
- **Surprise view:** Cmd+P.
  `.agents/skills/verify/scripts/look surprise 'We were walking at the river.' '[{"t":0.3,"type":"key","name":"p","cmd":true}]' 1 --fake-suggest ''`
  Proof: `surprise-19` reads `50%` and `surprise-caption` is present.

## Gotchas

- `cd app && cargo run --release --locked --example tot-proof -- installs` verifies missing, progress, action, and leaving the word before installation finishes. Open `installs/word-*.png` under the proof directory. For real results use a private engine with a staged E2B and take the model slot.
- Coordinates move with `--size`; read the word's `rect` from a first run.
