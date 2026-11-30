//! Temporary display space for an in-flow choice list. The real `TextEdit` never
//! contains the spacer or the preview: saving, undo and normal typing use the draft.
use super::*;
use std::{cell::RefCell, ops::Range};

const ANIMATION: f64 = 0.16;
thread_local! {
    static SHAPER: RefCell<rune::text::TextSystem> = RefCell::new(rune::text::TextSystem::new(FONTS, FAMILIES));
}

pub fn after_paragraph(text: &str, byte: usize) -> usize {
    let mut at = byte;
    for line in text[byte..].split_inclusive('\n') {
        // The first item may be the trailing fragment of a nonempty line.
        if (at > byte || byte == 0 || text[..byte].ends_with('\n')) && line.trim().is_empty() {
            return at;
        }
        at += line.len();
    }
    at
}

pub fn after_line(text: &str, spans: &[Span], byte: usize, width: f32, scale: f32) -> usize {
    // Shape only the hard line containing the anchor, using the same greedy wrap
    // as the monospaced editor. A soft line's end is the following line's start.
    let start = text[..byte].rfind('\n').map_or(0, |i| i + 1);
    let end = text[byte..].find('\n').map_or(text.len(), |i| byte + i + 1);
    let spans: Vec<_> = spans
        .iter()
        .filter_map(|s| clip_span(s, start..end))
        .collect();
    SHAPER.with_borrow_mut(|shaper| {
        shaper
            .layout_rich(
                &text[start..end],
                &spans,
                FONT,
                scale,
                Some(width * scale + 1. / 256.),
            )
            .lines()
            .find(|l| l.text_range().contains(&(byte - start)))
            .map_or(end, |l| start + l.text_range().end)
    })
}

fn clip_span(span: &Span, range: Range<usize>) -> Option<Span> {
    let a = (span.start as usize).max(range.start);
    let b = (span.end as usize).min(range.end);
    (a < b).then(|| Span {
        start: (a - range.start) as u32,
        end: (b - range.start) as u32,
        ..span.clone()
    })
}

#[derive(Clone, Copy)]
pub struct Gap {
    at: usize,
    prefix: usize,
    suffix: usize,
    height: f32,
}

impl Gap {
    pub fn new(text: &str, at: usize, height: f32) -> Self {
        let prefix = usize::from(!text[..at].ends_with('\n') || at == 0);
        let suffix = usize::from(at < text.len() || text.ends_with('\n'));
        Self {
            at,
            prefix,
            suffix,
            height,
        }
    }

    fn len(self) -> usize {
        self.prefix + '·'.len_utf8() + self.suffix
    }

    pub fn byte(self, at: usize) -> usize {
        if at < self.at { at } else { at + self.len() }
    }

    fn range(self, r: Range<usize>) -> [Range<usize>; 2] {
        let split = self.at.clamp(r.start, r.end);
        [r.start..split, self.byte(split)..self.byte(r.end)]
    }

    pub fn unmap(self, at: usize) -> usize {
        if at < self.at {
            at
        } else {
            at.saturating_sub(self.len()).max(self.at)
        }
    }

    pub fn font(self) -> TextStyle {
        // Parley's base strut is the minimum for every line. For a gap shorter
        // than a body line, use a small strut and give every authored byte its
        // original size. Span line heights scale with that same font ratio.
        let height = self.height.clamp(1., LINE);
        TextStyle {
            size: height * FONT.size / LINE,
            line_height: height,
            ..FONT
        }
    }

    pub fn show(self, edit: &mut TextEdit, spans: &mut Vec<Span>) {
        let space = match (self.prefix, self.suffix) {
            (0, 0) => "·",
            (0, _) => "·\n",
            (_, 0) => "\n·",
            _ => "\n·\n",
        };
        let (a, b) = (edit.anchor, edit.focus);
        edit.set_selection(self.at, self.at);
        edit.insert(space);
        // A preview's selection ending at the gap stays on the upstream side.
        let map = |at| {
            if at == self.at && (self.suffix == 0 || (a != b && at == a.max(b))) {
                at
            } else {
                self.byte(at)
            }
        };
        edit.set_selection(map(a), map(b));
        *spans = spans
            .iter()
            .flat_map(|s| {
                self.range(s.start as usize..s.end as usize)
                    .into_iter()
                    .filter(|r| !r.is_empty())
                    .map(|r| Span {
                        start: r.start as u32,
                        end: r.end as u32,
                        ..s.clone()
                    })
            })
            .collect();
        let at = self.at + self.prefix;
        let end = self.at + self.len();
        if self.height < LINE {
            spans.extend([
                Span::new(0, at).size(FONT.size),
                Span::new(end, edit.text.len()).size(FONT.size),
            ]);
        }
        spans.push(
            Span::new(at, end)
                .size(self.height.max(1.) / LINE * FONT.size)
                .color(Color::TRANSPARENT),
        );
    }

    pub fn place(self, content: El, list: El, cx: &mut Cx<State>) -> El {
        let Some([_, gy, _, gh]) = cx.window_layout("choice-gap") else {
            return content;
        };
        let Some([_, ey, w, _]) = cx.window_layout("editor") else {
            return content;
        };
        content.child(
            el().key("choice-space")
                .absolute(0., gy - ey)
                .size(w, gh)
                .clip_rounded(0.)
                .child(list),
        )
    }

    pub fn mark(self, field: El) -> El {
        marker(
            field,
            self.at + self.prefix..self.at + self.len() - self.suffix,
            "choice-gap",
        )
    }
}

pub fn marker(field: El, range: Range<usize>, key: &str) -> El {
    field.text_highlight(
        rune::TextHighlight::new(range, Color::TRANSPARENT)
            .key(key)
            .pad(0.)
            .vpad(0.),
    )
}

/// Translate displayed bytes back into the draft. A click in a replacement maps
/// to the same relative byte, clamped to the original span and a UTF-8 boundary.
#[derive(Clone)]
pub struct Projection {
    pub replacement: Option<(Range<usize>, usize)>,
    pub gap: Option<Gap>,
}

impl Projection {
    pub fn unchanged(&self, r: Range<usize>) -> Option<Range<usize>> {
        let r = if let Some((replaced, len)) = &self.replacement {
            if r.end <= replaced.start {
                r
            } else if r.start >= replaced.end {
                r.start - replaced.len() + len..r.end - replaced.len() + len
            } else {
                return None;
            }
        } else {
            r
        };
        self.preview(r)
    }

    pub fn preview(&self, r: Range<usize>) -> Option<Range<usize>> {
        if let Some(gap) = self.gap {
            if r.start < gap.at && r.end > gap.at {
                return None;
            }
            if r.start >= gap.at {
                return Some(gap.byte(r.start)..gap.byte(r.end));
            }
        }
        Some(r)
    }

    fn to_draft(&self, at: usize) -> usize {
        let at = self.gap.map_or(at, |gap| gap.unmap(at));
        let Some((r, len)) = &self.replacement else {
            return at;
        };
        if at < r.start {
            at
        } else if at < r.start + len {
            at.min(r.end)
        } else {
            at - len + r.len()
        }
    }
}

// Rune edits through State::edit, but pointer hits come from the presented
// field. While projected, handle that hit explicitly so display bytes cannot
// leak into the draft selection. The choices themselves are painted above this.
pub fn click_layer(content: El, cx: &mut Cx<State>, map: Projection) -> El {
    let Some([_, _, w, h]) = cx.window_layout("editor") else {
        return content;
    };
    content.child(
        el().key("preview-hit")
            .absolute(0., 0.)
            .size(w, h)
            .cursor(rune::Cursor::Text)
            .preserve_focus_on_press(true)
            .a11y_hidden()
            .on_drag(move |_: &mut State, d, tx| {
                if d.phase != rune::Phase::Down || tx.button() != rune::PointerButton::Primary {
                    return;
                }
                let map = map.clone();
                let [x, y] = d.window_point();
                let shift = tx.mods().shift;
                tx.text_offset_at("editor", x, y, move |s: &mut State, at, tx| {
                    if let Some(at) = at {
                        s.close_words();
                        s.leave_diffuse();
                        let at = s
                            .edit
                            .text
                            .floor_char_boundary(map.to_draft(at).min(s.edit.text.len()));
                        let anchor = if shift { s.edit.anchor } else { at };
                        s.edit.break_history_group();
                        s.edit.set_selection(anchor, at);
                        s.editor_selection(tx);
                        tx.instant();
                    }
                });
            }),
    )
}

// Once a key dismisses a preview, spatial navigation uses the draft's own
// layout, not the preview's bytes or its temporary extra line.
pub fn draft_key(s: &mut State, k: &KeyEvent, width: f32, tx: &mut Tx) -> bool {
    if s.edit.is_composing() {
        return false;
    }
    if !matches!(
        k.key,
        Key::Left
            | Key::Right
            | Key::Up
            | Key::Down
            | Key::Home
            | Key::End
            | Key::Backspace
            | Key::Delete
    ) && !k
        .control_binding()
        .is_some_and(|c| matches!(c, 'a' | 'e' | 'b' | 'f' | 'p' | 'n' | 'k'))
    {
        return false;
    }
    let scale = tx.scale();
    let layout = SHAPER.with_borrow_mut(|shaper| {
        shaper.layout_rich(
            &s.edit.text,
            &s.spans,
            FONT,
            scale,
            Some(width * scale + 1. / 256.),
        )
    });
    let before = s.edit.text.len();
    s.edit.key(k, Some(&layout));
    if s.edit.text.len() != before {
        s.changed(tx);
    } else {
        s.editor_selection(tx);
    }
    tx.instant();
    true
}

#[derive(Default)]
pub struct Reveal {
    progress: f32,
    last: Option<f64>,
}

impl Reveal {
    pub fn poll(&mut self, open: bool, now: f64, tx: &mut Tx) -> bool {
        let target = if open { 1. } else { 0. };
        if self.progress == target {
            self.last = None;
            return false;
        }
        let dt = self
            .last
            .replace(now)
            .map_or(0., |last| (now - last).max(0.));
        let before = self.progress;
        let step = (dt / ANIMATION) as f32;
        self.progress = if open {
            (before + step).min(1.)
        } else {
            (before - step).max(0.)
        };
        tx.wake_after(Duration::from_secs_f64(1. / 60.));
        before != self.progress
    }

    pub fn fraction(&self) -> f32 {
        1. - (1. - self.progress).powi(2)
    }
}
