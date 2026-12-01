//! The generic agent index and its interlinear review row.
use super::*;
use crate::provenance::Seal;
use std::{ops::Range, path::Path};

pub const INDEX: TextStyle = TextStyle::new(9., 400.).mono().lh(10.);
const SMALL: TextStyle = TextStyle::new(12., 400.).mono().lh(20.);

pub struct Seals {
    previous: String,
    spans: Vec<Seal>,
    open: Option<usize>,
}

impl Seals {
    pub fn load(path: &Path, text: &str) -> Self {
        let spans = path.canonicalize().ok().map_or_else(Vec::new, |path| {
            provenance::load(&provenance::path(&storage::home(), &path), text)
        });
        Self {
            previous: text.into(),
            spans,
            open: None,
        }
    }

    pub fn snapshot(&self) -> Vec<Seal> {
        self.spans.clone()
    }

    pub fn close(&mut self) -> bool {
        self.open.take().is_some()
    }

    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    pub fn changed(&mut self, edit: &TextEdit, selection: (usize, usize)) {
        self.close();
        let old = &self.previous;
        let new = &edit.text;
        if !self.spans.is_empty() && old != new {
            let (range, len) = edit_range(old, new, selection, edit.focus);
            let start = range.start;
            provenance::rebase(&mut self.spans, old, range, &new[start..start + len], true);
        }
        self.previous.clone_from(new);
    }

    pub fn contains(&self, range: Range<usize>) -> bool {
        self.spans.iter().any(|seal| {
            seal.runs()
                .any(|r| r.start < range.end && range.start < r.end)
        })
    }
}

fn edit_range(old: &str, new: &str, (a, b): (usize, usize), caret: usize) -> (Range<usize>, usize) {
    // Use the real caret for repeated text. A longest-common-prefix diff alone
    // would, for example, put the first inserted 'a' at the end of 'aaaa'.
    let (a, b) = (a.min(b), a.max(b));
    if let Some(len) = (new.len() + (b - a)).checked_sub(old.len())
        && a + len == caret
        && old.get(..a) == new.get(..a)
        && old.get(b..) == new.get(caret..)
    {
        return (a..b, len);
    }
    if a == b && new.len() < old.len() {
        let n = old.len() - new.len();
        if (caret == b || caret + n == b)
            && old.get(..caret) == new.get(..caret)
            && old.get(caret + n..) == new.get(caret..)
        {
            return (caret..caret + n, 0);
        }
    }
    let prefix = old
        .chars()
        .zip(new.chars())
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len_utf8())
        .sum::<usize>();
    let suffix = old[prefix..]
        .chars()
        .rev()
        .zip(new[prefix..].chars().rev())
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len_utf8())
        .sum::<usize>();
    (prefix..old.len() - suffix, new.len() - prefix - suffix)
}

fn command_name(via: &str) -> &str {
    match via {
        "diffuse_apply" => "tot diffuse",
        "texts_add" => "tot texts add",
        "texts_update" => "tot texts update",
        "prompt_replace" => "tot prompt replace",
        _ => "tot",
    }
}

fn local_time(utc: time::OffsetDateTime) -> time::OffsetDateTime {
    time::UtcOffset::local_offset_at(utc)
        .ok()
        .and_then(|offset| utc.checked_to_offset(offset))
        .unwrap_or(utc)
}

fn seal_time(stamp: time::OffsetDateTime, today: time::Date) -> String {
    let clock = format!("{:02}:{:02}", stamp.hour(), stamp.minute());
    if stamp.date() == today {
        clock
    } else {
        format!("{} {clock}", stamp.date())
    }
}

impl State {
    fn pick_seal(&mut self, i: usize, tx: &mut Tx) {
        if self.edit.is_composing() || i >= self.seals.spans.len() {
            return;
        }
        let was_open = self.seals.open == Some(i);
        self.close_words();
        self.leave_diffuse();
        self.clear(Outcome::Deviated, Some(tx.clock()));
        self.seals.open = (!was_open).then_some(i);
        tx.instant();
    }

    fn resolve_seal(&mut self, restore: bool, tx: &mut Tx) {
        let Some(i) = self.seals.open.take() else {
            return;
        };
        let seal = self.seals.spans.remove(i);
        if restore {
            self.edit.undo_group(|edit| {
                edit.set_selection(seal.from, seal.to);
                edit.insert(&seal.was);
            });
            self.changed(tx);
            self.clear(Outcome::Deviated, Some(tx.clock()));
        } else {
            self.save_snapshot();
        }
        tx.instant();
    }

    fn seal_anchor(&self, seal: &Seal) -> Option<Range<usize>> {
        let run = seal.runs().last()?;
        let (off, c) = self.edit.text[run.clone()]
            .char_indices()
            .rfind(|(_, c)| !c.is_whitespace())?;
        Some(run.start + off..run.start + off + c.len_utf8())
    }

    pub fn seal_field(&self, mut field: El, map: &choice_layout::Projection) -> El {
        if self.edit.is_composing() {
            return field;
        }
        for (i, seal) in self.seals.spans.iter().enumerate() {
            if self.seals.open == Some(i) {
                for range in seal.runs().filter_map(|r| map.unchanged(r)) {
                    field = field.text_highlight(
                        rune::TextHighlight::new(range, ink("#2A2A2A"))
                            .pad(0.)
                            .vpad(0.),
                    );
                }
            }
            if let Some(range) = self.seal_anchor(seal).and_then(|r| map.unchanged(r)) {
                field = choice_layout::marker(field, range, &format!("seal-anchor-{i}"));
            }
        }
        field
    }

    pub fn seal_indices(&self, mut root: El, cx: &mut Cx<State>) -> El {
        if !self.edit.is_composing() {
            let height = cx.layout_size("ground").map_or(720., |size| size[1]);
            for i in 0..self.seals.spans.len() {
                if let Some([x, y, w, h]) = cx.window_layout(&format!("seal-anchor-{i}")) {
                    let y = y + h / 2. - 17.;
                    if (32.0..height).contains(&y) {
                        root = root.child(
                            el().key(format!("seal-{i}"))
                                .absolute(x + w + 1., y)
                                .size(12., 13.)
                                .role("button")
                                .label_static("Review agent edit")
                                .cursor(rune::Cursor::Pointer)
                                .preserve_focus_on_press(true)
                                .on_press_tx(move |s: &mut State, tx| s.pick_seal(i, tx))
                                .child(text("A").font(INDEX).color(ink("#5C5C5C"))),
                        );
                    }
                }
            }
        }
        root
    }

    pub fn seal_choice(
        &self,
        width: f32,
        left: f32,
        cx: &mut Cx<State>,
    ) -> Option<(choice_layout::Gap, El)> {
        let i = self.seals.open?;
        let seal = &self.seals.spans[i];
        if self.edit.is_composing() {
            return None;
        }
        let at = choice_layout::after_paragraph(&self.edit.text, self.seal_anchor(seal)?.start);
        let stamp = local_time(time::OffsetDateTime::from_unix_timestamp(seal.at as i64).ok()?);
        let today = local_time(time::OffsetDateTime::now_utc()).date();
        let header = format!(
            "A · {} · {}",
            command_name(&seal.via),
            seal_time(stamp, today)
        );
        let before = format!("before: {}", seal.was);
        let left = cx
            .window_layout(&format!("seal-anchor-{i}"))
            .map_or(0., |r| r[0] - left);
        let preferred = (rune::text::advance(&header, SMALL) + 52.)
            .max(rune::text::advance(&before, SMALL))
            .ceil();
        let left = left.clamp(0., (width - preferred).max(0.));
        let width = width - left;
        let header_width =
            (rune::text::advance(&header, SMALL).ceil() + 1.).min((width - 52.).max(1.));
        let header_h = rune::text::measure(&header, &[], SMALL, Some(header_width)).1;
        let before_h = rune::text::measure(&before, &[], SMALL, Some(width)).1;
        let height = 4. + header_h + before_h + 8.;
        let copy = |value: String| text(value).font(SMALL).color(ink("#5C5C5C")).wrap();
        // Geist Mono has neither symbol. Draw the two outlines at the row’s
        // text size instead of letting the renderer substitute missing glyphs.
        let button = |label, key, restore| {
            let ink = ink("#E6E6E6");
            let shape = if restore {
                let arc: Vec<_> = (0..=18)
                    .map(|i| {
                        let angle = (285. + 310. * i as f32 / 18.).to_radians();
                        [6. + 4. * angle.cos(), 6. + 4. * angle.sin()]
                    })
                    .collect();
                rune::Shape::new().stroke(arc, 1., ink).stroke(
                    vec![[5.5, 2.], [2.4, 2.], [2.4, 5.]],
                    1.,
                    ink,
                )
            } else {
                rune::Shape::new().stroke(vec![[2., 6.], [5., 9.], [10., 3.]], 1., ink)
            };
            el().key(key)
                .size(22., 20.)
                .role("button")
                .label_static(label)
                .cursor(rune::Cursor::Pointer)
                .preserve_focus_on_press(true)
                .on_press_tx(move |s: &mut State, tx| s.resolve_seal(restore, tx))
                .center()
                .child(rune::canvas(shape).size(12., 12.))
        };
        let len = before.len();
        let list = col()
            .key("seal-list")
            .absolute(left, 4.)
            .w(width)
            .preserve_focus_on_press(true)
            .child(
                row()
                    .gap(4.)
                    .child(copy(header).w(header_width).key("seal-meta"))
                    .child(button("Take ownership", "seal-keep", false))
                    .child(button("Restore previous text", "seal-restore", true)),
            )
            .child(
                copy(before)
                    .w(width)
                    .strike("before: ".len(), len, None)
                    .key("seal-before"),
            );
        Some((choice_layout::Gap::new(&self.edit.text, at, height), list))
    }
}
