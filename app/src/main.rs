#![forbid(unsafe_code)]
mod bundle;
mod choice_layout;
mod context;
mod diffuse;
mod engine;
mod grammar;
mod graph;
mod markdown;
mod model_ui;
#[path = "../../shared/provenance.rs"]
mod provenance;
mod seals;
mod sound;
mod storage;
mod ui;
mod words;

use engine::{Engine, Offer};
use rune::{
    App, AppSpec, Color, Cx, El, Key, KeyEvent, Latest, ScrollSpec, Span, TextEdit, TextStyle,
    Titlebar, Tx, col, el, row, text, text_input,
};
use sound::Cue;
use std::{path::PathBuf, time::Duration};

const CELL: f32 = 17. * 0.6; // Geist Mono: 600 units per 1000 em.
const LINE: f32 = 28.;
const EDITOR_TOP: f32 = 112.;
const FONT: TextStyle = TextStyle::new(17., 400.)
    .mono()
    .lh(LINE)
    .features("'liga' 0, 'calt' 0");
const FAMILIES: (&str, &str) = ("Geist Mono", "Geist Mono");
const FONTS: &[&[u8]] = &[
    include_bytes!("../../design/fonts/GeistMono-Regular.ttf"),
    include_bytes!("../../design/fonts/GeistMono-Bold.ttf"),
    include_bytes!("../../design/fonts/GeistMono-Italic.ttf"),
    include_bytes!("../../design/fonts/GeistMono-BoldItalic.ttf"),
];
fn ink(hex: &str) -> Color {
    rune::color::hex(hex).unwrap()
}

#[derive(Clone, Copy, serde::Serialize)]
#[serde(rename_all = "lowercase")]
enum Outcome {
    Tab,
    Typed,
    Escape,
    Deviated,
    Superseded,
}

enum Phase {
    Idle,
    Debounce(f64),
    Waiting,
    Showing(Offer),
}
struct State {
    words: words::Words,
    diffuse: diffuse::Diffuse,
    grammar: grammar::Grammar,
    seals: seals::Seals,
    edit: TextEdit,
    saver: storage::Saver,
    engine: Option<Engine>,
    bundle: Option<bundle::Bundle>,
    bundle_waker: Option<rune::Waker>,
    fake: Option<String>,
    fake_seq: u64,
    events: engine::Events,
    word_press: bool,
    // A word press moves the caret on down, but only opens its list on release.
    word_feedback: Option<(Offer, u64)>,
    sound: sound::Sound,
    inspector: context::Inspector,
    phase: Phase,
    latest: Latest<Option<Offer>>,
    selection: (usize, usize),
    last_len: usize,
    spans: Vec<Span>,
    follow_caret: bool,
    needs_focus: bool,
    near_top: bool,
    active_at: f64,
    caret_alpha: f32,
}
impl State {
    fn new(path: PathBuf, draft: String, fake: Option<String>) -> Self {
        let n = draft.len();
        let spans = markdown::spans(&draft);
        let bundle = fake
            .is_none()
            .then(|| bundle::Bundle::detect(path.clone()))
            .flatten();
        let engine = (fake.is_none() && bundle.is_none())
            .then(Engine::new)
            .flatten();
        let inspector = context::Inspector::new(fake.is_some());
        let mut s = Self {
            words: Default::default(),
            diffuse: Default::default(),
            grammar: Default::default(),
            seals: seals::Seals::load(&path, &draft),
            edit: TextEdit::new(draft),
            saver: storage::Saver::new(path, || {}),
            events: engine::Events::new(engine.clone(), fake.is_some()),
            engine,
            bundle,
            bundle_waker: None,
            fake_seq: 0,
            word_press: false,
            word_feedback: None,
            fake,
            sound: sound::Sound::new(),
            inspector,
            phase: Phase::Idle,
            latest: Latest::default(),
            selection: (n, n),
            last_len: n,
            spans,
            follow_caret: true,
            needs_focus: true,
            near_top: false,
            active_at: 0.,
            caret_alpha: 1.,
        };
        s.restore_preferences();
        s
    }
    fn eligible(&self) -> bool {
        let e = &self.edit;
        e.anchor == e.focus
            && !e.is_composing()
            && (e.focus == e.text.len() || e.text[e.focus..].starts_with(['\n', '\r']))
    }
    fn clear(&mut self, outcome: Outcome, now: Option<f64>) {
        self.latest.cancel();
        if let Phase::Showing(o) = std::mem::replace(&mut self.phase, Phase::Idle)
            && let Some((start, instant)) = o.displayed
        {
            let seconds = now.map_or_else(|| instant.elapsed().as_secs_f64(), |end| end - start);
            let ms = (seconds * 1000.).round() as u64;
            if self.word_press && matches!(outcome, Outcome::Deviated) {
                self.word_feedback = Some((o, ms));
            } else {
                self.feedback(o, outcome, ms);
            }
        }
        self.word_press = false;
    }
    fn finish_word_press(&mut self, outcome: Outcome) {
        self.word_press = false;
        if let Some((o, ms)) = self.word_feedback.take() {
            self.feedback(o, outcome, ms);
        }
    }
    fn feedback(&self, o: Offer, outcome: Outcome, ms: u64) {
        self.events.send(
            "feedback",
            serde_json::json!({
                "id": o.id, "suggestion": o.text, "model": o.model, "tier": "fast",
                "outcome": outcome, "accepted": matches!(outcome, Outcome::Tab | Outcome::Typed),
                "visible_ms": ms,
            }),
        );
    }
    fn save_snapshot(&self) {
        self.saver
            .update(self.edit.text.clone(), self.seals.snapshot());
    }

    fn changed(&mut self, tx: &mut Tx) {
        self.seals.changed(&self.edit, self.selection);
        self.finish_word_press(Outcome::Deviated);
        self.words_changed(tx.clock());
        self.grammar.invalidate(tx.clock());
        let e = &self.edit;
        let (a, p) = self.selection;
        // Rune calls change before selection. Only extend a ghost for a pure
        // insertion at its old caret; replacements/IME selection are not typing through.
        let kept = if let Phase::Showing(o) = &mut self.phase
            && a == p
            && e.focus == e.anchor
            && e.focus > p
            && e.text.len().checked_sub(self.last_len) == Some(e.focus - p)
            && let Some(inserted) = e.text.get(p..e.focus)
            && inserted.chars().count() == 1
            && o.rest().starts_with(inserted)
        {
            o.used += inserted.len();
            true
        } else {
            false
        };
        if !kept {
            self.clear(Outcome::Deviated, Some(tx.clock()));
            if self.eligible() && !self.editing_context() {
                self.phase = Phase::Debounce(tx.clock() + 0.2);
            }
        } else if matches!(&self.phase,Phase::Showing(o) if o.rest().is_empty()) {
            self.clear(Outcome::Typed, Some(tx.clock()));
        }
        self.follow_caret = true;
        self.selection = (self.edit.anchor, self.edit.focus);
        self.diffuse_selection(tx.clock(), tx);
        self.last_len = self.edit.text.len();
        self.spans = markdown::spans(&self.edit.text);
        self.save_snapshot();
        self.active_at = tx.clock();
        tx.instant();
    }
    fn request(&mut self, now: f64) {
        self.clear(Outcome::Superseded, Some(now));
        if !self.eligible()
            || self.settings_pending()
            || self.editing_context()
            || self.seals.is_open()
        {
            return;
        }
        if let Some(fake) = &self.fake {
            if !fake.is_empty() {
                self.fake_seq += 1;
                self.phase = Phase::Showing(Offer {
                    id: format!("fake-{}", self.fake_seq),
                    displayed: None,
                    text: fake.clone(),
                    used: 0,
                    model: "fake".into(),
                });
            }
        } else if let Some(engine) = self.engine.clone() {
            self.phase = Phase::Waiting;
            self.latest.request(
                engine::prefix(&self.edit.text[..self.edit.focus]),
                move |s| engine.suggest(s),
            );
        }
    }
    fn editor_selection(&mut self, tx: &mut Tx) {
        let pos = (self.edit.anchor, self.edit.focus);
        if pos != self.selection {
            self.seals.close();
            if pos.0 != pos.1 {
                self.finish_word_press(Outcome::Deviated);
            }
            self.clear(Outcome::Deviated, Some(tx.clock()));
            self.follow_caret = !self.grammar_selection(pos.1);
            self.selection = pos;
            self.diffuse_selection(tx.clock(), tx);
            self.active_at = tx.clock();
            tx.instant();
        }
    }
    fn key(&mut self, k: &KeyEvent, tx: &mut Tx) -> bool {
        self.finish_word_press(Outcome::Deviated);
        if self.edit.is_composing() {
            return false;
        }
        if k.key == Key::Escape && self.seals.close() {
            tx.instant();
            return true;
        }
        if !self.editing_context() && self.diffuse_key(k, tx) {
            return true;
        }
        if !self.editing_context() && self.word_key(k, tx) {
            return true;
        }
        self.sound.key(k);
        match k.key {
            Key::Escape if !matches!(self.phase, Phase::Idle) => {
                self.clear(Outcome::Escape, Some(tx.clock()));
                tx.instant();
                true
            }
            Key::Tab if !k.mods.shift && matches!(self.phase, Phase::Showing(_)) => {
                let pressed = std::time::Instant::now();
                let Phase::Showing(o) = &self.phase else {
                    unreachable!()
                };
                let insertion = o.rest().to_owned();
                self.clear(Outcome::Tab, Some(tx.clock()));
                self.edit.undo_group(|edit| edit.insert(&insertion));
                self.sound.accept(&insertion, pressed);
                self.changed(tx);
                true
            }
            _ => self.back_key(k, tx),
        }
    }
    fn poll(&mut self, now: f64, tx: &mut Tx) -> bool {
        let mut changed = false;
        if let Some(bundle) = &mut self.bundle
            && bundle.poll(tx)
        {
            if let Some((port, token)) = bundle.connection() {
                self.engine = Engine::sidecar(port, token);
                self.events = engine::Events::new(self.engine.clone(), false);
                if let Some(w) = self.bundle_waker.take() {
                    self.setup_context(w);
                }
                self.restore_surprise(self.inspector.prefs.surprise);
            }
            changed = true;
        }
        changed |= self.poll_context(now, tx);
        if self.inspector.page().is_none() && !self.editing_context() {
            changed |= self.poll_words(now, tx);
        }
        changed |= self.poll_diffuse(now, tx);
        changed |= self.poll_word_gap(now, tx);
        // IME preedit can hide the ghost without a committed text change.
        if !matches!(self.phase, Phase::Idle) && self.edit.is_composing() {
            self.clear(Outcome::Deviated, Some(now));
            changed = true;
        }
        if let Phase::Debounce(at) = self.phase {
            if now + 0.0001 >= at {
                self.request(now);
                changed = true;
            } else {
                tx.wake_after(Duration::from_secs_f64(at - now));
            }
        }
        if let Some(reply) = self.latest.take() {
            self.clear(Outcome::Superseded, Some(now));
            self.phase = reply
                .filter(|o| !o.text.is_empty() && self.eligible())
                .map_or(Phase::Idle, Phase::Showing);
            changed = true;
        }
        if !self.editing_context() {
            changed |= self.grammar.poll(now, &self.edit, tx);
        }
        let age = (now - self.active_at).max(0.);
        let half = (age * 2.).floor();
        tx.wake_after(Duration::from_secs_f64(
            ((half + 1.) * 0.5 - age).max(0.001),
        ));
        let alpha = if (half as u64).is_multiple_of(2) {
            1.
        } else {
            0.
        };
        changed |= alpha != self.caret_alpha;
        self.caret_alpha = alpha;
        if changed {
            tx.instant();
        }
        changed
    }
}

impl Drop for State {
    fn drop(&mut self) {
        self.finish_word_press(Outcome::Deviated);
        self.clear(Outcome::Superseded, None);
        self.finish_context_edit();
    }
}

fn view(s: &State, cx: &mut Cx<State>) -> El {
    let [w, h] = cx.layout_size("ground").unwrap_or([1080., 720.]);
    let left = (w / 6.).max(32.);
    let width = (w - left - 32.).clamp(1., 64. * CELL + 0.01);
    cx.set_titlebar(Titlebar::new(32.).controls(s.near_top));
    let titlebar = el()
        .key("titlebar")
        .w_full()
        .h(32.)
        .absolute(0., 0.)
        .window_drag()
        .on_hover_change(|s: &mut State, over, _| s.near_top = over);
    let status = s.bundle.as_ref().and_then(|bundle| bundle.line(left));
    if let Some(page) = s.inspector.page() {
        return ui::view(s, page, w, titlebar);
    }
    let mut preview = s.diffuse_preview().or_else(|| s.preview());
    let shown = preview.as_ref().unwrap_or(&s.edit);
    let replacement = s
        .diffuse_replacement(shown)
        .or_else(|| s.word_replacement());
    let mut spans = if preview.is_some() {
        markdown::spans(&shown.text)
    } else {
        s.spans.clone()
    };
    let rail_width = (w - left - width - 24. - 32.).min(280.);
    let wide = rail_width >= 160.;
    let inline = if s.seals.is_open() {
        s.seal_choice(width, left, cx)
    } else if s.editing_context() {
        None
    } else if s.diffusing() && !wide {
        s.diffuse_list(width).map(|(height, list)| {
            let at = choice_layout::after_paragraph(&shown.text, shown.range().1);
            (choice_layout::Gap::new(&shown.text, at, height), list)
        })
    } else if !s.diffusing() {
        s.word_choice(&shown.text, &spans, left, width, cx)
    } else {
        None
    };
    let gap = inline.as_ref().map(|(gap, _)| *gap);
    if let Some(gap) = gap {
        gap.show(preview.get_or_insert_with(|| s.edit.clone()), &mut spans);
    }
    let shown = preview.as_ref().unwrap_or(&s.edit);
    let projected = preview.is_some();
    let map = choice_layout::Projection { replacement, gap };
    let available = (h - EDITOR_TOP).max(LINE);
    // Use Rune's laid-out field height (including wrapping), not the scroll extent:
    // the typewriter margin must not create overflow on its own.
    let bottom = if cx
        .layout_size("editor")
        .is_some_and(|[_, height]| height > available)
    {
        (h * 2. / 3. - LINE).max(0.)
    } else {
        0.
    };
    let field = text_input(shown, gap.map_or(FONT, choice_layout::Gap::font))
        .key("editor")
        .w_full()
        .min_h(available)
        .color(ink("#E6E6E6"))
        .caret(Color::TRANSPARENT, ink("#2A2A2A"))
        .spans(spans)
        .autofocus()
        .no_focus_ring()
        .on_edit(|s: &mut State| &mut s.edit)
        .on_input_change(State::changed)
        .on_input_selection(State::editor_selection)
        .on_focus_lost(|s: &mut State, tx| {
            s.leave_diffuse();
            s.close_words();
            s.seals.close();
            s.finish_word_press(Outcome::Deviated);
            s.clear(Outcome::Superseded, Some(tx.clock()));
            tx.instant();
        })
        .on_input_key(move |s: &mut State, k, tx| {
            s.key(k, tx) || (projected && choice_layout::draft_key(s, k, width, tx))
        })
        .on_submit(|s: &mut State, tx| {
            s.edit.insert("\n");
            s.changed(tx);
        });
    let field = if s.editing_context() {
        field
    } else {
        s.diffuse_field(s.word_field(field, &map), &map)
    };
    let field = s.seal_field(field, &map);
    let field = if let Some(gap) = gap {
        gap.mark(field)
    } else {
        field
    };
    let mut content = col().w(width).child(field);
    if projected {
        content = choice_layout::click_layer(content, cx, map);
    }
    if let Some((gap, list)) = inline {
        content = gap.place(content, list, cx);
    } else if wide && !s.editing_context() {
        content = s.diffuse_rail(content, cx, width, rail_width);
    }
    let list = cx
        .window_layout("word-list")
        .map(|[x, y, w, h]| {
            [
                x,
                y,
                w,
                cx.window_layout("choice-space").map_or(h, |r| h.min(r[3])),
            ]
        })
        .or_else(|| cx.window_layout("word-download"));
    let fuse_lines = s.diffuse_lines(cx);
    let hit_lines = fuse_lines.clone();
    let mut root = col()
        .on_window_focus(|s: &mut State, focused, tx| {
            if !focused {
                s.seals.close();
                s.leave_diffuse();
                tx.instant();
            }
        })
        .on_pointer_move_local(|s: &mut State, p, tx| s.diffuse_pointer(p.pressing, tx))
        .on_any_press(move |s: &mut State, button, p, tx| {
            let primary = button == rune::PointerButton::Primary;
            let on_selection = primary
                && hit_lines.iter().any(|&[x, y, w, h]| {
                    p.window_x >= x
                        && p.window_x < x + w
                        && p.window_y >= y.max(32.)
                        && p.window_y < y + h
                });
            s.diffuse_down(on_selection, tx);
            s.finish_word_press(Outcome::Deviated);
            s.word_press =
                button == rune::PointerButton::Primary && s.over_word(p.window_x, p.window_y);
            s.outside(p.window_x, p.window_y, list, tx);
            s.record_grammar_press();
        })
        .key("ground")
        .on_layout_tx(|s: &mut State, _, tx| {
            if s.needs_focus {
                s.needs_focus = false;
                tx.focus("editor", false);
            }
        })
        .w_full()
        .h_full()
        .fill(Color::BLACK)
        .child(
            col()
                .key("viewport")
                .w_full()
                .h_full()
                .scroll(ScrollSpec::default())
                .child(col().pl(left).pt(EDITOR_TOP).pb(bottom).child(content)),
        );
    if let Some([x, y, _, height]) = cx.caret("editor")
        && s.edit.focus == s.edit.anchor
    {
        let top = y + (height - LINE) * 0.5;
        // The field is 112 pt from the content origin. Its window rect
        // includes the current scroll; together these give a content-space caret.
        let field_y = cx
            .window_layout("editor")
            .map_or(EDITOR_TOP, |rect| rect[1]);
        let target = (EDITOR_TOP - field_y + top - (h / 3. - LINE)).max(0.);
        if let Phase::Showing(o) = &s.phase
            && !s.edit.is_composing()
        {
            // A replacement at identical coordinates still needs its own first-draw callback.
            let id = o.id.clone();
            root = root.child(
                col().key(format!("offer-{id}")).absolute(left, top).child(
                    text(o.rest().to_owned())
                        .key("ghost")
                        .font(FONT)
                        .color(ink("#5C5C5C"))
                        .wrap()
                        .w(width)
                        .text_indent((x - left).max(0.))
                        .on_drawn_layout_tx(move |s: &mut State, [_, y, _, height], tx| {
                            if let Phase::Showing(o) = &mut s.phase
                                && o.id == id
                            {
                                if y < h && y + height > 0. {
                                    if o.displayed.is_none() {
                                        o.displayed = Some((tx.clock(), std::time::Instant::now()));
                                        s.events.send("displayed", serde_json::json!({"id": id}));
                                    }
                                } else if o.displayed.is_some() {
                                    s.clear(Outcome::Superseded, Some(tx.clock()));
                                    tx.instant();
                                    return;
                                }
                            }
                            tx.live_only();
                        }),
                ),
            );
        }
        root = root.child(
            el().key("caret")
                .size(2., LINE)
                .fill(ink("#E6E6E6").alpha(s.caret_alpha))
                .absolute(x, top)
                .on_layout_tx(move |s: &mut State, _, tx| {
                    if s.follow_caret && (top > h / 3. - LINE + 1. || top < 32.) {
                        s.follow_caret = false;
                        tx.scroll_to_instant("viewport", 0., target);
                    } else {
                        s.follow_caret = false;
                        tx.live_only();
                    }
                }),
        );
    }
    if !s.editing_context() {
        root = s.word_overlays(root, cx);
        root = s.diffuse_overlay(root, &fuse_lines, [w, h]);
    }
    let mut root = s.seal_indices(root, cx).child(titlebar);
    if s.editing_context() {
        root = root.child(ui::back(true, "Back to settings"));
    }
    if let Some(status) = status {
        root.child(status)
    } else {
        root.child(s.context_dot(w))
    }
}
fn init() -> State {
    let mut path = None;
    let mut fake = None;
    let mut args = rune::extra_args().iter();
    while let Some(a) = args.next() {
        match a.as_str() {
            "--fake-suggest" => {
                fake = Some(args.next().expect("--fake-suggest needs text").clone())
            }
            other if !other.starts_with('-') && path.is_none() => path = Some(PathBuf::from(other)),
            _ => panic!("Unexpected argument: {a}"),
        }
    }
    let path = path.unwrap_or_else(|| storage::home().join("draft.md"));
    let path = std::path::absolute(path).unwrap();
    let draft = storage::open(&path).unwrap_or_else(|e| panic!("Opening {}: {e}", path.display()));
    State::new(path.canonicalize().unwrap(), draft, fake)
}
fn main() {
    let mut args = std::env::args_os().skip(1);
    let flag = args.next();
    let mode = flag.as_deref().and_then(|f| f.to_str());
    if matches!(mode, Some("--render-sound" | "--render-cues")) {
        let args: Vec<_> = args.collect();
        let result = match (mode, args.as_slice()) {
            (Some("--render-sound"), [script, out]) => sound::render(script.as_ref(), out.as_ref()),
            (Some("--render-cues"), [out, index]) => sound::render_cues(out.as_ref(), index.as_ref()),
            _ => Err("usage: train-o-thought --render-sound <typing.txt> <out.wav>\n       train-o-thought --render-cues <out.wav> <index.txt>".into()),
        };
        if let Err(error) = result {
            eprintln!("{error}");
            std::process::exit(1);
        }
        return;
    }
    rune::text::set_system_fonts(false);
    let app = App::new(AppSpec {
        fonts: FONTS,
        families: FAMILIES,
        setup: Some(|s: &mut State, w| {
            s.grammar.setup(w.clone());
            s.setup_words(w.clone());
            s.setup_diffuse(w.clone());
            if s.bundle.is_some() {
                s.bundle_waker = Some(w.clone());
            } else {
                s.setup_context(w.clone());
            }
            s.latest.set_waker(w);
        }),
        poll: Some(State::poll),
        on_key: Some(|s, key, tx| {
            if s.bundle.as_ref().is_none_or(bundle::Bundle::ready) {
                s.context_key(key, tx)
            } else {
                false
            }
        }),
        ..AppSpec::new("Train of Thought", (1080., 720.), init, view)
    })
    .on_quit_request(|s, tx| {
        s.clear(Outcome::Superseded, Some(tx.clock()));
        rune::QuitResponse::Quit
    })
    .titlebar(Titlebar::new(32.).controls(false));
    let handle = app.handle();
    app.on_ready(move |_| handle.update(|s, _| s.sound.startup()))
        .run();
}
