# Train of Thought: Design

## Idea

A black box for writing. It feels like a terminal, made for prose. Swiss design guides every choice: one typeface, a strict grid, flush-left text, and nothing that is not the writing itself.

The main writing window shows your text, a suggestion and one dot. It shows no menus in the window, no toolbar, no title, no word count, no status line and no labels.

## Rules

1. **Only the text.** On the writing surface, everything visible is writing or a suggestion, apart from the inspection dot, explicitly opened tools, and the back arrow when editing a file opened from settings.
2. **One typeface.** Geist Mono, from the Geist family by Vercel (v1.9.2, SIL Open Font License). The app ships the font in `design/fonts/`. It never falls back to a system font.
3. **No accent colour.** Everything is black, white and grey. The caret is white.
4. **Black for writing.** White is reserved for context inspection, not a light theme.
5. **No ornament.** It uses no borders, shadows, gradients, blur, rounded panels or decorative icons inside the window.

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
- **Accepted text** turns into Ink at once. Tab suggestions and rewrites the writer accepts in the app are never marked. A write made through `tot` gets an agent seal.

## Context settings

Cmd+I or the 8 px dot opens the white settings view (see [settings sketch, variant C](design/sketches/settings.html)). The dot turns black and the inline ghost disappears. The draft, selection and undo history stay intact. Use Geist Mono 12/20 on white, in black and grey only.

A small ← goes back one level: sheet → draft, graph → sheet, and a settings-opened file → the page that opened it. It stays at the top left outside the scroll area and below the window controls, in the same regular 12/20 mono as the inline settings symbols. Black on white, Ink on black; no fill, border or label. Cmd+[ and Esc do the same, with the same short back cue when sound is on. Esc first dismisses a ghost or word menu, restores a rewrite, or cancels IME composition when those are active. The dot and Cmd+I still toggle between writing and settings; in a settings-opened file they return to its source page.

- **Downloads** is one box above the features. It shows the active checkpoint and a thin progress bar, then queued transfers (⋯). Stop an active transfer or cancel a queued one here. On first launch without any installed completion model, the app starts the recommended Gemma E2B once. Interrupted or cancelled downloads can be resumed; partial bytes are retained. Text never leaves the Mac.
- **Features** come first: Tab suggestions (⇥), Word choices (w%), and Rewrite selection (▒). Each card shows its gesture and a tiny black-editor example. A missing model shows a download size and a Get action, not a dead switch. Tab suggestions lists the completion choices; ● marks the one in use, ○ an installed alternative. Use selects it explicitly. Remove asks for Yes or Keep before deleting. Word choices and Surprise share the Gemma E2B artifact when available; no second transfer or independent removal for the shared file.
- **Your voice** lists writing samples with an on/off switch, token count, share line (5–100%), Open and Delete. A text written or changed through `tot` shows a small grey `A` in the sheet and graph. The write switches the text off without changing its share; the writer can turn it back on. Drag the line or use its arrow keys to change the share. New text, Open and Open prompt.md use the ordinary black editor. Returning saves the file and restores the previous settings page at its scroll position; closing settings restores the original draft. The editable live preview is not an inline offer and sends neither display nor acceptance feedback.
- **Fine-tune** has creativity and suggestion-length choices and the persistent grammar, typing sound and surprise switches, plus the warm/rough sound choice. **Let agents read my draft** is off by default. When on, the local CLI can read the last autosaved writing draft, but it can never edit that draft. When the word model is missing, Surprise offers Get instead of a switch. Wide windows put the cards in a row and voice and tuning side by side. Narrow windows stack them in one scrollable column.
- **Context budget** is below voice and fine-tuning. The 3 px bar fills by total / context window (at least 2 px when any token is used). Inside the fill, the draft share is grey. A dash means count unavailable. A quiet note calls out when voice outweighs draft.
- **Show as graph (advanced)** switches to the [original instrument](design/sketches/context-instrument.html), in the same white view. Texts wire into prompt.md, the model and its preview. Line weight follows share; off wires are dashed grey. Drag titles to place nodes; offsets and the graph preference are saved. The switch is at the top in graph mode and also returns to the sheet. Returning from the graph restores the sheet’s scroll position.

## App icon

The owner's pen sketch, traced, centered on a white rounded square inside the 824 px macOS icon field. `design/icon.svg` is the source. `design/render-icon.sh` (macOS, ImageMagick) rebuilds `design/AppIcon.icns`. `scripts/bundle-app.sh` builds `dist/Train of Thought.app` with its own engine.

### First launch

The black editor stays writable. Above the draft, at its left edge, a small muted dot and one 12 pt grey line say “Starting the local engine…” only until the engine can answer; then the line disappears and the context dot returns. A failure replaces progress with one line and a Retry button. No modal, percentage or installer output.

## Agent seal

- **In the draft:** a `tot` write places one generic `A` at the upper right of its last visible glyph, in Geist Mono 9 px, Ghost grey, like the probability index. The editor never shows which agent wrote it. The words stay Ink.
- **Review:** clicking `A` gives the remaining agent words Quiet ground and uses the same interlinear space as the word-choice list, below the containing paragraph. In Geist Mono 12/20 it shows `A · <command> · <time>` (the CLI command, such as `tot diffuse`, and local 24-hour time as `HH:MM`; prefix with `YYYY-MM-DD` for edits not made today) and `before: <old text>` with the old text struck through. ✓ keeps the current text and removes the seal. ↺ replaces the span with the original text as one undo step. Esc and clicking `A` again close the row without changing anything.
- **Absorb:** editing a word makes it the writer’s. The index follows the last remaining agent word and disappears after the last one is absorbed. Edits before a span move it with its text. Markdown never contains the index or review row.

## Word choice

- **Hover:** a word under the pointer gets a 1 px Ghost underline, 3 px below the baseline, exactly as wide as the word. No glow, no colour, no animation.
- **Click a word:** a compact, borderless row opens between visual lines, directly below the word’s line ([sketch C](design/sketches/choice-menu.html#v-c)). It starts beneath the word when it fits; otherwise it moves left and wraps within the measure. Following lines make room over about 160 ms, and move back when it closes. With Reduce Motion on, the gap opens and closes immediately. Esc, a click outside or typing dismisses the menu. Grammar marks and surprise numbers on other words follow the displaced text.
- **Each choice** uses Geist Mono 12/20. Its probability sits at its top right as a small index in Geist Mono 9 px, Ghost grey, like a footnote mark: `waiting¹⁶%`. Use whole percent from 1% up and `<1%` below, as in Surprise. It is data, not decoration.
- **Order:** the original word first (with an index if the engine returned a probability), then the alternatives from most to least likely.
- **Selected choice** in Ink, others in Ghost. Up and Down move the selection, and the word in the text changes live so you read it in its sentence. Enter or a click keeps it as one undo step. Esc puts the original back.
- **While waiting** for the first list (about 0.2 to 0.4 s), the underline stays and nothing else is drawn. If its checkpoint is missing, one small Ghost `↓` with the download size appears at the list anchor instead. Click it to download. `··· ×` means queued; `…` with a percent and `×` shows progress. Click either transfer status to cancel. When the download finishes, the list opens at the same word if the writer has not moved on. Failures restore the arrow; its hover help gives the reason.

## Diffusion

Selecting a sentence offers rewrites of it. Tab completion stays the default, and nothing about diffusion is visible without a selection.

- **Offer:** select at least three words (at most 300 characters) and let the selection settle for 0.35 s after releasing the mouse or changing the selection with the keyboard. A two-point Ghost-grey checkerboard underline ([variant 5, Grain fuse](design/sketches/rewrite-trigger.html)) starts as a short stub and burns left to right, then continues on the next visual line. The burn lasts **0.8 s**. One- and two-word selections keep normal selection and word choice, with no fuse.
- **Start:** click anywhere on the selection or press Tab, even during the settle delay, to start immediately. Otherwise the rewrite starts when the fuse reaches the end. This is the only automatic rewrite trigger; it previews but never saves a change without acceptance.
- **Cancel:** any other key (including Cmd+C), a selection change, a press outside the selection, or leaving the editor stops the fuse without starting that rewrite. A new qualifying selection gets its own settle delay. After Esc restores the original, the same selection neither lights a fuse nor starts with Tab until it changes. Grammar marks and surprise indices stay visible during the burn.
- **Dissolve:** once the engine accepts the request, the selected span turns into block characters (`░ ▒ ▓ █`) in Ghost grey, one per character, on the Quiet selection ground. The glyphs shimmer at 12 frames a second. This dissolve is the only frame the app invents.
- **Crystallize:** the span then shows the model's real intermediate denoising states. Each still-noisy token reads as a word of glyphs (a space, then about the original's characters per token less one); settled words appear in Ink, in the model's own order, often punctuation and joints first. The first rewrite previews inline in the sentence.
- **Alternatives:** up to three rewrites crystallize in Geist Mono 12/20 in the right margin, level with the span’s end ([sketch B](design/sketches/choice-menu.html#v-b)). A thin connector leaves the end of the span and runs below that line’s ink to the rail. If there isn’t 160 px of usable rail width, the same rows sit immediately below the paragraph and push the following text down. The selected row is Ink, the others Ghost; a thin bar shows a probability only when supplied. There are no other labels or numbers. A rewrite that repeats another or the original is dropped.
- **Keys:** Up and Down choose a rewrite and preview it inline. Enter keeps it as one undo step and leaves the caret after it; Enter before that rewrite has settled does nothing. Esc puts the original back, keeps the selection and does not start again for that selection. Clicking a row keeps it.
- **Leaving:** any other key leaves the mode first and then does what it always does, so typing replaces the selection, Cmd+C copies the original and Shift+arrows extend the selection. Moving the caret or the selection also leaves it.
- **Quiet:** while the rewrite is open, word hover, grammar marks and surprise indices hide, because their positions belong to the original text. If Dream is missing, starting a rewrite queues its download automatically. A small queued or progress control appears above the right edge of the selection's first line. On cancellation or failure it becomes a down arrow with its size (`↓ 4.7 GB`); click to resume. Installation starts the original rewrite only while the download control and selection still hold. Leaving the tool dismisses the control, not the transfer. If the engine is busy or diffusion is disabled, the fuse goes and nothing else appears.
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
- **Click a marked span:** the interlinear list opens below the span’s last visual line. First is Harper’s short non-selectable message in Ghost grey, 12 px, lowercase where possible (`missing article`). Below it are Harper’s fixes and the original as the last choice. Up/Down preview live, Enter applies that one fix as one undo step, Esc changes nothing.
- **Spelling:** Harper's spelling lints count too, but names and words from the enabled context samples are not flagged.
- Grammar marks and the Cmd+P surprise view can be on at the same time.

**Implementation decision:** Harper parses the full Markdown source off the UI thread. Marks are tied to the current text revision; the display hides only a mark whose span contains or borders the caret. A whole-line rule hid every mark in a one-paragraph draft. The spelling dictionary includes the full text of each enabled sample. With no enabled samples it uses Harper’s built-in words and names.

## Sound

Typing has a quiet, dry click with a short pitched tail, synthesized locally without samples. Letters and punctuation walk up or down a D major pentatonic scale; Space resolves to the nearest root, Return lands on the low root, and Backspace steps down more softly. Rough varies tuning, timbre and level on each strike; Warm varies level without detuning the short keys. Faster typing makes the voices shorter and quieter. Ordinary caret movement and editing shortcuts stay quiet. Tab plays a three-note acceptance cue whose last note lasts longer for a longer insertion. Typing through a suggestion plays only the ordinary key sounds. The first window frame plays one startup cue.

The fuse lights with a quiet texture in both palettes. A cancelled fuse fades into silence without a cue. When the span dissolves, the same voice swells into the dissolve burst and continuous texture without restarting. It thins and brightens as the fraction of masked tokens falls across all three alternatives, holds between model frames, and gives way to a landing cue when the final rows settle. Up and Down have opposite catches, Enter locks the rewrite in, and Esc releases the texture and plays a short restore cue. Leaving the mode cuts the texture without a restore cue.

Sound defaults to on and the palette defaults to Warm. In Fine-tune, the Typing sound row has a mute switch and adjacent `warm` / `rough` choices. Both settings are saved in `app.json`. A palette choice changes new strikes without cutting existing tails, and plays a short sample of the selected palette only when sound is on. Muting cuts all sound immediately and is itself silent. Unmuting plays the on cue, but does not replay startup. There is no icon or indicator on the writing surface. The output follows the system volume. The editor never waits for audio and stays usable without an output device.

**Implementation decision:** CPAL opens one Core Audio stream off the UI thread, fed through a bounded single-producer/single-consumer queue so neither thread blocks. Keep the device's buffer settings. Ratchet (11.025 kHz), Motor (22.05 kHz) and Relay (16 kHz) share filtered noise and detuned pulses at reduced sample rates with a 4-bit quantized prediction residual for grit. Interaction handlers use `Sound::play(Cue)`. Diffusion updates one sustained mixer voice through an atomic latest-state control, so fast denoising steps cannot stack voices or queue stale grains. Cancelling diffusion invalidates queued animation cues and releases the texture within 3 ms of the next audio buffer.

**Warm.** Synthesizes directly at the device rate in float, without sample hold or a quantizer. A smooth non-resonant two-pole low-pass uses half key-tracking and a brief downward cutoff sweep (landing opens instead). A peak-only tanh knee rounds the loudest parts. Notes use a 2–8 ms attack, exponential decay and a short fade to zero. Typing stays dry. Other cues use a dark small room (5% wet early reflections); startup and download completion add a quiet 75 ms echo and a detuned twin, the only detuned Warm cues. The techniques were inspired by the CoralFlower sound; no GPL code, tables or presets were copied.

| Cue | Warm technique |
| --- | --- |
| Glyph / Space / Return / Backspace | Felt sine with a decaying harmonic strike / sub drawbar / low root then a fifth / filtered, softer tick one degree down |
| Tab / startup | Upward three-note filtered saw strum / rising D3–A3–D4 organ (sine ratios 1, 0.5, 2, 3, 4, 1.5) |
| Fuse / dissolve / grain / land | Quiet pitched breath / closing filtered saw and breath noise / soft, pitched breath that thins and brightens as masks resolve / opening saw and a clean fifth |
| Rewrite Up / Down / Enter / Esc | Rising or falling tines / filtered pluck resolves to the root / two falling wooden taps |
| Word click / pick / keep | Felt tap / brighter tine / falling pair with a sub drawbar |
| Get/Download / Use / Remove | Low rising plucks / rising sub-drawbar pair / two descending muted pulse-and-triangle taps |
| Yes / Keep / Cancel/Stop | Three wooden taps / falling plucks / muted octave drop |
| Toggle on/off / text on/off | High or low sine tine / rising felt or falling muted pair |
| Creativity / length / share | Bright ascending tines / wider low drawbar pair / three short rising tines |
| Open prompt / open text / new text / dot open and close | Wooden octave rise / felt pair / rising pluck triple / opposite low drawbar runs |
| Back / download finished / error | Wooden downward glide / rising four-note ring bell strum / two low rounded pulse-and-triangle thuds |

**Rough.** The M-VAVE FM-1 firmware scene, especially [Felucca-Engines](https://github.com/hugelton/Felucca-Engines), inspired the phase bend, short register and stepped-volume voices. See the [MIT notice](app/Felucca-Engines-LICENSE). These voices feed the same quantized output path, not a separate synth. No GPL firmware code is used.

| Cue | Technique |
| --- | --- |
| Typing / Space / Return / Backspace | Existing pitched click and pentatonic walk |
| Tab / startup | Unchanged Ratchet three-tick clack / Motor long detuned buzz and knocks |
| Word click / word-menu pick / word keep | Detuned pulse pair: tap / brighter tap / falling latch |
| Fuse / dissolve / crystallize / landing | A quiet, low-rate grit lights the fuse. A detuned phase-distortion pair sweeps up into buzz on dissolve, and the texture thins and brightens as masks resolve. Landing uses an almost unbent low pair. |
| Rewrite Up / Down / Enter / Esc | Detuned pulse pairs: rising catch / falling catch / lock and low tail / two soft knocks |
| Get/Download / Use / Remove / Yes / Keep / Cancel/Stop | Detuned pulse pairs: rising triple / seating latch / low scrape / triple clamp / softer release / abrupt double stop |
| Switch on/off / download finished | Two-note rising/falling chip arpeggio / three-note rising chip arpeggio; 240 Hz stepped four-bit volume |
| Creativity / length / text on/off / share | Detuned pulse pairs: bright double / longer low double / separate rising and falling contacts / three short teeth |
| Open prompt / open text / new text / dot open and close | Detuned pulse pairs: low lift / lighter double / triple lift / opposite three-knock runs |
| Back / error | Short repeating shift-register metal burst / two bursts of sine wavefolding with the same register as a metal layer |

**Listen files:** `train-o-thought --render-cues cues.wav cues.txt` renders each cue Rough first, then Warm, including keys, startup and Tab, and ends with a stitched diffusion example in each palette. The text index gives the start time and palette of each cue. `train-o-thought --render-sound typing.txt out.wav` renders the Warm startup cue, then the typing and accepts at a repeatable cadence. In the UTF-8 script, LF is Return and U+0008 is Backspace. A literal Tab takes the rest of its line (or file) as the accepted text; that text and its terminating LF are not played as keystrokes.

## Not in this design

- Additional settings screens, sidebars, file browsers, tabs.
- Writing statistics, counters, progress bars.
- Themes, font pickers, light mode.

## Open questions

- **Geist Mono or Geist?** Geist Mono gives the terminal feel. Proportional Geist sets prose more evenly. This draft uses Geist Mono. One test page in each would settle it.
- **Line length:** 64 characters is a starting point. A typographer may prefer 60 to 72.
