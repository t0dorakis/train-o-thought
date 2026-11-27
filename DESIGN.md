# Train of Thought: Design

Status: draft v1.

## Idea

A black box for writing. It feels like a terminal, made for prose. Swiss design guides every choice: one typeface, a strict grid, flush-left text, and nothing that is not the writing itself.

The window shows only two things: your text and a suggestion. It shows no menus in the window, no toolbar, no title, no word count, no status line and no labels.

## Rules

1. **Only the text.** The app draws no text of its own. Everything visible is writing or a suggestion. Feedback uses form and colour, never words.
2. **One typeface.** Geist Mono, from the Geist family by Vercel (v1.9.2, SIL Open Font License). The app ships the font in `design/fonts/`. It never falls back to a system font.
3. **One accent.** Swiss red marks the caret and nothing else.
4. **Dark only.** The app has no light mode.
5. **No ornament.** It uses no borders, shadows, gradients, blur, rounded panels or icons inside the window.

## Colour

| Role | Value | Use |
|---|---|---|
| Ground | `#000000` | Window background, edge to edge |
| Ink | `#E6E6E6` | Your text. It is not pure white, so glare stays low on black. |
| Ghost | `#5C5C5C` | Suggested text after the caret |
| Quiet | `#2A2A2A` | Selection background |
| Signal | `#FF3B1F` | Caret only |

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

- **Caret:** a red bar, 2 px wide and the full line height. It blinks slowly (1 s period) while idle and stays solid while you type.
- **Fast suggestion:** grey Ghost text continues directly after the caret on the same line, in the same face and size. It appears with no animation. Tab accepts it. Esc or any other key clears it.
- **Slow suggestion (Cmd+Enter):** while the model thinks, the caret turns from a bar into a red block (one character wide) and breathes slowly. When the suggestion arrives, it appears as Ghost text and the caret returns to a bar.
- **Accepted text** turns into Ink at once. Nothing marks which words came from a model.

## App icon

A black macOS squircle holds a single white pen line. The line starts calm on the left, tangles into a run of uneven loops, then runs out straight to the right and ends in the red caret. This is the train of thought: messy in the middle, clear at the end. Draft: `design/icon.svg`.

## Not in this design

- Settings screens, sidebars, file browsers, tabs.
- Statistics, counters, progress bars.
- Themes, font pickers, light mode.

## Open questions

- **Geist Mono or Geist?** Geist Mono gives the terminal feel. Proportional Geist sets prose more evenly. This draft uses Geist Mono. One test page in each would settle it.
- **Line length:** 64 characters is a starting point. A typographer may prefer 60 to 72.
