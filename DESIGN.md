# Train of Thought: Design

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

## Context settings

See the [approved instrument sketch](design/sketches/context-instrument.html) for the layout concept; the live controls are specified below.

Cmd+I or the 8 px dot opens the white view, the only settings surface. The dot turns black. The draft and its selection stay intact; the inline ghost disappears.

- Geist Mono 12/20, white ground, black and grey only. The top bar shows the total tokens against the model's context window, with the voice and draft counts as text. Its 3 px bar fills by total / context window, at least 2 px once any token is used; inside the fill, the draft's share is grey and the rest is black. With no known context window the bar stays empty. When the voice outweighs the draft, say so with a quiet underlined note. A dash means the tokenizer count is unavailable.
- Each text is one node: name, on/off dot, share line, token count and `open`. Drag the line to keep 5–100% of the text. The wires carry the texts into `prompt.md`, then into the model and its live ghost preview. Line weight follows share; an off wire is dashed grey. The wide layout reads left to right; narrow windows stack the nodes in one scrollable column. Drag node titles to arrange them; the app saves the offsets.
- The dashed `+ text` node creates and opens a new Markdown sample. `open` on a text or prompt edits it in the ordinary black editor, with the same type and measure as the draft. The dot or Cmd+I returns to the graph after the file is saved. The next return to writing restores the draft exactly as left, including its selection and undo history.
- The model node lists completion models (trial models carry `· new`) and separate words and Dream diffusion rows. A down arrow requests a download, `···` means queued, and `…` with one thin grey line shows progress. The `×` beside either transfer state cancels it, retaining partial bytes. An open circle means installed, and a filled circle marks the selected installed completion model. The words row is ready when the matching Gemma E2B completion file is installed; it has no separate remove button for that shared file. Click an installed completion row to select it; downloading one does not also select it. The row's help names the state, download size and license. A removable model has a small ×; press it again when it reads ×? to confirm. On failure a quiet line gives the reason; click the download arrow to retry and resume. Models are never bundled or fetched by typing. On first launch, if there is no installed completion model, the app queues recommended Gemma E2B once. Cancelled or failed automatic downloads can be resumed from the model row.
- Temperature and completion length remain in the model node. Below the graph are three persistent switches: grammar, sound and surprise. The ghost is a preview, not an inline offer; it sends neither display nor acceptance feedback.

## App icon

The owner's pen sketch, traced, centered on a white rounded square inside the 824 px macOS icon field. `design/icon.svg` is the source. `design/render-icon.sh` (macOS, ImageMagick) rebuilds `design/AppIcon.icns`. `scripts/bundle-app.sh` builds `dist/Train of Thought.app` with its own engine.

### First launch

The black editor stays writable. Above the draft, at its left edge, a small muted dot and one 12 pt grey line say “Starting the local engine…” only until the engine can answer; then the line disappears and the context dot returns. A failure replaces progress with one line and a Retry button. No modal, percentage or installer output.

## Word choice

- **Hover:** a word under the pointer gets a 1 px Ghost underline, 3 px below the baseline, exactly as wide as the word. No glow, no colour, no animation.
- **Click a word:** a column of choices opens directly below the word, left-aligned with it. It has a black ground, so text underneath does not show through, and no border. It closes when you press Esc, click outside it, or type.
- **Each choice** is set in body type (Geist Mono 17/28). Its probability sits at its top right as a small index in Geist Mono 9 px, Ghost grey, like a footnote mark: `waiting¹⁶%`. Use whole percent from 1% up and one decimal below (`.4%`). It is data, not decoration.
- **Order:** the original word first (with an index if the engine returned a probability), then the alternatives from most to least likely.
- **Selected choice** in Ink, others in Ghost. Up and Down move the selection, and the word in the text changes live so you read it in its sentence. Enter or a click keeps it as one undo step. Esc puts the original back.
- **While waiting** for the first list (about 0.2 to 0.4 s), the underline stays and nothing else is drawn. If its checkpoint is missing, one small Ghost `↓` with the download size appears at the list anchor instead. Click it to download. `··· ×` means queued; `…` with a percent and `×` shows progress. Click either transfer status to cancel. When the download finishes, the list opens at the same word if the writer has not moved on. Failures restore the arrow; its hover help gives the reason.

## Diffusion

Selecting a sentence offers rewrites of it. Tab completion stays the default, and nothing about diffusion is visible without a selection.

- **Offer:** select at least three words (at most 300 characters) and hold still for 0.7 s. One small mark fades in over 0.2 s: a dithered block `▒` in Geist Mono 11 px, Ghost grey, at the top right of the selection's first visual line, in the band where surprise indices sit. For a one-line selection that is just above its end; for a wrapped one it is the first line's right edge, so the mark never sits on the selection ground. Hover turns it Ink. It has no label and no tooltip, and nothing starts by itself. A quicker copy, delete or retype never sees it. A single word or two keeps the word menu and the normal selection, with no mark.
- **Start:** clicking the mark, or pressing Tab while the selection is held (also before the mark has faded in), starts the rewrite. Tab has no other meaning with a selection, because the ghost only shows at a collapsed caret.
- **Mark leaves:** changing, collapsing or typing over the selection, Esc, opening the white view and leaving the editor remove the mark. Copy keeps it. After Esc neither the mark nor Tab starts that same selection again. Grammar marks and surprise indices stay while the mark shows.
- **Dissolve:** once the engine accepts the request, the selected span turns into block characters (`░ ▒ ▓ █`) in Ghost grey, one per character, on the Quiet selection ground. The glyphs shimmer at 12 frames a second. This dissolve is the only frame the app invents.
- **Crystallize:** the span then shows the model's real intermediate denoising states. Each still-noisy token reads as a word of glyphs (a space, then about the original's characters per token less one); settled words appear in Ink, in the model's own order, often punctuation and joints first. The first rewrite previews inline in the sentence.
- **Alternatives:** up to three rewrites sit directly below the span's last line, flush with the text column, in Geist Mono 12/20 on a black band. The rows are the rewrites alone, with no labels, numbers or hints. The selected one is Ink, the others Ghost. Each crystallizes in its own row as it arrives. A rewrite that repeats another or the original is dropped.
- **Keys:** Up and Down choose a rewrite and preview it inline. Enter keeps it as one undo step and leaves the caret after it; Enter before that rewrite has settled does nothing. Esc puts the original back, keeps the selection and does not start again for that selection. Clicking a row keeps it.
- **Leaving:** any other key leaves the mode first and then does what it always does, so typing replaces the selection, Cmd+C copies the original and Shift+arrows extend the selection. Moving the caret or the selection also leaves it.
- **Quiet:** while the mode is open (not while the mark only offers it), word hover, grammar marks and surprise indices hide, because their positions belong to the original text. If Dream is missing, starting a rewrite queues its download automatically. The mark becomes the same small queued or progress control used by word choice, in the mark’s place. On cancellation or failure it becomes a down arrow with its size (`↓ 4.7 GB`); click to resume. Installation starts the original rewrite only while the same mark and selection still hold. Leaving the tool dismisses the marker, not the transfer. If the engine is busy or diffusion is disabled, the mark goes and nothing else appears.
- **No states:** a backend that returns rewrites without intermediate states gets a calm synthetic reveal: the rewrite's characters settle from noise in a fixed scattered order over 0.8 s.

**Implementation decision:** `/diffuse` streams frames as NDJSON, so the first real state appears after one model pass instead of after the whole run. The engine computes the context once per selection and reuses its keys and values for every step (Fast-dLLM dual cache), which made a 12-token rewrite about 3x faster with similar quality on the test sentences (the outputs differ from exact recomputation). Dream caps denoising at 11 steps and can reveal its first greedy tokens from a smaller two-sided window. Longer spans settle several tokens per step and can read worse.

## Surprise view

Cmd+P shows how expected each word was. Every word gets its probability as the same 9 px Ghost index at its top right. Words above 20% probability, the predictable ones, turn Ghost grey. Everything else stays Ink. The view refreshes about 0.6 s after typing stops. A 12 px Ghost caption at the bottom edge explains the numbers; it sits on a black band and hides while a word menu is open. Cmd+P again hides the view.

## Grammar

Grammar checking marks mistakes and never rewrites. It is off by default.

- **Switch:** Cmd+G turns it on and off. The white view shows a `grammar` row with `off` and `on`, styled like the other rows. Nothing appears on the writing surface to show the state.
- **Engine:** Harper (harper-core, Rust, rule-based, offline), inside the app. English only. Paragraphs that are mostly German get no marks.
- **Mark:** a dotted 1 px underline in Ghost grey under the flagged span, 3 px below the baseline: 1 px dots, 2 px gaps. It must read clearly differently from the solid hover underline.
- **Quiet while writing:** typing clears the marks, and checking runs about 0.5 s after typing stops, on the whole document. The mark the caret sits in or touches stays hidden, so the word being written is not flagged; every other mark shows, also on the caret's line. When grammar is on at launch, the opened draft is checked without waiting for an edit.
- **Click a marked span:** the same column as word choice opens below it. The first line is Harper's short message in Ghost grey, 12 px, lowercase where possible (`missing article`). It cannot be selected. Below it are Harper's suggestions in body type, then the original as the last choice. Up/Down preview live, Enter applies that one fix as one undo step, Esc changes nothing.
- **Spelling:** Harper's spelling lints count too, but names and words from the enabled context samples are not flagged.
- Grammar marks and the Cmd+P surprise view can be on at the same time.

**Implementation decision:** Harper parses the full Markdown source off the UI thread. Marks are tied to the current text revision; the display hides only a mark whose span contains or borders the caret. A whole-line rule hid every mark in a one-paragraph draft. The spelling dictionary includes the full text of each enabled sample. With no enabled samples it uses Harper’s built-in words and names.

## Sound

Typing has a quiet, dry click with a short pitched tail, synthesized locally without samples. Letters and punctuation walk up or down a D major pentatonic scale; Space resolves to the nearest root, Return lands on the low root, and Backspace steps down more softly. Each strike varies slightly in tuning, timbre and level. Faster typing makes the voices shorter and quieter. Navigation and shortcuts stay quiet. Accepting a suggestion with Tab plays Ratchet, a quiet mechanical clack in three bright ticks. A longer insertion extends the last tick's tail, still under 200 ms. Typing through a suggestion plays only the ordinary key sounds. The first window frame triggers Motor, a one-shot cue with a low detuned buzz and softer knocks.

Sound defaults to on and remembers the last setting. Use `sound off on` in the white view to mute or restore it; muting cuts the startup cue too, and restoring sound does not replay it. There is no icon or indicator on the writing surface. The output follows the system volume. The editor never waits for audio and stays usable without an output device.

**Implementation decision:** CPAL opens one Core Audio stream off the UI thread, fed through a bounded single-producer/single-consumer queue so neither thread blocks. Keep the device's buffer settings. Tab (Ratchet, 11.025 kHz) and startup (Motor, 22.05 kHz) use filtered noise and detuned pulses at a reduced sample rate with a 4-bit quantized prediction residual for grit; `TAB_FAMILY` and `STARTUP_FAMILY` in `app/src/sound.rs` select them.

**Listen file:** `train-o-thought --render-sound typing.txt out.wav` renders the startup cue, then the typing and accepts at a repeatable cadence. In the UTF-8 script, LF is Return and U+0008 is Backspace. A literal Tab takes the rest of its line (or file) as the accepted text; that text and its terminating LF are not played as keystrokes.

## Not in this design

- Additional settings screens, sidebars, file browsers, tabs.
- Writing statistics, counters, progress bars.
- Themes, font pickers, light mode.

## Open questions

- **Geist Mono or Geist?** Geist Mono gives the terminal feel. Proportional Geist sets prose more evenly. This draft uses Geist Mono. One test page in each would settle it.
- **Line length:** 64 characters is a starting point. A typographer may prefer 60 to 72.
