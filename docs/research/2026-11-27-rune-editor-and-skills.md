---
title: Building Handschrift's editor on Rune, and which agent skills to adopt
created: 2026-11-27
updated: 2026-11-27
status: draft
mode: deep
source-count: 42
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

## Finding 4 — Ghost text has no built-in hook, so draw it as an overlay at the caret

**What Rune lacks.** I searched the Rune and opencode-rune sources for "ghost", "suggestion" and "completion". The only hits are a ghost button style in rune-kit, spellcheck suggestion menus and a popover list in the OpenCode composer [15][26][28][38]. The composer uses .placeholder(text, colour), which draws only while the field is empty, so it cannot show text after typed content [26]. Rune's README lists no inline completion feature [2].

**Options I checked, and why most fail.**

| Option | Verdict | Reason |
| --- | --- | --- |
| Overlay text at the caret from Cx::caret | **Use this** | Documented, works on a plain field, no change to the model [12][16] |
| Put the ghost into edit.text with a grey span | Reject | The text enters undo history, copy, selection and accessibility. Spans are not rebased across edits [2][23] |
| Use the IME preedit as the ghost | Reject | TextEdit exposes preedit() as a getter only. The composition state is private to rune-edit [9] |
| Inline boxes inside the field | Reject | El::inline reserves slots in static wrapped text. In text fields inline boxes only serve pill chips, and the tracker asks for more [2][18][22] |
| Replacement text or concealed ranges | Not yet | Open issues 1080 and 127 ask for them [21][23] |

**The overlay recipe.**

1. Key the editor ("editor"). Cx::caret(key) returns the focused field's caret line as [x, y, w, h] in window points, after scrolling. A view that reads it reruns when the caret moves [12].
2. Add a sibling el at the window root, positioned absolute, holding a text() element in the same TextStyle as the editor, in a muted colour. Absolute placement is the pattern the hello example uses for its knob [5].
3. Make the first line start at the caret. El::text_indent(points) adds a first-line indent, works on wrapped text and is documented to work with text_input [16]. Place the ghost box at the editor's content left edge, at y equal to the caret y, with the content width, and set text_indent(caret_x minus content_left). The ghost then flows like real text: first line from the caret, later lines from the left margin. TabType, an open-source Cotypist clone, draws wrapped ghost text from the visual line start in the same way [32].
4. Hide the ghost when the caret is not at the end of its line, when the caret is outside the editor's visible rect, or when the editor is not focused. This mirrors Cotypist-style clones, which expose a mid-line toggle and suppress suggestions in other cases [32]. It also avoids the ghost covering real text below it.
5. Clear the ghost at once on any change. on_input_change runs in the same turn before the view rebuilds, so no stale frame draws [8]. The caret rect lands the frame after an edit [12], which is why a ghost that arrives 100 ms or more later is positioned correctly.

**Risks.** (a) Cx::caret needs a focused field and returns None when unfocused or composing, so the ghost should disappear during IME composition [2][12]. (b) A leading space in the ghost and tab-stop behaviour are unverified. Test with --snap. (c) A ghost that wraps lies on top of the text below it; accept this at the end of a document or paragraph. (d) The hook is brittle if Rune changes the caret rect API. Pin the rev, and file an upstream issue asking for a ghost-text span. The maintainers say agents handle issues fast and do not take pull requests [1][3].

**Sketch** (unverified):

```rust
fn ghost_layer(s: &State, cx: &mut Cx<State>, t: &Theme) -> Option<El> {
    let Suggestion::Showing { text, .. } = &s.suggestion else { return None };
    let [cx_, cy, _, _] = cx.caret("editor")?;      // window points
    let box_ = cx.layout("editor")?;                // rect of the editor (signature unverified)
    let (left, width) = (box_[0] + PAD, box_[2] - 2.0 * PAD);
    if cy < box_[1] || cy > box_[1] + box_[3] { return None; }   // scrolled out
    Some(text(text.clone()).key("ghost").font(BODY).color(t.text.alpha(0.38))
        .w(width).absolute(left, cy)
        .text_indent(cx_ - left))
}
```

## Finding 5 — Tab and Esc are caught by the field's on_input_key before anything else

Rune documents the key order. The focused field's on_input_key is step 6. Focus navigation (Tab moves focus, Escape closes a modal) is step 7. The field's own editor is step 8 [2]. A handler returns true to consume the key [8]. So Tab and Esc can be taken before focus movement or the editor sees them. Key::Tab and Key::Escape exist in the Key enum, and KeyEvent carries the key and modifiers [11]. Plain typed characters arrive as Key::Text [2][11].

Behaviour to implement, following Cotypist's contract: Tab accepts the next word and repeated Tab takes more; typing continues and the suggestion adapts; Esc dismisses [31][32]. In Handschrift, per PRODUCT.md, Tab takes the next word, and a longer suggestion comes from a separate key later.

```rust
impl State {
    fn on_key(&mut self, k: &KeyEvent, tx: &mut Tx) -> bool {
        let Suggestion::Showing { text, .. } = &mut self.suggestion else { return false };
        match (&k.key, k.mods == Mods::default()) {
            (Key::Tab, true) => {
                let (word, rest) = split_first_word(text);   // keeps leading space with the word
                self.doc.edit.insert(&word);                 // real edit, one undo step
                self.suggestion = if rest.is_empty() { Suggestion::Idle }
                                  else { Suggestion::showing(rest) };
                true
            }
            (Key::Escape, true) => { self.suggestion = Suggestion::Idle; true }
            _ => false,                                      // typing, arrows: field handles them
        }
    }
}
```

Notes. A handler that changes the field's text also scrolls the caret into view after commit [17]. With no suggestion showing, return false: Tab then falls through to focus movement, which is harmless in a one-field window. Modified Tab (Shift-Tab, Option-Tab) passes through, as TabType also sends Option plus accept as a plain key [32]. Typing the first letter of the ghost can shrink it instead of requesting again; that is a design choice that saves model calls.

## Finding 6 — Async completion uses Latest<T>, a debounce, and a cancel flag

Rune's own guidance: never block the window; debug builds warn when a handler or poll waits more than 8 ms [2]. Latest<T> is built for this. request(input, work) runs the closure on one of at most four shared workers; a newer request supersedes older ones; the answer lands in poll via take(), and the waker fires once per answer [2][34]. .debounce(Duration) waits for a quiet period before the work starts [34]. The doc test shows the exact wiring: Latest::default().debounce(..) in init, set_waker in setup, request in on_input_change, take in poll returning true only when an answer landed [34].

**Limits to design around.**

- A request already running cannot be aborted; its answer is dropped [2][34]. Pass an Arc<AtomicU64> generation into the closure and stop reading the response when it is stale. Closing the connection stops generation on llama.cpp-style servers (my inference, unverified).
- Debounce eats the latency budget. With a 300 ms target, use 40 to 80 ms, or skip it and rely on the cancel flag.
- Latest delivers one answer, not a stream. For 3 to 15 words, set a small n_predict or max_tokens and a stop on newline, and show the whole answer. For first-word display before the rest arrives, bypass Latest: let a thread write partial text into an Arc<Mutex<String>> and call the waker; poll reads it (unverified that Waker is cloneable; the README says setup receives it for background threads [2]).
- Timers are events. Rune's rule is to store a due time in state and use tx.wake_after(Duration) to schedule a poll [2][3].

**HTTP client.** ureq 3.5.2 is blocking, has Agent config with timeout_global, timeout_recv_body and timeout_per_read, and Body::as_reader() gives a std::io::Read for incremental streaming [35]. It suits worker threads. Use a keep-alive Agent held in State.

**Server contract.** llama.cpp's server offers /v1/completions (OpenAI style) and /completion with stream (server-sent events), n_predict, stop and cache_prompt, which defaults to true and reuses the KV cache so only the differing suffix is processed [33]. Raw completion, not chat, matches the prefix-cached "style sample plus document" prompt in ARCHITECTURE.md [40]. A caution for MLX users: mlx-lm issue 1802 reports that with stream true, mlx_lm.server read existing prompt-cache entries but did not store new ones (version 0.31.3, open, one commenter could not reproduce it); the reporter's workaround was one identical non-streamed request first [34b]. Treat as a single-source warning and test cache hits on the real setup. The model agent's pages decide the runtime.

**Sketch** (unverified):

```rust
struct State {
    doc: Doc,
    suggestion: Suggestion,
    pending: Latest<Option<String>>,       // answer: the suggestion text
    gen: Arc<AtomicU64>,                   // bump on every edit: stale requests stop reading
    agent: ureq::Agent,
}
enum Suggestion { Idle, Showing { text: String, at: usize } }   // at = caret byte it belongs to

fn on_change(s: &mut State, _tx: &mut Tx) {
    s.suggestion = Suggestion::Idle;
    let g = s.gen.fetch_add(1, Ordering::SeqCst) + 1;
    let (gen, agent) = (s.gen.clone(), s.agent.clone());
    let prompt = prompt::build(&s.doc.edit.text, s.doc.edit.range().0);
    s.pending.request_opt((prompt, g), move |(p, g)| complete(&agent, &gen, g, &p));
}
fn poll(s: &mut State, _t: f64, tx: &mut Tx) -> bool {
    let Some(Some(text)) = s.pending.take() else { return false };
    if s.doc.edit.range().0 != s.doc.edit.text.len() { return false }   // end-of-text rule
    s.suggestion = Suggestion::Showing { text, at: s.doc.edit.range().0 };
    tx.instant();
    true
}
```

## Finding 7 — File open and save are handler helpers; keep disk work off the frame loop

Rune provides tx.open_file(options, |state, result, tx| ..), tx.save_file and tx.open_folder with FileDialogOptions (title, directory, suggested name, .filter("Markdown", &["md"])). The dialog shows as a sheet once the handler's frame is done, and the callback runs later with Ok(Some(path)), Ok(None) for cancel, or an error. It needs the native-file-dialog feature; only one dialog at a time [2]. The rfd crate underneath supports macOS single and multiple files, folders and save, and needs a winit-style windowed app for true async [36]. Never block the main thread with pollster for a dialog [2].

Other pieces for a document app, all from the launcher example row and the README [2][7]:

- Open from the command line with AppSpec::extra_args(); open from Finder with App::on_open_files [2].
- MacWindowOptions with a represented-file proxy icon, Tx::set_represented_file and Tx::set_document_edited, and App::on_close_request and on_quit_request returning CloseResponse or QuitResponse for an unsaved-changes dialog [7].
- rune-core carries small primitives for dirs and prefs (names only in the layering note; API unverified) [3].

Rune's performance rule forbids reading, writing, syncing or renaming files on the UI thread during frames, input or animation [3]. My reading for a personal app: reading a small Markdown file inside the open callback is fine, because no frame is animating then; autosave should write to a temp file and rename on a worker thread, triggered by a tx.wake_after debounce of about 1 s. That judgement is not from Rune's docs.

## Finding 8 — Headless verification gives real end-to-end checks without a window

Every Rune app takes these flags in debug, or in release with tooling [2]:

- --snap out.png [--scene name] [--at t] [--size WxH] [--scale 2] [--theme dark|light] renders a PNG.
- --tree tree.json dumps every keyed element with rect, text, text colour and resolved text style, focus and more.
- --script file.json [--frames N] [--out dir] [--video out.mp4] replays timestamped events (tap, key, type, paste, drag, wheel, file-dialog answers) on a fixed virtual clock. Key events look like {"type":"key","name":"Enter"}; typing is {"type":"type","text":"hi"}.
- --trace run.jsonl records motion; --settle lets layout callbacks settle before capture [2].
- Rune's own docs suggest the agent loop: build, render PNG, read the tree, fix [1].
- Tests can also drive App::new(spec).headless_runtime(size, env) with rt.key, rt.frame, rt.elements() [2].

**Caveats.** Headless runs skip on_ready unless --realtime is passed [2]. System fonts differ per OS, so embed the font or set RUNE_SYSTEM_FONTS=off for repeatable pixels [2]. A real model is slow and nondeterministic on a virtual clock, so add an app flag, for example --fake-suggest " and then it rained", read through extra_args, that makes the suggestion synchronous. That yields a deterministic scenario (my design):

```json
{"events": [
  {"t": 0.1, "type": "type", "text": "It was a long day"},
  {"t": 0.3, "type": "mark", "name": "ghost-visible"},
  {"t": 0.5, "type": "key", "name": "Tab"}
]}
```

Run it twice: --script ghost.json --snap ghost-before.png --at mark:ghost-visible, and --snap ghost-after.png --at 0.8, then --tree and assert that the element keyed "ghost" exists in the first tree with its x close to the caret, and that the editor's text contains the accepted word in the second. That is the repeatable artifact the owner's testing rules ask for. The key name "Tab" is unverified; check with --tree after the first run.

## Finding 9 — Known gaps and the maturity risk

**Project state.** Rune began in October 2026 and is pre-release [1][2]. Commentators noted: the README is written for agents and is hard for humans, no live demo, no pull requests, advice to use egui, Iced, Tauri or Qt for production this quarter [29]. Another report names Hex, Anomaly's voice dictation app, as the production user, and calls OpenCode Desktop the planned flagship [30]. The opencode-rune repo shows a large real app on it, with the official desktop client as behaviour reference [25]. Both repos change daily.

**Editor gaps from the tracker** (all open on 2026-11-27) [21][22][23][24]:

- 127: cannot hide a byte range (concealed Markdown syntax). Workaround: spans with tiny size and transparent colour, which breaks caret and screen reading.
- 967: no block widgets (images, tables) in a field.
- 1080: no replacement text for a range; no byte-order drawing.
- 669: no caret blink.
- 2480 and 2514: pills cannot hold images or custom padding. Irrelevant to Handschrift.
- Web and Windows issues are out of scope for a Mac-only app.

**Fit for Handschrift.** A calm plain Markdown editor with ghost text needs none of the missing features. The risks are time and APIs I could not compile today: Cx::layout's exact signature, text_indent inside a long absolute overlay, key name strings, Waker cloning. Budget 1 hour for a ghost-text spike with a fake suggestion before wiring a model. If it fails, the fallback is a ghost line drawn below the caret line (single line, no wrap), or a small popup at Cx::caret like the OpenCode composer's lists [26].

## Finding 10 — Skills and instruction files: what exists

**Rune repo (anomalyco/rune, dev).** No skills directory and no .claude, .agents or .cursor folder. The tree has AGENTS.md and a CLAUDE.md that contains only "@AGENTS.md" [3][4]. AGENTS.md (about 15 KB) covers: crate layout and layering; commands (cargo test -p rune ..., scripts/check-local.sh, aliases); change rules (dev is fast-forward only, changelog fragment per change, 800-line file cap, folder shape, tests in sibling files, apps build some types as literals so add builder methods); an explicit state machine rule (one enum State, one step(state, event) -> effects, timers are events); performance rules (slow work in on_ready, poll true only when visible state changed, bounded caches, no file I/O in the frame loop, perf profile for numbers); and a public-repo hygiene list [3]. The README tells users to hand the agent examples/hello, the examples index and the crate README [1]. There is also scripts/check-reference-instructions.sh, a repo-internal check [20].

**opencode-rune repo (anomalyco/opencode-rune, dev).** AGENTS.md (about 9 KB), CLAUDE.md (a one-line pointer), and one skill: skills/rune-ui/SKILL.md [25][27]. AGENTS.md describes the tiers (Luau plugins, feature crates, shared crates, apps), the guardrail scripts, a ban on all automated tests in that repo, an "official app is the behaviour reference" rule, and the same explicit-state-machine rule [25]. The skill teaches OpenCode (Rune) replies to write a ui code fence of a small outline grammar (row, col, box, screen, phone, item, kv, say, button, field, chips) that renders as native UI inside chat, validated by opencode-desktop --check-ui [27]. A plugins/rune-ui Luau plugin backs it [27]. No other skills exist.

## Finding 11 — What to vendor into Handschrift, and what to copy from the owner's skills

**From Rune and opencode-rune: write, do not copy.**

- **Handschrift AGENTS.md (new, 40 lines), plus CLAUDE.md containing "@AGENTS.md"**, the pattern both Rune repos use [3][4][25]. Put in it: the pinned rev and the rule "all nine Rune lines move together"; where Rune's docs live (the git checkout under CARGO_HOME at the pinned rev, README at crates/rune/README.md, start at examples/hello); the headless commands (--snap, --tree, --script) and the fake-suggest flag; Rune's state-machine rule and its three performance rules (on_ready for slow work, poll true only on change, no file I/O in frames) [3]. Why: Rune's README itself says agents should start from those files, and the 367 KB crate README is too large to load; a grep-first instruction costs little [1][2].
- **Do not copy** Rune's file-size, folder-shape, changelog-fragment, vendor-patch and public-repo-hygiene rules: they serve Rune's maintainers [3].
- **Do not copy** opencode-rune's "no tests" rule. It conflicts with the owner's end-to-end preference, and Rune's headless tooling gives E2E checks for free [25][2].
- **Do not copy** skills/rune-ui/SKILL.md or the Luau plugin: they are about rendering outlines in OpenCode chat [27].
- **Optional**: copy scripts/check_rune_pins.py into scripts/ when you first bump the rev [2].

**From the owner's writing-reimagined skills** (frontmatter read for all 70; I checked the candidates for Helix, Funke, wiki and bun references with grep) [39]:

| Skill | Path | Verdict | Why |
| --- | --- | --- | --- |
| create-verification-skill | .claude/skills/create-verification-skill | **Copy** | Generates a project-local skill that drives the real app and captures evidence. It is the right tool to turn the --snap, --tree, --script loop into a verify-handschrift skill. No Helix references. |
| diagnosing-bugs | .claude/skills/diagnosing-bugs | **Copy** | Feedback-loop-first debugging for hard bugs and slow paths; latency tuning will need it. It has helper scripts and no Helix references. |
| prototype | .claude/skills/prototype | **Copy** | Throwaway prototypes for design questions; fits the ghost-text and prompt experiments. One mention of bun in a dev command, edit it. |
| agents-md | .claude/skills/agents-md | **Copy** | 2.7 KB, how to keep always-loaded instructions short; matches the AGENTS.md plan. |
| writing-for-agents | .claude/skills/writing-for-agents | Copy (optional) | 11 KB guide for writing skills and instructions; copy only if you will write several skills. |
| handoff | .claude/skills/handoff | Copy (optional) | 1 KB; useful for hand-over between agent sessions in a long day. |
| deep-research | .claude/skills/deep-research | Already used | Needs a research folder only; produces pages like this one. |
| grilling, codebase-design | .claude/skills/... | Skip for now | Clean of Helix references, but a one-app repo does not need them yet. |
| writing-tests, tdd | .claude/skills/... | Skip | writing-tests is written for GitHub Actions E2E in a team repo; the personal rule can be one AGENTS.md line: prefer a headless script that leaves a PNG and a tree file. |

**Do not copy (Helix, FunkePublishing or other-stack specific).** helix-onboard-repo, helix-pack-optimiser, helix-web-ui, verify-helix, debug-helix-run, dry-run-helix, publish-beta-agent, writing-for-helix, dolly-review, spark-agents-orchestrator, mephisto, blast-radius, product-strategy and loop-review (both name Helix and wiki paths), wiki, devops-conventions, aws-cdk, agentcore-shell, executor, jira, confluence, triage-issue-backlog, triage-pr-backlog, ship, visual-pr, gh-stack, skill-promoter, launch-internal-tool, optimise-github-actions, internal-preview, teams-playground-e2e, ui-sdk, vercel-composition-patterns, effect, upgrade-pinned-package, testing-terminal-apps (PTY tests for terminal apps, not a GUI) [39].

## Synthesis & Insights

1. **The editor is cheap; the overlay is the one real risk.** Plain text_input plus spans plus on_input_key covers everything except ghost drawing, and the ghost has a documented, three-call workaround (caret rect, absolute text, text_indent) [8][12][16]. Inference: a one-hour spike answers experiment 3 in ARCHITECTURE.md.
2. **Rune's docs are written for agents, so an agent-readable pin and cheat sheet matter more than a human README.** Both Rune repos treat AGENTS.md as the front door and keep the big README as a lookup file [1][3][25].
3. **Rune's headless mode is the test strategy.** It matches the owner's preference for E2E with a repeatable artifact, and opencode-rune's no-test stance is a different team choice [2][25].
4. **State machines suit this feature.** Idle, Waiting, Showing with a step function and effects follows Rune's own rule and makes cancel, debounce and accept testable [3][28].
5. **Cotypist's contract is the benchmark.** Tab takes the next word, typing adapts, Esc dismisses, suggestions appear only when confident [31][32]. A speed target of 300 ms means debounce, streaming and cache reuse all matter more than the UI.

## Limitations & Caveats

- I compiled and ran nothing. Every code block is an unverified sketch from signatures in the cited files. Unconfirmed: Cx::layout's signature, text_indent with an absolute ghost box, Key name strings in scripts, Waker cloning, Rust 1.100 versus Rune's 1.99.1, rune-core dirs and prefs APIs.
- The shallow clone stalled, so I read files over the GitHub API. The 367 KB crate README was searched by section and keyword, not every line.
- The README claim of "SwiftUI-like feel at 120 Hz" and the measured numbers are Rune's own and not independently checked [2].
- Commentary on Rune's maturity comes from two blogs and one review thread; they are opinion, and one disagrees on how far OpenCode's migration has gone [29][30].
- Cotypist's model and latency are not published [31]. TabType's numbers are the clone author's own and its README is inconsistent about MLX versus llama.cpp [32].
- The mlx-lm cache issue is single-reporter and partly not reproduced [34b].
- The rune-ui skill and opencode-rune ARCHITECTURE.md: I read the skill fully; I did not read ARCHITECTURE.md.

## Recommendations

1. **Today, hour 0 to 1:** install rune-cli, run rune new handschrift, pin the rev above, run rune check, and get a window with one text_input and a Markdown spans pass. Use --snap to confirm.
2. **Hour 1 to 2:** build the ghost spike with a --fake-suggest flag, the overlay recipe, Tab and Esc in on_input_key, and the script plus snap and tree assertions. If the overlay fails, fall back to a popup at Cx::caret.
3. **Hour 2 to 4:** wire Latest<T> with a cancel generation and ureq against the chosen local server using raw completions; start with non-streaming, 8 to 24 tokens, stop on newline.
4. **Hour 4 to 5:** open and save with tx.open_file and tx.save_file, autosave on a worker thread, and the unsaved-close dialog from the launcher example.
5. **Hour 5 to 6:** measure first-word latency from keystroke to ghost visible, and run the long_note benchmark idea on a real essay.
6. **Repo files:** add AGENTS.md and CLAUDE.md as described; copy create-verification-skill, diagnosing-bugs, prototype and agents-md; generate verify-handschrift with create-verification-skill after the first working build.
7. **Upstream:** file one Rune issue asking for a ghost-text span (text shown after a byte offset, not in the model, not in accessibility), citing issues 127 and 1080.

## Bibliography

[1] Anomaly (2026). "Rune: README". GitHub anomalyco/rune, branch dev. https://github.com/anomalyco/rune/blob/dev/README.md (retrieved 2026-11-27)
[2] Anomaly (2026). "crates/rune/README.md". GitHub anomalyco/rune. https://github.com/anomalyco/rune/blob/dev/crates/rune/README.md (retrieved 2026-11-27)
[3] Anomaly (2026). "AGENTS.md". GitHub anomalyco/rune. https://github.com/anomalyco/rune/blob/dev/AGENTS.md (retrieved 2026-11-27)
[4] Anomaly (2026). "CLAUDE.md". GitHub anomalyco/rune. https://github.com/anomalyco/rune/blob/dev/CLAUDE.md (retrieved 2026-11-27)
[5] Anomaly (2026). "examples/hello/src/main.rs". GitHub anomalyco/rune. https://github.com/anomalyco/rune/blob/dev/examples/hello/src/main.rs (retrieved 2026-11-27)
[6] Anomaly (2026). "examples/todo/src/main.rs". GitHub anomalyco/rune. https://github.com/anomalyco/rune/blob/dev/examples/todo/src/main.rs (retrieved 2026-11-27)
[7] Anomaly (2026). "examples/README.md". GitHub anomalyco/rune. https://github.com/anomalyco/rune/blob/dev/examples/README.md (retrieved 2026-11-27)
[8] Anomaly (2026). "crates/rune/src/el/input.rs". GitHub anomalyco/rune. https://github.com/anomalyco/rune/blob/dev/crates/rune/src/el/input.rs (retrieved 2026-11-27)
[9] Anomaly (2026). "crates/rune-edit/src/ime.rs and model.rs". GitHub anomalyco/rune. https://github.com/anomalyco/rune/blob/dev/crates/rune-edit/src/ime.rs (retrieved 2026-11-27)
[10] Anomaly (2026). "crates/rune-edit/src/display.rs". GitHub anomalyco/rune. https://github.com/anomalyco/rune/blob/dev/crates/rune-edit/src/display.rs (retrieved 2026-11-27)
[11] Anomaly (2026). "crates/rune-edit/src/keys.rs". GitHub anomalyco/rune. https://github.com/anomalyco/rune/blob/dev/crates/rune-edit/src/keys.rs (retrieved 2026-11-27)
[12] Anomaly (2026). "crates/rune/src/runtime/cx.rs (Cx::caret)". GitHub anomalyco/rune. https://github.com/anomalyco/rune/blob/dev/crates/rune/src/runtime/cx.rs (retrieved 2026-11-27)
[13] Anomaly (2026). "crates/rune/examples/long_note.rs". GitHub anomalyco/rune. https://github.com/anomalyco/rune/blob/dev/crates/rune/examples/long_note.rs (retrieved 2026-11-27)
[14] Anomaly (2026). "crates/rune-kit/src/controls/text_input/area.rs and examples/rich_editor.rs". GitHub anomalyco/rune. https://github.com/anomalyco/rune/blob/dev/crates/rune-kit/src/controls/text_input/area.rs (retrieved 2026-11-27)
[15] Anomaly (2026). "crates/rune-kit/src/controls/text_input/field.rs (ghost style)". GitHub anomalyco/rune. https://github.com/anomalyco/rune/blob/dev/crates/rune-kit/src/controls/text_input/field.rs (retrieved 2026-11-27)
[16] Anomaly (2026). "changelog/unreleased/2026-11-25-text-indent.md". GitHub anomalyco/rune. https://github.com/anomalyco/rune/blob/dev/changelog/unreleased/2026-11-25-text-indent.md (retrieved 2026-11-27)
[17] Anomaly (2026). "changelog/unreleased/2026-11-24-input-key-caret-follow.md". GitHub anomalyco/rune. https://github.com/anomalyco/rune/blob/dev/changelog/unreleased/2026-11-24-input-key-caret-follow.md (retrieved 2026-11-27)
[18] Anomaly (2026). "changelog/unreleased/2026-11-25-inline-box-layout.md". GitHub anomalyco/rune. https://github.com/anomalyco/rune/blob/dev/changelog/unreleased/2026-11-25-inline-box-layout.md (retrieved 2026-11-27)
[19] Anomaly (2026). "crates/rune-cli/README.md". GitHub anomalyco/rune. https://github.com/anomalyco/rune/blob/dev/crates/rune-cli/README.md (retrieved 2026-11-27)
[20] Anomaly (2026). "Cargo.toml, rust-toolchain.toml, commit 048528d, changelog/unreleased listing". GitHub anomalyco/rune. https://github.com/anomalyco/rune/commit/048528dc35f0a7499887f334330fd9704cdd8e51 (retrieved 2026-11-27)
[21] Anomaly issue tracker (2026). "Text fields: hide a byte range (concealed text), issue 127". https://github.com/anomalyco/rune/issues/127 (retrieved 2026-11-27)
[22] Anomaly issue tracker (2026). "Text fields: reserve a full-width gap after a line, issue 967". https://github.com/anomalyco/rune/issues/967 (retrieved 2026-11-27)
[23] Anomaly issue tracker (2026). "TextEdit: no way to draw a range's replacement text, issue 1080". https://github.com/anomalyco/rune/issues/1080 (retrieved 2026-11-27)
[24] Anomaly issue tracker (2026). "Text field caret never blinks, issue 669". https://github.com/anomalyco/rune/issues/669 (retrieved 2026-11-27)
[25] Anomaly (2026). "AGENTS.md". GitHub anomalyco/opencode-rune, branch dev. https://github.com/anomalyco/opencode-rune/blob/dev/AGENTS.md (retrieved 2026-11-27)
[26] Anomaly (2026). "crates/session-view/src/composer/mod.rs". GitHub anomalyco/opencode-rune. https://github.com/anomalyco/opencode-rune/blob/dev/crates/session-view/src/composer/mod.rs (retrieved 2026-11-27)
[27] Anomaly (2026). "skills/rune-ui/SKILL.md". GitHub anomalyco/opencode-rune. https://github.com/anomalyco/opencode-rune/blob/dev/skills/rune-ui/SKILL.md (retrieved 2026-11-27)
[28] Anomaly (2026). "features/composer-input/src/suggestions/machine.rs". GitHub anomalyco/opencode-rune. https://github.com/anomalyco/opencode-rune/blob/dev/features/composer-input/src/suggestions/machine.rs (retrieved 2026-11-27)
[29] Sharma, D. (2026). "Rune Is a Rust UI Framework Written for Agents, Not You". https://dishantsharma.dev/blog/rune-is-a-rust-ui-framework-written-for-agents-not-you-g92 (retrieved 2026-11-27)
[30] ayu-sh-kr (2026). "Rune is Anomaly's native Rust UI framework for desktop apps". https://www.ayu-sh-kr.com/news/rune-native-ui-framework/ (retrieved 2026-11-27)
[31] Cotypist (2026). "Cotypist: local AI autocomplete for Mac". https://cotypist.app (retrieved 2026-11-27)
[32] nilava (2026). "TabType: open-source ghost-text autocomplete for macOS". GitHub. https://github.com/nilava/TabType (retrieved 2026-11-27)
[33] ggml-org (2026). "llama.cpp tools/server README". GitHub. https://github.com/ggml-org/llama.cpp/blob/master/tools/server/README.md (retrieved 2026-11-27)
[34] Anomaly (2026). "crates/rune-core/src/latest.rs (Latest, AppSpec doc test)". GitHub anomalyco/rune. https://github.com/anomalyco/rune/blob/dev/crates/rune-core/src/latest.rs (retrieved 2026-11-27)
[34b] ml-explore (2026). "mlx_lm.server: streamed generations do not store prompt-cache entries, issue 1802". GitHub. https://github.com/ml-explore/mlx-lm/issues/1802 (retrieved 2026-11-27)
[35] ureq maintainers (2026). "ureq 3.5.2 documentation". docs.rs. https://docs.rs/ureq/latest/ureq/ (retrieved 2026-11-27)
[36] rfd maintainers (2026). "rfd 0.18.0 documentation". docs.rs. https://docs.rs/rfd/latest/rfd/ (retrieved 2026-11-27)
[37] Rust project (2026). "Rust releases (1.100.0, 12 November)". GitHub rust-lang/rust. https://github.com/rust-lang/rust/releases (retrieved 2026-11-27)
[38] GitHub (2026). "Code search for 'ghost' and 'suggestion' in anomalyco/rune and anomalyco/opencode-rune". https://github.com/search?q=repo%3Aanomalyco%2Frune+ghost&type=code (retrieved 2026-11-27)
[39] Hillmann, T. (2026). "writing-reimagined .claude/skills, SKILL.md frontmatter of 70 skills". Local repository, /Users/theodor.hillmann/dev/spark-agents/writing-reimagined/.claude/skills (read 2026-11-27)
[40] Hillmann, T. (2026). "Handschrift README, PRODUCT, VISION, ARCHITECTURE". Local repository, /Users/theodor.hillmann/dev/handschrift (read 2026-11-27)
[41] Anomaly (2026). "changelog/unreleased/2026-11-27-kit-text-field-on-focus-change.md". GitHub anomalyco/rune. https://github.com/anomalyco/rune/blob/dev/changelog/unreleased/2026-11-27-kit-text-field-on-focus-change.md (retrieved 2026-11-27)

## Methodology Appendix

**Mode.** Deep. 42 bibliography entries (41 numbered plus 34b); about 36 are primary sources read in full or by section, 6 are secondary (blogs, reviews, issue threads).

**Phases.** Scope and plan, then parallel retrieval through the GitHub API (tree listings, raw files, code search, issue bodies), WebFetch for docs and vendor pages, triangulation of ghost-text absence across source search, README, the opencode-rune composer and issues, and a write-up built incrementally in this file.

**Source quality.** Highest weight: the Rune source and README at a named commit, because the claims are about that code. Vendor-reported numbers (Rune, TabType) are labelled as such. Opinion pieces are used only for maturity signals.

**Triangulation.** Ghost-text absence: Rune source search [38], README [2], opencode-rune composer [26], issues 127 and 1080 [21][23]. Key order: README [2], input.rs [8], keys.rs [11]. Latest wiring: README [2] and latest.rs doc test [34]. Skills inventory: both file trees [20][25], skills directory [27], local listing [39].

**Deferred.** Compiling the sketch, building the long_note benchmark, reading opencode-rune ARCHITECTURE.md, checking the Rune site's docs pages, and testing the overlay in --snap. These need a build and are left for the spike.
