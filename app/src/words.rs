use super::*;
use serde::Deserialize;
use serde_json::json;
use std::ops::Range;

type Rect = [f32; 4];
#[derive(Deserialize)]
struct Alternative {
    word: String,
    p: f64,
}
#[derive(Deserialize)]
struct Alternatives {
    alternatives: Vec<Alternative>,
    p_original: f64,
}
#[derive(Deserialize)]
struct Metaphors {
    metaphors: Vec<String>,
}
#[derive(Deserialize)]
struct Score {
    start: usize,
    end: usize,
    p: f64,
}
#[derive(Deserialize)]
struct Scores {
    words: Vec<Score>,
}
struct Menu {
    range: Range<usize>,
    rect: Rect,
    choices: Vec<(String, String)>,
    metaphors: Vec<String>,
    selected: usize,
    fake_at: Option<f64>,
}
impl Menu {
    fn items(&self) -> impl Iterator<Item = (&str, &str)> {
        self.choices
            .iter()
            .map(|(w, p)| (w.as_str(), p.as_str()))
            .chain(self.metaphors.iter().map(|w| (w.as_str(), "~")))
    }
    fn value(&self) -> Option<&str> {
        self.items().nth(self.selected).map(|x| x.0)
    }
    fn install(&mut self, original: &str, mut a: Alternatives) {
        a.alternatives.sort_by(|a, b| b.p.total_cmp(&a.p));
        self.choices = vec![(original.into(), percent(a.p_original))];
        self.choices.extend(
            a.alternatives
                .into_iter()
                .take(8)
                .map(|a| (a.word, percent(a.p))),
        );
    }
}
fn percent(p: f64) -> String {
    if p < 0. {
        String::new() // the engine has no probability for this entry
    } else if p >= 0.01 {
        format!("{:.0}%", p * 100.)
    } else {
        format!("{:.1}%", p * 100.).trim_start_matches('0').into()
    }
}
fn ranges(s: &str) -> Vec<Range<usize>> {
    let mut out = vec![];
    let mut i = s.char_indices().peekable();
    while let Some((a, c)) = i.next() {
        if !c.is_alphabetic() {
            continue;
        }
        let mut end = a + c.len_utf8();
        while let Some(&(j, c)) = i.peek() {
            if c.is_alphanumeric() {
                i.next();
                end = j + c.len_utf8()
            } else if matches!(c, '\'' | '’' | '-')
                && i.clone().nth(1).is_some_and(|(_, c)| c.is_alphanumeric())
            {
                i.next();
            } else {
                break;
            }
        }
        out.push(a..end)
    }
    out
}
#[derive(Default)]
pub struct Words {
    menu: Option<Menu>,
    hover: Option<Rect>,
    pointer_inside: bool,
    alts: Latest<Option<Alternatives>>,
    metaphors: Latest<Option<Metaphors>>,
    surprise: bool,
    due: Option<f64>,
    scores: Vec<Score>,
    reply: Latest<Option<Scores>>,
}
impl State {
    pub fn setup_words(&mut self, w: rune::Waker) {
        self.words.alts.set_waker(w.clone());
        self.words.metaphors.set_waker(w.clone());
        self.words.reply.set_waker(w);
    }
    fn close_words(&mut self) {
        self.words.menu = None;
        self.words.hover = None;
        self.words.alts.cancel();
        self.words.metaphors.cancel();
    }
    pub fn words_changed(&mut self, now: f64) {
        self.close_words();
        self.words.reply.cancel();
        self.words.scores.clear();
        self.words.due = self.words.surprise.then_some(now + 0.6);
    }
    pub fn over_word(&self, x: f32, y: f32) -> bool {
        self.words
            .hover
            .is_some_and(|[a, b, w, h]| x >= a && x < a + w && y >= b && y < b + h)
    }
    fn open_word(&mut self, id: &str, tx: &mut Tx) {
        let Some((a, b)) = id
            .split_once(':')
            .and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?)))
        else {
            return;
        };
        let Some(rect) = tx.link_rect() else { return };
        if self.edit.anchor != self.edit.focus {
            return;
        }
        self.finish_word_press(Outcome::Superseded);
        self.clear(Outcome::Superseded, Some(tx.clock()));
        self.close_words();
        let t = &self.edit.text;
        let Some(word) = t.get(a..b) else { return };
        let mut m = Menu {
            range: a..b,
            rect,
            choices: vec![],
            metaphors: vec![],
            selected: 0,
            fake_at: None,
        };
        if self.fake.is_some() {
            m.install(
                word,
                Alternatives {
                    p_original: 0.02,
                    alternatives: [("waiting", 0.16), ("standing", 0.03), ("sitting", 0.004)]
                        .into_iter()
                        .map(|(w, p)| Alternative { word: w.into(), p })
                        .collect(),
                },
            );
            m.fake_at = Some(tx.clock() + 1.);
        } else if let Some(e) = self.engine.clone() {
            let body = json!({"before":&t[..a],"word":word,"after":&t[b..]});
            let e2 = e.clone();
            self.words
                .alts
                .request(body.clone(), move |b| e.post("alternatives", b));
            self.words
                .metaphors
                .request(body, move |b| e2.post("metaphors", b));
        } else {
            return;
        }
        self.words.menu = Some(m);
        tx.instant();
    }
    fn keep_word(&mut self, tx: &mut Tx) {
        if let Some(m) = self.words.menu.take()
            && let Some(w) = m.value()
            && w != &self.edit.text[m.range.clone()]
        {
            self.edit.undo_group(|e| {
                e.set_selection(m.range.start, m.range.end);
                e.insert(w)
            });
            self.changed(tx)
        }
        self.close_words();
        tx.focus("editor", false);
        tx.instant();
    }
    pub fn word_key(&mut self, k: &KeyEvent, tx: &mut Tx) -> bool {
        self.words.hover = None;
        if let Some(m) = &mut self.words.menu {
            match k.key {
                Key::Down | Key::Up => {
                    if !m.choices.is_empty() {
                        m.selected = if k.key == Key::Down {
                            (m.selected + 1).min(m.items().count() - 1)
                        } else {
                            m.selected.saturating_sub(1)
                        }
                    }
                    tx.instant();
                    return true;
                }
                Key::Enter => {
                    self.keep_word(tx);
                    return true;
                }
                Key::Escape => {
                    self.close_words();
                    tx.instant();
                    return true;
                }
                _ => self.close_words(),
            }
        }
        if k.is_command('p') && !k.mods.shift && !k.mods.alt {
            self.words.surprise = !self.words.surprise;
            self.words_changed(tx.clock());
            self.words.due = self.words.surprise.then_some(tx.clock());
            tx.instant();
            return true;
        }
        false
    }
    pub fn poll_words(&mut self, now: f64, tx: &mut Tx) -> bool {
        let mut dirty = false;
        if let Some(m) = &mut self.words.menu {
            if let Some(reply) = self.words.alts.take() {
                if let Some(a) = reply {
                    m.install(&self.edit.text[m.range.clone()], a)
                } else {
                    self.close_words();
                    return true;
                }
                dirty = true
            }
            if let Some(at) = m.fake_at {
                if now + 0.0001 >= at {
                    m.metaphors = vec!["first light".into(), "the pale edge".into()];
                    m.fake_at = None;
                    dirty = true
                } else {
                    tx.wake_after(Duration::from_secs_f64(at - now));
                }
            }
            if let Some(Some(v)) = self.words.metaphors.take() {
                m.metaphors = v.metaphors;
                dirty = true
            }
        }
        if let Some(at) = self.words.due {
            if now + 0.0001 >= at {
                self.words.due = None;
                let t = &self.edit.text;
                if self.fake.is_some() {
                    self.words.scores = ranges(t)
                        .into_iter()
                        .skip(1)
                        .map(|r| Score {
                            p: if matches!(t[r.clone()].to_lowercase().as_str(), "the" | "a" | "at")
                            {
                                0.5
                            } else {
                                0.01
                            },
                            start: r.start,
                            end: r.end,
                        })
                        .collect();
                    dirty = true
                } else if let Some(e) = self.engine.clone() {
                    self.words
                        .reply
                        .request(t.clone(), move |t| e.post("surprise", json!({"text":t})));
                }
            } else {
                tx.wake_after(Duration::from_secs_f64(at - now));
            }
        }
        if let Some(Some(scores)) = self.words.reply.take() {
            self.words.scores = scores
                .words
                .into_iter()
                .filter(|w| w.start < w.end && self.edit.text.get(w.start..w.end).is_some())
                .collect();
            dirty = true
        }
        dirty
    }
    pub fn preview(&self) -> Option<TextEdit> {
        let m = self.words.menu.as_ref()?;
        if m.selected == 0 {
            return None;
        }
        let mut e = self.edit.clone();
        e.set_selection(m.range.start, m.range.end);
        e.insert(m.value()?);
        Some(e)
    }
    pub fn word_field(&self, mut field: El) -> El {
        if self.words.menu.is_none() {
            // Keep the debug panel's controls independent of the field's link focus.
            if !self.debug || self.words.pointer_inside {
                for r in ranges(&self.edit.text) {
                    let id = format!("{}:{}", r.start, r.end);
                    field = field.link(rune::Link::new(r, id))
                }
            }
            field = field
                .on_link(State::open_word)
                .on_link_hover(|s: &mut State, _, rect, tx| {
                    s.words.hover = if tx.pressing() { None } else { rect };
                    tx.instant()
                });
            for w in &self.words.scores {
                let mut mark = rune::TextHighlight::new(w.start..w.end, Color::TRANSPARENT)
                    .key(format!("score-{}", w.start))
                    .pad(0.)
                    .vpad(0.);
                if w.p > 0.2 {
                    mark = mark.color(ink("#5C5C5C"))
                }
                field = field.text_highlight(mark)
            }
        }
        if let Some(m) = &self.words.menu {
            // Track the clicked word through scrolling and preview-induced rewraps.
            let end = m.range.start + m.value().unwrap_or(&self.edit.text[m.range.clone()]).len();
            field = field.text_highlight(
                rune::TextHighlight::new(m.range.start..end, Color::TRANSPARENT)
                    .pad(0.)
                    .vpad(0.)
                    .key("word-anchor"),
            );
        }
        field.on_hover_change(|s: &mut State, over, tx| {
            s.words.pointer_inside = over;
            tx.instant()
        })
    }
    pub fn word_overlays(&self, mut root: El, cx: &mut Cx<State>) -> El {
        let grey = ink("#5C5C5C");
        let index = |s: String| {
            text(s)
                .font(TextStyle::new(9., 400.).mono().lh(10.))
                .color(grey)
        };
        let m = self.words.menu.as_ref();
        let anchor = m.map(|m| cx.window_layout("word-anchor").unwrap_or(m.rect));
        if let Some([x, y, w, h]) = m
            .filter(|m| m.choices.is_empty())
            .and(anchor)
            .or(self.words.hover.filter(|_| m.is_none()))
        {
            let baseline_from_center =
                rune::text::primary_extents(FONT).map_or(6., |(a, d)| (a - d.abs()) * 17. / 2.);
            root = root.child(
                el().key("word-underline")
                    .absolute(x, y + h / 2. + baseline_from_center + 3.)
                    .size(w, 1.)
                    .fill(grey),
            );
        }
        if let Some(m) = m.filter(|m| !m.choices.is_empty()) {
            let [x, y, _, h] = anchor.unwrap_or(m.rect);
            let width = m
                .items()
                .map(|(w, p)| rune::text::advance(w, FONT) + 6. * p.len() as f32 + 2.)
                .fold(0., f32::max);
            let mut list = col()
                .key("word-list")
                .w(width)
                .absolute(x, y + (h + LINE) / 2.)
                .fill(Color::BLACK)
                .preserve_focus_on_press(true);
            for (i, (w, p)) in m.items().enumerate() {
                if i == m.choices.len() {
                    list = list.child(el().h(LINE))
                }
                list = list.child(
                    el().w_full()
                        .h(LINE)
                        .key(format!("choice-{i}"))
                        .preserve_focus_on_press(true)
                        .on_press_tx(move |s: &mut State, tx| {
                            if let Some(m) = &mut s.words.menu {
                                m.selected = i;
                                s.keep_word(tx)
                            }
                        })
                        .child(
                            text(w.to_owned())
                                .font(FONT)
                                .color(if i == m.selected {
                                    ink("#E6E6E6")
                                } else {
                                    grey
                                })
                                .key(format!("label-{i}")),
                        )
                        .child(
                            index(p.into())
                                .key(format!("index-{i}"))
                                .absolute(rune::text::advance(w, FONT), 0.),
                        ),
                );
            }
            root = root.child(list);
        }
        if m.is_none() {
            for w in &self.words.scores {
                if let Some([x, y, width, h]) = cx.window_layout(&format!("score-{}", w.start)) {
                    root = root.child(
                        index(percent(w.p))
                            .key(format!("surprise-{}", w.start))
                            .absolute(x + width, y + h / 2. - 17.),
                    );
                }
            }
        }
        root
    }
    pub fn outside(&mut self, x: f32, y: f32, list: Option<Rect>, tx: &mut Tx) {
        if self.words.menu.is_some()
            && !list.is_some_and(|[a, b, w, h]| x >= a && x < a + w && y >= b && y < b + h)
        {
            self.close_words();
            tx.instant()
        }
    }
}
