# Tab completion

While the writer types, grey ghost text continues the sentence after the caret. Tab accepts it as ink, Esc dismisses it, and typing through matching characters keeps the rest.

## Sub-features

- `ghost`: a suggestion appears after the caret on the same line.
- `tab`: Tab inserts the ghost into the draft.
- `escape`: Esc removes the ghost and leaves the draft.
- `type-through`: typing the ghost's next characters keeps the remainder.
- `undo`: Cmd+Z after Tab removes the accepted text.

## How to get to it (user POV)

- Type in the editor and pause; the ghost appears.
- Tab, Esc, typing or Cmd+Z act on it.

## Driving it with look

Preconditions: baseline; `--fake-suggest ' river'` stands in for the model.

- **Accept:** type, then Tab.
  `.agents/skills/verify/scripts/look tab 'Rain falls' '[{"t":0.1,"type":"type","text":" on the","every":0.02},{"t":0.8,"type":"key","name":"Tab"}]' 1.2 --fake-suggest ' river'`
  Proof: `draft after: 'Rain falls on the river'`, `tot-event feedback fake-1 tab ...`.
- **Dismiss:** type, then Esc.
  `.agents/skills/verify/scripts/look escape 'Rain falls' '[{"t":0.1,"type":"type","text":" on the","every":0.02},{"t":0.8,"type":"key","name":"Escape"}]' 1.2 --fake-suggest ' river'`
  Proof: `draft after: 'Rain falls on the'`, no `ghost` key, `feedback fake-1 escape ...`.
- **Real model:** start `.agents/skills/verify/scripts/smoke 8791 --hold` in the background, then rerun the Accept command with `TOT_ENGINE_URL=http://127.0.0.1:8791` in front of it and no `--fake-suggest`. Proof: the draft grows by the model's words. Then stop the engine with the `kill -TERM <pid>` its hold line prints.

## Gotchas

- The ghost waits for a pause; an `--at` right after the last keystroke shows none.
- `--fake-suggest` answers every request, so it cannot prove prompt or model behaviour.
- After Tab the app asks again; a second ghost (`fake-2`) in the tree is expected.
