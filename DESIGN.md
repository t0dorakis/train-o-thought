# Train of Thought: Design

Status: draft v1.

## Idea

A black box for writing. It feels like a terminal, made for prose. Swiss design guides every choice: one typeface, a strict grid, flush-left text, and nothing that is not the writing itself.

The writing window shows your text, a suggestion and one silent dot. It shows no menus in the window, no toolbar, no title, no word count, no status line and no labels.

## Rules

1. **Only the text.** On the writing surface, everything visible is writing or a suggestion, apart from the inspection dot and explicitly opened tools.
2. **One typeface.** Geist Mono, from the Geist family by Vercel (v1.9.2, SIL Open Font License). The app ships the font in `design/fonts/`. It never falls back to a system font.
3. **No accent colour.** Everything is black, white and grey. The caret is white.
4. **Black for writing.** White is reserved for context inspection, not a light theme.
5. **No ornament.** It uses no borders, shadows, gradients, blur, rounded panels or icons inside the window.

## Colour

| Role | Value | Use |
|---|---|---|
| Ground | `#000000` | Window background, edge to edge |
| Ink | `#E6E6E6` | Your text and the caret. It is not pure white, so glare stays low on black. |
| Ghost | `#5C5C5C` | Suggested text after the caret |
| Quiet | `#2A2A2A` | Selection background |

## Typography

- **Face:** Geist Mono Regular for body text. Bold marks Markdown headings and `**strong**`. Italic marks `*emphasis*`. No other weights appear.
- **Size:** 17 px body text.
- **Leading:** 28 px line height (about 1.65). Every vertical distance is a multiple of 4 px, so the text sits on a 4 px baseline grid.
- **Measure:** 64 characters per line at most. A monospaced face makes this exact. The text column narrows on small windows, down to a 32 px margin.
- **Tracking:** 0 for body text. Geist Mono is spaced for code, and prose at 17 px reads well without changes.
- **Features:** ligatures off (`liga 0`, `calt 0`). Prose must show every character as typed.
- **Alignment:** flush left, ragged right. No justification and no automatic hyphenation.
- **Markdown:** the syntax stays visible (`#`, `*`, `>`), set in Ghost grey. Headings keep the body size and turn bold, Swiss style: hierarchy comes from weight and space, not from size.
- **Paragraphs:** one empty line between paragraphs. No first-line indent.

## Grid and layout

- The window is divided into 12 columns.
- The text column starts at the left edge of column 3 and runs 64 characters wide. This asymmetric placement is deliberate Swiss practice. The text does not sit in the centre.
- Top margin: 4 lines (112 px). The text scrolls so the active line stays in the upper third of the window, like a typewriter.
- The title bar is transparent and merges with the ground. The window buttons appear only while the pointer is near the top edge.

## Caret and suggestions

- **Caret:** an Ink bar, 2 px wide and the full line height. It blinks slowly (1 s period) while idle and stays solid while you type.
- **Tab completion:** grey Ghost text continues directly after the caret on the same line, in the same face and size. It appears with no animation. Tab accepts it. Esc dismisses it. Typing through matching characters keeps the remaining text; editing or moving the caret away clears it.
- **Accepted text** turns into Ink at once. Nothing marks which words came from a model.

## Context inspection

An 8 px round dot, centred in a 32 px target 8 px from the top and right edges, is Ink on black. Click it or press Cmd+I to inspect the next Tab prompt. The whole ground switches to white and the dot turns black; the same controls return to writing at the same caret. Opening inspection hides any ghost and never asks for a new one.

- At the writing column’s left edge and 112 px top inset, a single chain in Geist Mono 12/20 reads `voice → * * * → draft → model → ghost`. The separator node stands for the literal dividing line. Small black bars below the three input stations show their shares of prompt text, measured in tokens where available and in characters otherwise. Model and ghost are downstream, not context. Empty inputs have no black bar.
- The complete active voice, not just the portion in the prompt, follows 56 px below the graph. Set it as plain text at the writing measure in Geist Mono 17/28, near-black on white, with no heading and no truncation. Scroll the page to read the rest. A dash means no voice text.
- The inspector reads a fresh snapshot at the current caret each time it opens. It never edits the document, displays a generated ghost, or guesses prompt contents when the engine cannot answer.

## App icon

The owner's pen sketch is the mark: a loose black line doubles back through uneven loops and trails off below. The grey paper was removed and Potrace smoothed the scan noise without redrawing the line. The trace sits centered on a white rounded square, inset 100 px on a transparent 1024 px canvas. The mark stays inside the 824 px macOS icon field with clear space on all sides.

`design/icon.svg` is the source. Run `design/render-icon.sh` on macOS with ImageMagick to rebuild `design/AppIcon.icns` at all five Apple icon sizes (16, 32, 128, 256 and 512 pt at 1× and 2×). Run `scripts/bundle-app.sh` to build `dist/Train of Thought.app` with the checked-in icon. The bundle is for local use and does not include the suggestion engine.

## Word choice

- **Hover:** a word under the pointer gets a 1 px Ghost underline, 3 px below the baseline, exactly as wide as the word. No glow, no colour, no animation.
- **Click a word:** a column of choices opens directly below the word, left-aligned with it. It has a black ground, so text underneath does not show through, and no border. It closes when you press Esc, click outside it, or type.
- **Each choice** is set in body type (Geist Mono 17/28). Its probability sits at its top right as a small index in Geist Mono 9 px, Ghost grey, like a footnote mark: `waiting¹⁶%`. Use whole percent from 1% up and one decimal below (`.4%`). This small number is the brutalist detail. It is data, not decoration.
- **Order:** the original word first (with an index if the engine returned a probability), then the alternatives from most to least likely.
- **Selected choice** in Ink, others in Ghost. Up and Down move the selection, and the word in the text changes live so you read it in its sentence. Enter or a click keeps it as one undo step. Esc puts the original back.
- **While waiting** for the first list (about 0.2 to 0.4 s), the underline stays and nothing else is drawn.

## Surprise view

Cmd+P shows how expected each word was. Every word gets its probability as the same 9 px Ghost index at its top right. Words above 20% probability, the predictable ones, turn Ghost grey. Everything else stays Ink. The view refreshes about 0.6 s after typing stops. Cmd+P again hides it.

## Grammar

Grammar checking marks mistakes and never rewrites. It is off by default.

- **Switch:** Cmd+G turns it on and off. The Cmd+D panel shows a `grammar` row with `off` and `on`, styled like the other rows. Nothing appears on the writing surface to show the state.
- **Engine:** Harper (harper-core, Rust, rule-based, offline), inside the app. English only. Paragraphs that are mostly German get no marks.
- **Mark:** a dotted 1 px underline in Ghost grey under the flagged span, 3 px below the baseline: 1 px dots, 2 px gaps. It must read clearly differently from the solid hover underline.
- **Quiet while writing:** the line holding the caret gets no marks. Checking runs about 0.5 s after typing stops, on the whole document except that line.
- **Click a marked span:** the same column as word choice opens below it. The first line is Harper's short message in Ghost grey, 12 px, lowercase where possible (`missing article`). It cannot be selected. Below it are Harper's suggestions in body type, then the original as the last choice. Up/Down preview live, Enter applies that one fix as one undo step, Esc changes nothing.
- **Spelling:** Harper's spelling lints count too, but names and words from the active voice samples are not flagged.
- Grammar marks and the Cmd+P surprise view can be on at the same time.

**Implementation decision:** Harper parses the full Markdown source off the UI thread. Marks are tied to the current text revision; the display hides marks that touch the caret's source line, including any wrapped parts of that line. The spelling dictionary uses only the active voice, from the same samples directory as the engine. Without an active voice it uses Harper's built-in words and names.

## Sound

Typing has a quiet, dry click with a short pitched tail, synthesized locally without samples. Letters and punctuation walk up or down a D major pentatonic scale; Space resolves to the nearest root, Return lands on the low root, and Backspace steps down more softly. Each strike varies slightly in tuning, timbre and level. Faster typing makes the voices shorter and quieter. Navigation and shortcuts stay quiet. Accepting a suggestion with Tab plays a quiet, mechanical two-stage clack; a longer insertion gives the second stage a slightly longer tail, still under 200 ms. Typing through a suggestion plays only the ordinary key sounds. The first window frame triggers a one-shot cue in the same style, like three contacts settling into place.

Sound is enabled at each launch. Use `sound off on` in Cmd+D to mute or restore it; muting cuts the startup cue too, and restoring sound does not replay it. There is no icon or indicator on the writing surface. The output follows the system volume. The editor never waits for audio and stays usable without an output device.

**Implementation decision:** CPAL opens one Core Audio stream off the UI thread. A bounded single-producer/single-consumer queue feeds the mixer without blocking either thread. Keep the device's buffer settings; key-to-buffer latency depends on the output device. Tab and startup use filtered noise and detuned pulses at a reduced sample rate, held at the output rate, with a 4-bit quantized prediction residual for grit. They use no samples or console codec. Relay is the default; Ratchet and Motor can be selected by changing `FAMILY` in `app/src/sound.rs`. `train-o-thought --render-sound typing.txt out.wav` renders the same startup, then the typing and accepts at a repeatable cadence. In the UTF-8 script, LF is Return and U+0008 is Backspace. A literal Tab takes the rest of its line (or file) as the accepted text; that text and its terminating LF are not played as keystrokes.

## Debug panel

A developer tool, hidden by default. Cmd+D shows and hides it.

- It sits in the bottom-left corner, aligned to the text column's left edge, 32 px above the window bottom.
- Geist Mono 12 px on 20 px leading. Labels and unselected models in Ghost grey, the selected model in Ink. No background, no border.
- The `fast` row lists the available completion models. Clicking an id selects it.
- The `voice` row lists the voices the engine offers (`none`, `thesis`, ...). Clicking one switches it.
- The `grammar` and `sound` rows show `off` and `on`.
- The `last` row shows the model and time in ms for the last suggestion response.

## Not in this design

- Settings screens, sidebars, file browsers, tabs.
- Statistics, counters, progress bars.
- Themes, font pickers, light mode.

## Open questions

- **Geist Mono or Geist?** Geist Mono gives the terminal feel. Proportional Geist sets prose more evenly. This draft uses Geist Mono. One test page in each would settle it.
- **Line length:** 64 characters is a starting point. A typographer may prefer 60 to 72.
