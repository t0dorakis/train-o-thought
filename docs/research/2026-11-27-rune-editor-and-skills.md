---
title: Building Handschrift's editor on Rune, and which agent skills to adopt
created: 2026-11-27
updated: 2026-11-27
status: draft
mode: deep
source-count: 41
---

# Building Handschrift's editor on Rune, and which agent skills to adopt

## Executive Summary

Rune can carry Handschrift's editor today, but it has no ghost-text feature. A search of the Rune source for "ghost" and "suggestion" finds only a button style and spellcheck menus [8][15][38]. Both Rune repos have no inline-completion code: OpenCode (Rune) only uses a placeholder and a popover list in its composer [26][28]. The best path is an overlay. Rune reports the caret rectangle of the focused field with Cx::caret [12]. A grey static text element placed at that point can use text_indent so its first line starts at the caret and later lines wrap at the left margin [16]. Tab and Esc arrive first in the field's on_input_key hook, before focus navigation and before the editor [2]. Latest<T> runs the HTTP call off the UI thread, with debounce and latest-wins [2][34].

The Rune pin is simple: one rev of dev on the rune line plus eight patch lines, all at the same rev [1][2]. The scaffold is rune new. Headless verification is first class: --snap, --tree and --script replay typing and keys without a window [2]. The cost is maturity. Rune is about two months old, pre-release, takes no pull requests, and critics advise against production use this quarter [29][30]. Open issues show real gaps for editors: no hidden ranges, no replacement text, no block widgets, no blinking caret [21][22][23][24]. A prior Markdown notes app (Nokto) already hit these gaps [21][22].

For skills, the Rune repo ships none: only AGENTS.md, with CLAUDE.md pointing at it [3][4]. The opencode-rune repo ships one skill, rune-ui, which is specific to OpenCode chat replies and should not be copied [27]. Handschrift should write its own short AGENTS.md that carries the Rune pin rules, the headless commands and Rune's state-machine and performance rules. From the owner's skills, copy only create-verification-skill, diagnosing-bugs, prototype, agents-md, writing-for-agents and handoff. Leave every Helix, FunkePublishing, AWS, Jira and TypeScript skill behind.

## Introduction

**Question.** How do we build Handschrift's editor on Rune (github.com/anomalyco/rune), and which agent skills or instruction files should the Handschrift repo adopt?

**Scope.** Part A covers the Rune dependency, the app skeleton, multi-line editing, inline ghost text after the caret, Tab and Esc handling, async work, file open and save, headless verification, known gaps, and a concrete architecture with code. Part B lists every agent instruction or skill file in the Rune and opencode-rune repos and in the owner's writing-reimagined repo, and recommends what to vendor.

**Method.** I read the Rune repo at branch dev (head 048528d, 2026-11-27 05:53 UTC [20]) and the opencode-rune repo at branch dev through the GitHub API, because the shallow git clone stalled over HTTP. I read the files themselves, not summaries: the root README, the 367 KB crate README, AGENTS.md, the examples, the rune-edit and rune-kit sources, the changelog fragments and the open issues. I cross-checked UX claims against Cotypist's site and an open-source clone, and checked server and HTTP-client facts in current docs. I did not build anything and did not run a model.

**Assumptions.** Handschrift is one macOS window on Apple silicon. The text is Markdown. A local model server on loopback supplies completions; its choice is a separate research page. The target is a first suggested word in about 300 ms [PRODUCT.md, ARCHITECTURE.md in the Handschrift repo].

**Evidence rule.** Anything marked "unverified" is my reading or a design sketch, not something I compiled. All code below is a sketch. Signatures I confirmed in source are named with their source.

## Finding 1 — Depend on Rune by pinning one dev rev and copying its patch block

Rune says it is pre-release and tells apps to pin a rev of dev; dev is fast-forward only and never rewritten, so a pinned rev stays fetchable [1][3]. The dependency is one git line plus patches for eight crates, because Cargo does not inherit [patch.crates-io] from a dependency [1][2]. Every line must use the same URL and the same rev, or Cargo sees two sources and ships two copies of Rune with mismatched types [2].

```toml
# Cargo.toml (workspace root of Handschrift)
[dependencies]
rune = { git = "https://github.com/anomalyco/rune", rev = "048528dc35f0a7499887f334330fd9704cdd8e51", features = ["tooling", "native-file-dialog"] }
# rune-kit is optional: TextArea, Markdown, syntax highlighting.
# rune-kit = { git = "https://github.com/anomalyco/rune", rev = "048528d...", features = ["markdown"] }

[patch.crates-io]
winit = { git = "https://github.com/anomalyco/rune", rev = "048528d..." }
sctk-adwaita = { git = "https://github.com/anomalyco/rune", rev = "048528d..." }
parley_engine = { git = "https://github.com/anomalyco/rune", rev = "048528d..." }
wgpu-hal = { git = "https://github.com/anomalyco/rune", rev = "048528d..." }
naga = { git = "https://github.com/anomalyco/rune", rev = "048528d..." }
accesskit_windows = { git = "https://github.com/anomalyco/rune", rev = "048528d..." }
accesskit_macos = { git = "https://github.com/anomalyco/rune", rev = "048528d..." }
accesskit_atspi_common = { git = "https://github.com/anomalyco/rune", rev = "048528d..." }
```

Facts to know when you do it:

- **Take the full 40-character rev, then confirm the patch list at that rev.** The README says to read Rune's root Cargo.toml at the new rev and match its [patch.crates-io] list; Rune's own manifest points the same crates at vendor/ paths [1][2][20]. The macOS-relevant ones are winit, parley_engine, wgpu-hal, naga and accesskit_macos; the Windows, Linux and Wayland entries are still required because Cargo resolves all targets. Without accesskit_macos, VoiceOver does not recognise Rune's headings [2].
- **The tooling feature is needed in release builds.** Debug builds always take --snap, --tree and --script. A release build parses none of Rune's flags without the tooling feature [2]. For a personal app, enable it always; the cost is small.
- **The native-file-dialog feature** enables FileDialogs::native() and the Tx::open_file and Tx::save_file helpers [2].
- **Toolchain.** Rune pins Rust 1.99.1 in its own rust-toolchain.toml [20]. The latest stable Rust on 2026-11-27 is 1.100.0, released 12 November [37]. A dependency's toolchain file does not apply to us, so use stable 1.100 and fall back to 1.99.1 if a build breaks. This is unverified until the first cargo check.
- **Scaffold.** cargo install --git https://github.com/anomalyco/rune --rev <rev> rune-cli, then rune new handschrift, creates a working app with the pin, the patches, a hot feature, rune.toml and a headless spring test [19]. rune check verifies URL, rev, patch list and Cargo.lock alignment; rune doctor checks the toolchain; rune dev runs a watch-and-restart loop, or live function patching if the Dioxus CLI dx 0.7.10 is installed on macOS [19]. For a six-hour day, take the scaffold, then delete its spring test (the owner prefers end-to-end checks).
- **Bumping.** Rune's README gives a four-step bump procedure and ships scripts/check_rune_pins.py to check it offline. Copy that script into Handschrift if you plan to bump [2].
- **Change cadence.** The dev branch moves fast: 1,602 changelog fragments sit in changelog/unreleased and the newest is dated 2026-11-27 [20]. Pin, and bump on purpose. Do not float.
- **License.** MIT [1].

## Finding 2 — The app skeleton is AppSpec, a view function and plain state

A Rune app is one State struct, one view function that returns an El tree, and rune::run with an AppSpec. The hello example is the smallest app: a Default state, a view built from col(), el() and text(), handlers that take &mut State, and rune::run(AppSpec { scenes, ..AppSpec::new("Hello", (320.0, 200.0), State::default, view) }) [5]. The todo example adds keyed rows, scrolling and springs [6]. State never lives in widgets. The view is a pure function of State and reruns when handlers change state [2][5].

The pieces Handschrift needs are all documented in the crate README [2]:

- **AppSpec::new(title, size, init, view)** fills every other field with defaults; literals end with ..AppSpec::new(..) [2].
- **setup and poll.** setup is Option<fn(&mut S, Waker)> and poll is Option<fn(&mut S, f64, &mut Tx) -> bool> (signatures confirmed in the Latest doc test [34]). setup runs once and receives a Waker for background threads. poll runs at the start of a frame and after handlers; it returns true only when visible state changed, and an idle window draws nothing [2][3].
- **on_ready** runs once after the first frame; start slow work (model warm-up, indexing) there, not in init [2][3].
- **extra_args()** reads the app's own command-line flags; it is how a headless run can choose a file or a fake model [2].
- **Window size.** The first frame draws during window creation on macOS, so keep init and view cheap [2].
- **Fonts.** AppSpec::fonts embeds faces and AppSpec::families = (ui, mono) names them [2]. For a writing app, embed one good text face so --snap images look the same on every machine; RUNE_SYSTEM_FONTS=off makes text metrics identical across hosts [2].

OpenCode (Rune) shows the production shape. It is a layered workspace: plugins, features, crates, apps. The composer is a text_input with a chain of builders: key, padding, placeholder, caret colours, on_edit, on_input_change, on_input_key, on_input_paste, on_submit [25][26]. It models popovers and lists as an explicit state machine with a step(state, event) -> effects function [28]. Rune's own AGENTS.md demands the same style: one enum State per mode and a pure step function that returns effects [3]. For Handschrift this means a small Suggestion state machine (Idle, Waiting, Showing) instead of three booleans. Nokto, a Markdown notes app built on Rune, appears in the issue tracker as the closest prior art; its author wrote down the gaps they hit [21][22].

**Minimal module layout.** Keep it flat. The blast radius is small and the repo is personal:

```text
handschrift/
  Cargo.toml            # rune pin + patches
  src/main.rs           # rune::run, AppSpec, flags
  src/state.rs          # State, Doc, Suggestion machine
  src/view.rs           # window layout, editor, ghost overlay
  src/complete.rs       # HTTP client, prompt build, cancel token
  src/files.rs          # open, save, autosave
  src/markdown.rs       # byte-range Spans for the editor
  scripts/*.json        # headless --script scenarios
```

## Finding 3 — Multi-line editing is solved: a plain TextEdit inside text_input

The editing model lives in rune-edit and is re-exported by rune. TextEdit holds the text, anchor and focus, undo history and an optional rich-text model [2][9]. text_input(&edit, TextStyle) builds a multi-line, wrapping field by default; call .nowrap() for an unwrapped field [2][8]. The README documents these behaviours [2]:

- **Undo and redo** with Cmd-Z and Cmd-Shift-Z; consecutive typing is one undo group; history keeps at most 128 edits or 1 MiB.
- **IME**, spellcheck (NSSpellChecker on macOS), selection, word and line motion, clipboard, drag and drop, context menu.
- **Return.** In a multi-line field plain Return calls on_submit, or the default button if none is set. A document editor attaches .on_submit(|s, _| s.edit.insert("\n")) so Return breaks paragraphs [8]. The long_note benchmark does the same [13].
- **Large notes.** Rune ships a long_note example that measures one multi-line field holding a Markdown note of 5, 50 and 200 KB: typing at start, middle and end, Return, undo, paste, scroll, memory [13]. That is the right smoke test for "can it hold my essays". I did not run it.
- **Plain versus rich.** TextEdit::new(text) is plain. .rich() turns on marks (bold, italic, code, links), blocks (bullets, quotes, code) and soft breaks stored beside the text, with HTML in and out [2]. For Markdown files, stay plain. The Markdown source is the model, so files round-trip byte for byte.
- **Markdown styling without changing the text.** .spans(Vec<Span>) paints per-frame decorations over the editor. Span carries start and end byte offsets plus weight, italic, colour, background and underline, and the offsets are relative to edit.text and shift automatically across an active IME preedit [2][10]. .line_fill(..) adds full-width line backgrounds and left bars, which the README names for fenced code blocks and block quotes in plain-text editors [2]. rune_kit::syntax::highlight with SyntaxTheme::from_kit gives code highlighting [2][14]. One caution: spans are not rebased after edits, so the view must recompute them from the current text on every rebuild [23]. Rune cannot hide Markdown syntax characters yet (issue 127, open), so ship source-mode Markdown with styled markers [21].
- **Kit wrappers.** rune_kit::TextArea wraps the field with placeholder, rows, auto_grow, max_height, scroll bar, read_only and spellcheck options [14]. For a writing surface, the bare text_input is simpler and lets you set margins and a reading width yourself.
- **Caret.** The default caret colour is white; set .caret(color, selection_colour) on light themes (issue 1038 closed, API exists) [26]. The caret does not blink (issue 669, open) [24]. Do not fake blinking; a steady caret also keeps the ghost position stable.

**Editor field, sketch** (unverified, assembled from signatures in [8][26]):

```rust
const BODY: TextStyle = TextStyle::new(18.0, 400.0); // one style shared with the ghost layer

fn editor(s: &State, t: &Theme) -> El {
    text_input(&s.doc.edit, BODY)
        .key("editor")
        .w_full()
        .color(t.text)
        .caret(t.text, t.selection)
        .spellcheck(true)
        .spans(markdown::spans(&s.doc.edit.text, t))
        .on_edit(|s: &mut State| &mut s.doc.edit)
        .on_submit(|s: &mut State, _| s.doc.edit.insert("\n"))
        .on_input_change(State::on_change)   // drop ghost, schedule a request
        .on_input_selection(State::on_move)  // caret moved: drop ghost
        .on_input_key(State::on_key)         // Tab, Esc
}
```
