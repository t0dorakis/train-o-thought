#![forbid(unsafe_code)]
mod context;
mod engine;
mod grammar;
mod markdown;
mod sound;
mod storage;
mod words;

use engine::{Engine, Models, Offer};
use std::collections::VecDeque;
type Switch = Option<(&'static str, String)>;
use rune::{
    App, AppSpec, Color, Cx, El, Key, KeyEvent, Latest, ScrollSpec, Span, TextEdit, TextStyle,
    Titlebar, Tx, col, el, text, text_input,
};
use std::{path::PathBuf, time::Duration};

const CELL: f32 = 17. * 0.6; // Geist Mono: 600 units per 1000 em.
const LINE: f32 = 28.;
const FONT: TextStyle = TextStyle::new(17., 400.)
    .mono()
    .lh(LINE)
    .features("'liga' 0, 'calt' 0");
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
    grammar: grammar::Grammar,
    edit: TextEdit,
    saver: storage::Saver,
    engine: Option<Engine>,
    fake: Option<String>,
    fake_seq: u64,
    events: engine::Events,
    word_press: bool,
    // A word press moves the caret on down, but only opens its list on release.
    word_feedback: Option<(Offer, u64)>,
    debug: bool,
    sound: sound::Sound,
    inspector: context::Inspector,
    models: Option<Models>,
    model_reply: Latest<Option<Models>>,
    model_queue: VecDeque<Switch>,
    model_busy: bool,
    last: String,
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
        let engine = fake.is_none().then(Engine::new).flatten();
        Self {
            words: Default::default(),
            grammar: Default::default(),
            edit: TextEdit::new(draft),
            saver: storage::Saver::new(path),
            events: engine::Events::new(engine.clone(), fake.is_some()),
            engine,
            fake_seq: 0,
            word_press: false,
            word_feedback: None,
            models: fake.as_ref().map(|_| Models {
                models: vec!["fake-a".into(), "fake-b".into()],
                fast: "fake-a".into(),
                voices: Some(vec!["none".into(), "thesis".into()]),
                voice: Some("thesis".into()),
            }),
            fake,
            debug: false,
            sound: sound::Sound::new(),
            inspector: Default::default(),
            model_reply: Latest::default(),
            model_queue: VecDeque::new(),
            model_busy: false,
            last: String::new(),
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
        }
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
    fn changed(&mut self, tx: &mut Tx) {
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
            if self.eligible() {
                self.phase = Phase::Debounce(tx.clock() + 0.2);
            }
        } else if matches!(&self.phase,Phase::Showing(o) if o.rest().is_empty()) {
            self.clear(Outcome::Typed, Some(tx.clock()));
        }
        self.follow_caret = true;
        self.selection = (self.edit.anchor, self.edit.focus);
        self.last_len = self.edit.text.len();
        self.spans = markdown::spans(&self.edit.text);
        self.saver.update(self.edit.text.clone());
        self.active_at = tx.clock();
        tx.instant();
    }
    fn request(&mut self, now: f64) {
        self.clear(Outcome::Superseded, Some(now));
        if !self.eligible() {
            return;
        }
        if let Some(fake) = &self.fake {
            let models = self.models.as_ref().unwrap();
            let model = &models.fast;
            self.last = format!("{model}  0 ms");
            if !fake.is_empty() {
                self.fake_seq += 1;
                self.phase = Phase::Showing(Offer {
                    id: format!("fake-{}", self.fake_seq),
                    displayed: None,
                    text: fake.clone(),
                    used: 0,
                    model: model.clone(),
                    ms: 0,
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
    // Serialize mutations so two rapid clicks cannot reach the engine out of order.
    // Only publish the newest response, including a fresh GET on reopen.
    fn request_models(&mut self, switch: Switch) {
        if self.fake.is_some() {
            if let Some((field, value)) = switch {
                let m = self.models.as_mut().unwrap();
                match field {
                    "fast" => m.fast = value,
                    "voice" => m.voice = Some(value),
                    _ => unreachable!(),
                }
            }
        } else if self.model_busy {
            self.model_queue.push_back(switch);
        } else if let Some(engine) = self.engine.clone() {
            self.model_busy = true;
            self.model_reply
                .request(switch, move |switch| engine.models(switch));
        }
    }
    fn key(&mut self, k: &KeyEvent, tx: &mut Tx) -> bool {
        self.finish_word_press(Outcome::Deviated);
        if self.edit.is_composing() {
            return false;
        }
        if self.word_key(k, tx) {
            return true;
        }
        if k.is_command('d') && !k.mods.shift && !k.mods.alt && !k.mods.ctrl {
            self.debug = !self.debug;
            if self.debug {
                if self.fake.is_none() {
                    self.models = None;
                }
                self.request_models(None);
            }
            tx.instant();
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
            _ => false,
        }
    }
    fn poll(&mut self, now: f64, tx: &mut Tx) -> bool {
        let mut changed = self.poll_context();
        if !self.inspector.open {
            changed |= self.poll_words(now, tx);
        }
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
            if let Some(o) = &reply {
                self.last = format!("{}  {} ms", o.model, o.ms);
            }
            self.clear(Outcome::Superseded, Some(now));
            self.phase = reply
                .filter(|o| !o.text.is_empty() && self.eligible())
                .map_or(Phase::Idle, Phase::Showing);
            changed = true;
        }
        if let Some(reply) = self.model_reply.take() {
            self.model_busy = false;
            if let Some(next) = self.model_queue.pop_front() {
                self.request_models(next);
            } else {
                self.models = reply;
                if self.inspector.open {
                    self.request_context();
                }
            }
            changed = true;
        }
        if let Some(voice) = self.models.as_ref().and_then(|m| m.voice.as_deref())
            && self.grammar.set_voice(voice, now)
        {
            self.close_grammar_menu();
            changed = true;
        }
        changed |= self.grammar.poll(now, &self.edit, tx);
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
    if s.inspector.open {
        return context::view(s, w, left, width, titlebar);
    }
    let preview = s.preview();
    let shown = preview.as_ref().unwrap_or(&s.edit);
    let field = text_input(shown, FONT)
        .key("editor")
        .w_full()
        .min_h((h - 112.).max(LINE))
        .color(ink("#E6E6E6"))
        .caret(Color::TRANSPARENT, ink("#2A2A2A"))
        .spans(if preview.is_some() {
            markdown::spans(&shown.text)
        } else {
            s.spans.clone()
        })
        .autofocus()
        .no_focus_ring()
        .on_edit(|s: &mut State| &mut s.edit)
        .on_input_change(State::changed)
        .on_input_selection(|s: &mut State, tx| {
            let pos = (s.edit.anchor, s.edit.focus);
            if pos != s.selection {
                if pos.0 != pos.1 {
                    s.finish_word_press(Outcome::Deviated);
                }
                s.clear(Outcome::Deviated, Some(tx.clock()));
                s.follow_caret = !s.grammar_selection(pos.1);
                s.selection = pos;
                s.active_at = tx.clock();
                tx.instant();
            }
        })
        .on_focus_lost(|s: &mut State, tx| {
            s.close_grammar_menu();
            s.finish_word_press(Outcome::Deviated);
            s.clear(Outcome::Superseded, Some(tx.clock()));
            tx.instant();
        })
        .on_input_key(State::key)
        .on_submit(|s: &mut State, tx| {
            s.edit.insert("\n");
            s.changed(tx);
        });
    let field = s.word_field(field);
    let list = cx.window_layout("word-list");
    let mut root = col()
        .on_any_press(move |s: &mut State, button, p, tx| {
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
                .child(
                    col()
                        .pl(left)
                        .pt(112.)
                        .pb((h * 2. / 3. - LINE).max(0.))
                        .child(col().w(width).child(field)),
                ),
        );
    if let Some([x, y, _, height]) = cx.caret("editor")
        && s.edit.focus == s.edit.anchor
    {
        let top = y + (height - LINE) * 0.5;
        // The field is 112 pt from the content origin. Its window rect
        // includes the current scroll; together these give a content-space caret.
        let field_y = cx.window_layout("editor").map_or(112., |rect| rect[1]);
        let target = (112. - field_y + top - (h / 3. - LINE)).max(0.);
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
    root = s.word_overlays(root, cx);
    if s.debug {
        let label = |value: &str, selected| {
            text(value.to_owned())
                .font(TextStyle::new(12., 400.).mono().lh(20.))
                .color(ink(if selected { "#E6E6E6" } else { "#5C5C5C" }))
        };
        let toggle = |name, enabled, set: fn(&mut State, bool, &mut Tx)| {
            let mut row = rune::row().gap(12.).h(20.).child(label(name, false));
            for (i, value) in ["off", "on"].into_iter().enumerate() {
                let on = i == 1;
                row = row.child(
                    label(value, enabled == on)
                        .key(format!("{name}-{i}"))
                        .on_press_tx(move |s: &mut State, tx| {
                            set(s, on, tx);
                            tx.focus("editor", false);
                            tx.instant();
                        }),
                );
            }
            row
        };
        let grammar = toggle("grammar", s.grammar.enabled, |s, on, tx| {
            if s.grammar.enabled != on {
                s.toggle_grammar(tx);
            }
        });
        let sound = toggle("sound", s.sound.enabled(), |s, on, _| s.sound.enable(on));
        if let Some(m) = &s.models {
            let mut rows = vec![("fast", &m.fast, &m.models)];
            if let (Some(current), Some(names)) = (&m.voice, &m.voices) {
                rows.push(("voice", current, names));
            }
            let top = h - 32. - 20. * (rows.len() + 3) as f32;
            let mut panel = col().key("debug").absolute(left, top);
            for (field, current, choices) in rows {
                let mut row = rune::row().gap(12.).h(20.).child(label(field, false));
                for (i, id) in choices.iter().enumerate() {
                    let choice = id.clone();
                    row = row.child(
                        label(id, current == id)
                            .key(format!("{field}-{i}"))
                            .on_press_tx(move |s: &mut State, tx| {
                                s.request_models(Some((field, choice.clone())));
                                tx.focus("editor", false);
                                tx.instant();
                            }),
                    );
                }
                panel = panel.child(row);
            }
            root = root.child(
                panel.child(grammar).child(sound).child(
                    rune::row()
                        .gap(12.)
                        .h(20.)
                        .child(label("last", false))
                        .child(label(&s.last, false).key("last-response")),
                ),
            );
        } else {
            root = root
                .child(grammar.absolute(left, h - 92.))
                .child(sound.absolute(left, h - 72.));
            if !s.model_busy {
                root = root.child(label("engine offline", false).absolute(left, h - 52.));
            }
        }
    }
    root.child(titlebar).child(s.context_dot(w))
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
    let path = path.unwrap_or_else(|| {
        PathBuf::from(std::env::var_os("HOME").expect("no home directory"))
            .join("Documents/Train of Thought/draft.md")
    });
    let path = std::path::absolute(path).unwrap();
    let draft = storage::open(&path).unwrap_or_else(|e| panic!("Opening {}: {e}", path.display()));
    State::new(path.canonicalize().unwrap(), draft, fake)
}
fn main() {
    if let Some(flag) = std::env::args_os().nth(1)
        && flag == "--render-sound"
    {
        let args: Vec<_> = std::env::args_os().skip(2).collect();
        let result = match args.as_slice() {
            [script, out] => sound::render(script.as_ref(), out.as_ref()),
            _ => Err("usage: train-o-thought --render-sound <typing.txt> <out.wav>".into()),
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
        families: ("Geist Mono", "Geist Mono"),
        setup: Some(|s: &mut State, w| {
            s.grammar.setup(
                w.clone(),
                s.models.as_ref().and_then(|m| m.voice.as_deref()),
            );
            s.setup_words(w.clone());
            s.model_reply.set_waker(w.clone());
            s.inspector.reply.set_waker(w.clone());
            s.latest.set_waker(w);
        }),
        poll: Some(State::poll),
        on_key: Some(State::context_key),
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
