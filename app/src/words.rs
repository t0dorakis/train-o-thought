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
    selected: usize,
    message: Option<String>,
    download: Option<engine::Download>,
}
impl Menu {
    fn has_list(&self) -> bool {
        !self.choices.is_empty() || self.download.is_some()
    }

    fn list(&self, anchor: f32, width: f32) -> (f32, El) {
        let small = TextStyle::new(12., 400.).mono().lh(20.);
        let index = TextStyle::new(9., 400.).mono().lh(10.);
        let grey = ink("#5C5C5C");
        let sizes: Vec<_> = self
            .choices
            .iter()
            .map(|(w, p)| {
                let p = if p.is_empty() {
                    0.
                } else {
                    rune::text::advance(p, index).ceil() + 2.
                };
                (
                    (rune::text::advance(choice_label(w), small).ceil() + p).min(width),
                    p,
                )
            })
            .collect();
        let total = sizes.iter().map(|(w, _)| w + 14.).sum::<f32>() - 14.;
        let left = anchor.clamp(0., (width - total).max(0.));
        let mut list = col()
            .key("word-list")
            .absolute(left, 0.)
            .w(width - left)
            .preserve_focus_on_press(true);
        let mut y = 4.;
        if let Some(msg) = &self.message {
            let h = rune::text::measure(msg, &[], small, Some(width - left)).1;
            list = list.child(
                text(msg.clone())
                    .key("grammar-message")
                    .font(small)
                    .color(grey)
                    .absolute(0., y)
                    .w_full()
                    .wrap(),
            );
            y += h;
        }
        let mut x = 0.;
        for (i, ((w, p), (size, pw))) in self.choices.iter().zip(sizes).enumerate() {
            if x > 0. && left + x + size > width {
                x = 0.;
                y += 20.;
            }
            let mut choice = el()
                .absolute(x, y)
                .size(size, 20.)
                .key(format!("choice-{i}"))
                .preserve_focus_on_press(true)
                .on_press_tx(move |s: &mut State, tx| {
                    if let Some(m) = &mut s.words.menu {
                        m.selected = i;
                        s.keep_word(Cue::WordPick, tx);
                    }
                })
                .child(
                    text(choice_label(w).to_owned())
                        .font(small)
                        .w((size - pw).max(1.))
                        .truncate()
                        .color(if i == self.selected {
                            ink("#E6E6E6")
                        } else {
                            grey
                        })
                        .key(format!("label-{i}")),
                );
            if !p.is_empty() {
                choice = choice.child(
                    text(p.clone())
                        .font(index)
                        .color(grey)
                        .key(format!("index-{i}"))
                        .absolute(size - pw + 1., 0.),
                );
            }
            list = list.child(choice);
            x += size + 14.;
        }
        let height = y + 28.;
        (height, list.h(height))
    }

    fn value(&self) -> Option<&str> {
        self.choices.get(self.selected).map(|(w, _)| w.as_str())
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
fn choice_label(value: &str) -> &str {
    if value.is_empty() { "remove" } else { value }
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
// Surprise labels: whole percents only. Anything under one percent reads "<1%".
fn likelihood(p: f64) -> String {
    if p < 0.01 {
        "<1%".into()
    } else {
        format!("{:.0}%", p * 100.)
    }
}
pub(crate) fn ranges(s: &str) -> Vec<Range<usize>> {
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
    reveal: choice_layout::Reveal,
    last_gap: Option<(usize, f32)>,
    closed_height: f32,
    hover: Option<Rect>,
    // Rune's textbox moves the caret on down, and resolves its link index on up.
    // Keep the prior line's link table stable through that click.
    press_focus: Option<usize>,
    alts: Latest<Option<Result<Alternatives, engine::Download>>>,
    surprise: bool,
    due: Option<f64>,
    scores: Vec<Score>,
    reply: Latest<Option<Scores>>,
}
impl State {
    pub fn setup_words(&mut self, w: rune::Waker) {
        self.words.alts.set_waker(w.clone());
        self.words.reply.set_waker(w);
    }
    pub fn toggle_grammar(&mut self, tx: &mut Tx) {
        self.close_words();
        self.grammar.toggle(tx.clock());
        self.sound.play(Cue::toggle(self.grammar.enabled));
        self.inspector.prefs.grammar = self.grammar.enabled;
        self.inspector.persist();
        if self.grammar.enabled {
            self.read_settings();
        }
        tx.instant();
    }
    pub fn restore_surprise(&mut self, on: bool) {
        self.words.surprise = on;
        self.words.due = on.then_some(0.);
    }
    pub fn set_surprise(&mut self, on: bool, tx: &mut Tx) {
        self.sound.play(Cue::toggle(on));
        self.words.surprise = on;
        self.words_changed(tx.clock());
        self.words.due = on.then_some(tx.clock());
        self.inspector.prefs.surprise = on;
        self.inspector.persist();
        tx.instant();
    }
    pub fn record_grammar_press(&mut self) {
        self.words.press_focus = self.grammar.enabled.then_some(self.edit.focus);
    }
    pub fn grammar_selection(&self, focus: usize) -> bool {
        self.words.press_focus.is_some_and(|old| {
            self.grammar.marks.iter().any(|m| {
                (m.range.contains(&focus) || m.range.end == focus)
                    && !grammar::at_caret(&m.range, old)
            })
        })
    }
    pub fn close_grammar_menu(&mut self) {
        if self
            .words
            .menu
            .as_ref()
            .is_some_and(|m| m.message.is_some())
        {
            self.close_words();
        }
    }
    pub fn close_words(&mut self) {
        self.words.menu = None;
        self.words.press_focus = None;
        self.words.hover = None;
        self.words.alts.cancel();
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
        let (grammar, id) = id
            .strip_prefix("grammar:")
            .map_or((false, id), |id| (true, id));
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
        let t = &self.edit.text;
        let quiet_focus = self.words.press_focus.unwrap_or(self.edit.focus);
        let (a, b, grammar) = if grammar && grammar::at_caret(&(a..b), quiet_focus) {
            // An invisible mark must not intercept normal word choice at the caret.
            let focus = self.edit.focus;
            let Some(r) = ranges(t)
                .into_iter()
                .find(|r| r.start <= focus && focus <= r.end)
            else {
                return;
            };
            (r.start, r.end, false)
        } else {
            (a, b, grammar)
        };
        self.finish_word_press(Outcome::Superseded);
        self.clear(Outcome::Superseded, Some(tx.clock()));
        self.close_words();
        let t = &self.edit.text;
        let Some(word) = t.get(a..b) else { return };
        let mut m = Menu {
            range: a..b,
            rect,
            choices: vec![],
            selected: 0,
            message: None,
            download: None,
        };
        if grammar {
            let Some(mark) = self.grammar.marks.iter().find(|m| m.range == (a..b)) else {
                return;
            };
            m.message = Some(mark.message.clone());
            m.choices
                .extend(mark.fixes.iter().cloned().map(|fix| (fix, String::new())));
            m.selected = m.choices.len(); // open on the unchanged original
            m.choices.push((word.into(), String::new()));
        } else if self.fake.is_some() {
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
        } else if self.engine.is_some() {
            self.request_word(a..b);
        } else {
            return;
        }
        self.sound.play(Cue::Word);
        self.words.menu = Some(m);
        tx.request_poll();
        tx.instant();
    }
    fn request_word(&mut self, range: Range<usize>) {
        if let Some(engine) = self.engine.clone() {
            let t = &self.edit.text;
            let body = json!({"before":&t[..range.start],"word":&t[range.clone()],"after":&t[range.end..]});
            self.words
                .alts
                .request(body, move |b| engine.alternatives(b));
        }
    }
    pub fn resume_word(&mut self, id: &str, tx: &mut Tx) {
        if let Some(menu) = &mut self.words.menu
            && menu
                .download
                .as_ref()
                .is_some_and(|download| download.id == id)
        {
            menu.download = None;
            let range = menu.range.clone();
            self.request_word(range);
            if self.words.surprise {
                self.words.due = Some(tx.clock());
            }
        }
    }
    fn keep_word(&mut self, cue: Cue, tx: &mut Tx) {
        if let Some(m) = self.words.menu.take()
            && let Some(w) = m.value()
        {
            self.sound.play(cue);
            if w != &self.edit.text[m.range.clone()] {
                self.edit.undo_group(|e| {
                    e.set_selection(m.range.start, m.range.end);
                    e.insert(w)
                });
                self.changed(tx)
            }
        }
        self.close_words();
        tx.focus("editor", false);
        tx.instant();
    }
    pub fn word_key(&mut self, k: &KeyEvent, tx: &mut Tx) -> bool {
        self.words.hover = None;
        self.words.press_focus = None;
        if let Some(m) = &mut self.words.menu {
            tx.request_poll();
            match k.key {
                Key::Down | Key::Up => {
                    if !m.choices.is_empty() {
                        let before = m.selected;
                        m.selected = if m.message.is_some() && k.key == Key::Down {
                            (m.selected + 1) % m.choices.len()
                        } else if k.key == Key::Down {
                            (m.selected + 1).min(m.choices.len() - 1)
                        } else {
                            m.selected.saturating_sub(1)
                        };
                        if m.selected != before {
                            self.sound.play(Cue::WordPick);
                        }
                    }
                    tx.instant();
                    return true;
                }
                Key::Enter => {
                    self.keep_word(Cue::WordKeep, tx);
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
        if k.is_command('g') && !k.mods.shift && !k.mods.alt && !k.mods.ctrl {
            self.toggle_grammar(tx);
            return true;
        }
        if k.is_command('p') && !k.mods.shift && !k.mods.alt {
            self.set_surprise(!self.words.surprise, tx);
            return true;
        }
        false
    }
    pub fn poll_words(&mut self, now: f64, tx: &mut Tx) -> bool {
        let mut dirty = false;
        if let Some(m) = &mut self.words.menu
            && let Some(reply) = self.words.alts.take()
        {
            match reply {
                Some(Ok(a)) => m.install(&self.edit.text[m.range.clone()], a),
                Some(Err(download)) => m.download = Some(download),
                None => {
                    self.close_words();
                    return true;
                }
            }
            dirty = true;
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
        if m.value()? == &self.edit.text[m.range.clone()] {
            return None;
        }
        let mut e = self.edit.clone();
        e.set_selection(m.range.start, m.range.end);
        e.insert(m.value()?);
        Some(e)
    }
    pub fn word_field(&self, mut field: El, map: &choice_layout::Projection) -> El {
        if !self.edit.is_composing() && !self.diffusing() {
            if self.words.menu.is_none() && map.gap.is_none() {
                // Keep link indices stable when the caret moves on pointer-down.
                // open_word distinguishes the visible marks from the one at the caret.
                for mark in &self.grammar.marks {
                    let r = &mark.range;
                    field = field.link(rune::Link::new(
                        r.clone(),
                        format!("grammar:{}:{}", r.start, r.end),
                    ));
                }
                for r in ranges(&self.edit.text) {
                    let id = format!("{}:{}", r.start, r.end);
                    field = field.link(rune::Link::new(r, id))
                }
                field =
                    field
                        .on_link(State::open_word)
                        .on_link_hover(|s: &mut State, id, rect, tx| {
                            let grammar = id.is_some_and(|id| id.starts_with("grammar:"));
                            s.words.hover = if grammar || tx.pressing() { None } else { rect };
                            tx.instant()
                        });
            }
            // Per-glyph geometry keeps multiword marks exact across soft wraps.
            for mark in &self.grammar.marks {
                if self.words.menu.as_ref().is_some_and(|m| {
                    m.range.start < mark.range.end && mark.range.start < m.range.end
                }) {
                    continue;
                }
                for (offset, c) in self.edit.text[mark.range.clone()].char_indices() {
                    let i = mark.range.start + offset;
                    if let Some(r) = map.unchanged(i..i + c.len_utf8()) {
                        field = choice_layout::marker(field, r, &format!("lint-glyph-{i}"));
                    }
                }
            }
            for w in &self.words.scores {
                if self
                    .words
                    .menu
                    .as_ref()
                    .is_some_and(|m| m.range.start < w.end && w.start < m.range.end)
                {
                    continue;
                }
                let Some(r) = map.unchanged(w.start..w.end) else {
                    continue;
                };
                let mut mark = rune::TextHighlight::new(r, Color::TRANSPARENT)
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
            let word = m.value().unwrap_or(&self.edit.text[m.range.clone()]);
            if let Some(r) = map
                .preview(m.range.start..m.range.start + word.len())
                .filter(|r| !r.is_empty())
            {
                field = choice_layout::marker(field, r, "word-anchor");
            }
        }
        field
    }
    pub fn word_overlays(&self, mut root: El, cx: &mut Cx<State>) -> El {
        let grey = ink("#5C5C5C");
        let index = |s: String| {
            text(s)
                .font(TextStyle::new(9., 400.).mono().lh(10.))
                .color(grey)
        };
        let m = self.words.menu.as_ref();
        let quiet = !self.diffusing();
        let baseline =
            rune::text::primary_extents(FONT).map_or(6., |(a, d)| (a - d.abs()) * 17. / 2.);
        if quiet && !self.edit.is_composing() {
            for mark in &self.grammar.marks {
                if grammar::at_caret(&mark.range, self.edit.focus) {
                    continue;
                }
                let mut rows: Vec<Rect> = vec![];
                for (off, _) in self.edit.text[mark.range.clone()].char_indices() {
                    let Some(rect) =
                        cx.window_layout(&format!("lint-glyph-{}", mark.range.start + off))
                    else {
                        continue;
                    };
                    if let Some(last) = rows.last_mut()
                        && last[1] == rect[1]
                    {
                        last[2] = rect[0] + rect[2] - last[0];
                    } else {
                        rows.push(rect);
                    }
                }
                for (line, [x, y, width, h]) in rows.into_iter().enumerate() {
                    let mut dots = el()
                        .key(format!(
                            "grammar-mark-{}-{}-{line}",
                            mark.range.start, mark.range.end
                        ))
                        .absolute(x, y + h / 2. + baseline + 3.)
                        .size(width, 1.);
                    for dx in (0..width as usize).step_by(3) {
                        dots = dots.child(el().absolute(dx as f32, 0.).size(1., 1.).fill(grey));
                    }
                    root = root.child(dots);
                }
            }
        }
        let anchor = m.map(|m| cx.window_layout("word-anchor").unwrap_or(m.rect));
        if let Some([x, y, w, h]) = m
            .filter(|m| m.message.is_none())
            .and(anchor)
            .or(self.words.hover.filter(|_| quiet && m.is_none()))
        {
            root = root.child(
                el().key("word-underline")
                    .absolute(x, y + h / 2. + baseline + 3.)
                    .size(w, 1.)
                    .fill(if m.is_some_and(|m| !m.choices.is_empty()) {
                        ink("#E6E6E6")
                    } else {
                        grey
                    }),
            );
        }
        if quiet {
            let label = TextStyle::new(9., 400.).mono().lh(10.);
            for w in &self.words.scores {
                if let Some([x, y, width, h]) = cx.window_layout(&format!("score-{}", w.start)) {
                    // Center each label over its own word so it never reads as the next word's.
                    let s = likelihood(w.p);
                    let dx = (width - rune::text::advance(&s, label)) / 2.;
                    root = root.child(
                        index(s)
                            .key(format!("surprise-{}", w.start))
                            .absolute(x + dx, y + h / 2. - 17.),
                    );
                }
            }
        }
        if self.words.surprise
            && m.is_none()
            && let Some([x, _, width, _]) = cx.window_layout("editor")
        {
            let caption = "% = how likely the model thought each word was, given the words before it. grey: over 20%";
            let style = TextStyle::new(12., 400.).mono().lh(20.);
            let lines = (rune::text::advance(caption, style) / width.max(1.)).ceil();
            let [w, h] = cx.layout_size("ground").unwrap_or([1080., 720.]);
            let top = h - 24. - 20. * lines;
            // A black band keeps scrolled text from running through the caption.
            root = root.child(
                el().key("surprise-band")
                    .absolute(0., top - 12.)
                    .size(w, h - top + 12.)
                    .fill(Color::BLACK)
                    .child(
                        text(caption)
                            .key("surprise-caption")
                            .font(style)
                            .color(grey)
                            .wrap()
                            .w(width)
                            .absolute(x, 12.),
                    ),
            );
        }
        root
    }
    pub fn word_replacement(&self) -> Option<(Range<usize>, usize)> {
        let m = self.words.menu.as_ref()?;
        Some((m.range.clone(), m.value()?.len()))
    }

    pub fn poll_word_gap(&mut self, now: f64, tx: &mut Tx) -> bool {
        let ready = self.words.menu.as_ref().filter(|m| m.has_list());
        if let Some(m) = ready {
            self.words.last_gap = Some((m.range.start, m.rect[0]));
        }
        self.words.reveal.poll(ready.is_some(), now, tx)
    }

    pub fn word_choice(
        &self,
        shown: &str,
        spans: &[Span],
        left: f32,
        width: f32,
        cx: &mut Cx<State>,
    ) -> Option<(choice_layout::Gap, El)> {
        let m = self.words.menu.as_ref().filter(|m| m.has_list());
        let fraction = if m.is_some_and(|m| m.download.is_some()) {
            1.
        } else if cx.system_reduced_motion() {
            f32::from(m.is_some())
        } else {
            self.words.reveal.fraction()
        };
        if fraction <= 0. || self.edit.is_composing() {
            return None;
        }
        let (at, old_x) = self.words.last_gap?;
        let last = m
            .and_then(Menu::value)
            .and_then(|v| v.char_indices().next_back())
            .map_or(at, |(i, _)| at + i);
        let last = shown.floor_char_boundary(last.min(shown.len()));
        let at = choice_layout::after_line(shown, spans, last, width, cx.env().scale);
        let x = cx.window_layout("word-anchor").map_or(old_x, |r| r[0]);
        let (height, list) = if let Some(m) = m {
            if let Some(download) = &m.download {
                let (mark_w, mark) = self.download_mark(download, "word-download");
                (
                    28.,
                    mark.absolute((x - left).clamp(0., (width - mark_w).max(0.)), 4.),
                )
            } else {
                m.list(x - left, width)
            }
        } else {
            (self.words.closed_height, col())
        };
        let list = list.on_layout_tx(move |s: &mut State, _, tx| {
            s.words.closed_height = height;
            tx.live_only();
        });
        (height > 0.).then(|| (choice_layout::Gap::new(shown, at, height * fraction), list))
    }

    pub fn outside(&mut self, x: f32, y: f32, list: Option<Rect>, tx: &mut Tx) {
        if self.words.menu.is_some()
            && !list.is_some_and(|[a, b, w, h]| x >= a && x < a + w && y >= b && y < b + h)
        {
            self.close_words();
            tx.request_poll();
            tx.instant()
        }
    }
}
