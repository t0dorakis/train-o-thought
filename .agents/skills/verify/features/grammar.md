# Grammar

Grammar checking is off by default. Cmd+G turns it on; Harper marks mistakes with a dotted underline outside the caret's line. Clicking a mark opens Harper's message and suggestions; Enter applies one fix.

## Sub-features

- `switch`: Cmd+G or the `grammar` row in the white view.
- `marks`: `grammar-mark-<start>-<end>-0` keys, except spans touching the caret. Marks on unaffected words follow text displaced by a choice list.
- `fix`: click a mark; `grammar-message` heads the interlinear `word-list`. Down then Enter applies a suggestion.

## How to get to it (user POV)

- Cmd+G in the editor, or Cmd+I and `grammar on`.
- Click a dotted word.

## Driving it with look

Preconditions: baseline; `--fake-suggest ''` keeps the ghost out of the way. A `mark` event named `grammar-ready:` waits for the real Harper check. The trailing newline (bash `$'...'` quoting) moves the caret off the checked line.

- **Marks:** switch on and wait.
  `.agents/skills/verify/scripts/look marks $'This is an test.\n' '[{"t":0.1,"type":"key","name":"g","cmd":true},{"t":0.7,"type":"mark","name":"grammar-ready:"}]' 1 --fake-suggest ''`
  Proof: `grammar-mark-8-10-0` present; look at `app/proof/work/look/marks.png` for the dotted line.
- **Fix:** switch on, wait, click `an`, pick `a`.
  `.agents/skills/verify/scripts/look grammar $'This is an test.\n' '[{"t":0.1,"type":"key","name":"g","cmd":true},{"t":0.7,"type":"mark","name":"grammar-ready:"},{"t":1.5,"type":"click","x":272,"y":126},{"t":1.8,"type":"key","name":"Down"},{"t":2.1,"type":"key","name":"Enter"}]' 2.3 --fake-suggest ''`
  Proof: `draft after: 'This is a test.\n'`.

## Gotchas

- With the caret in or on the edge of the faulty span, that mark hides; it reappears when the caret leaves.
- Mostly German paragraphs get no marks.
