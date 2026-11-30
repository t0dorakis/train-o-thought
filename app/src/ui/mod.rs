//! Small, stateless controls and the settings view.
pub(crate) mod settings;

pub use settings::view;

use crate::ink;
use rune::{Color, Cursor, Drag, El, Key, TextStyle, Tx, col, el, row, text};

pub const FONT: TextStyle = TextStyle::new(12., 400.).mono().lh(20.);
const BOLD: TextStyle = TextStyle::new(12., 700.).mono().lh(20.);
const GLYPH: TextStyle = TextStyle::new(22., 400.).mono().lh(28.);
const PAD: f32 = 12.;
const GAP: f32 = 8.;

pub fn quiet() -> Color {
    ink("#606060")
}
pub fn rule() -> Color {
    ink("#E6E6E6")
}
fn muted() -> Color {
    ink("#999999")
}

pub fn label(value: impl Into<String>, subdued: bool) -> El {
    text(value.into())
        .font(FONT)
        .color(if subdued { quiet() } else { Color::BLACK })
}
/// The same top-left position in both themes, below the native traffic lights.
pub fn back(dark: bool, destination: &'static str) -> El {
    el().key("back")
        .role("button")
        .label_static(destination)
        .focusable(true)
        .cursor(Cursor::Pointer)
        .size(32., 28.)
        .absolute(8., 28.)
        .center()
        .child(label("←", false).key("back-glyph").color(if dark {
            ink("#E6E6E6")
        } else {
            Color::BLACK
        }))
        .on_press_tx(|s: &mut crate::State, tx| {
            s.go_back(tx);
        })
}

fn heading(value: &str) -> El {
    label(value, false).font(BOLD)
}
fn copy(value: impl Into<String>, subdued: bool) -> El {
    label(value, subdued).w_full().wrap()
}

pub fn section(title: &str, help: &str) -> El {
    let mut section = col().w_full().gap(GAP).child(heading(title));
    if !help.is_empty() {
        section = section.child(copy(help, true));
    }
    section
}

pub fn setting_row(title: &str, help: &str, control: El) -> El {
    col()
        .w_full()
        .gap(4.)
        .py(GAP)
        .border_sides([1., 0., 0., 0.], rule())
        .child(label(title, false))
        .child(copy(help, true))
        .child(control)
}

#[derive(Clone, Copy)]
pub enum Button {
    Primary,
    Outline,
    Quiet,
    Inline,
}

pub fn button(value: impl Into<String>, style: Button) -> El {
    themed_button(value, false, style)
}

pub fn themed_button(value: impl Into<String>, subdued: bool, style: Button) -> El {
    let value = value.into();
    let hot = row()
        .items_center()
        .role("button")
        .label(&value)
        .cursor(Cursor::Pointer);
    if matches!(style, Button::Inline) {
        return label(value, subdued).role("button").cursor(Cursor::Pointer);
    }
    let primary = matches!(style, Button::Primary);
    let hot = hot.h(28.).px(GAP).hover_fill(rule());
    let hot = match style {
        Button::Primary => hot.fill(Color::BLACK).hover_fill(ink("#333333")),
        Button::Outline => hot.border(1., Color::BLACK),
        _ => hot,
    };
    hot.child(label(value, false).color(if primary { Color::WHITE } else { Color::BLACK }))
}

pub fn toggle(name: &str, on: bool) -> El {
    el().size(34., 18.)
        .role("switch")
        .checked(on)
        .label(name)
        .border(1., Color::BLACK)
        .cursor(Cursor::Pointer)
        .fill(if on { Color::BLACK } else { Color::WHITE })
        .child(
            el().absolute(if on { 18. } else { 2. }, 2.)
                .size(12., 12.)
                .fill(if on { Color::WHITE } else { muted() }),
        )
}

pub fn segment() -> El {
    row().gap(1.).items_center()
}
pub fn choice(value: impl Into<String>, selected: bool, compact: bool) -> El {
    if compact {
        let choice = label(value, !selected)
            .role("button")
            .cursor(Cursor::Pointer);
        if selected {
            choice.border_sides([0., 0., 1., 0.], Color::BLACK)
        } else {
            choice
        }
    } else {
        button(
            value,
            if selected {
                Button::Primary
            } else {
                Button::Outline
            },
        )
        .checked(selected)
    }
}

fn track(width: f32, height: f32, fraction: f32, color: Color, key: String) -> El {
    el().size(width, height).fill(rule()).child(
        el().key(key)
            .size(width * fraction.clamp(0., 1.), height)
            .fill(color),
    )
}

pub fn progress(key: String, width: f32, fraction: f32) -> El {
    track(width, 3., fraction, Color::BLACK, key)
}

pub fn share_line<S: 'static>(
    key: String,
    width: f32,
    share: f32,
    enabled: bool,
    drag: impl Fn(&mut S, &mut Drag, &mut Tx) + 'static,
    change: impl Fn(&mut S, f32, &mut Tx) + 'static,
) -> El {
    el().key(key.clone())
        .label(format!("Share {:.0}%", share * 100.))
        .role("slider")
        .range_value(f64::from(share), 0.05, 1.)
        .range_step(0.05)
        .focusable(true)
        .size(width, 16.)
        .cursor(Cursor::ResizeEw)
        .child(
            track(
                width,
                3.,
                share,
                if enabled { Color::BLACK } else { muted() },
                format!("{key}-fill"),
            )
            .absolute(0., 7.),
        )
        .on_drag(drag)
        .on_key(move |s: &mut S, event, tx| {
            let delta = match event.key {
                Key::Left | Key::Down => -0.05,
                Key::Right | Key::Up => 0.05,
                _ => return false,
            };
            change(s, (share + delta).clamp(0.05, 1.), tx);
            true
        })
}

fn downloads(entries: Vec<El>) -> El {
    let mut queue = section("Downloads", "One at a time. The rest wait in line.")
        .key("download-queue")
        .border(1., Color::BLACK)
        .px(PAD)
        .py(PAD);
    if entries.is_empty() {
        queue = queue.child(label("Nothing downloading.", true));
    }
    for entry in entries {
        queue = queue.child(entry);
    }
    queue
}

fn feature_card(title: &str, symbol: &str, shortcut: &str, help: &str, example: El) -> El {
    col()
        .gap(GAP)
        .border(1., Color::BLACK)
        .px(PAD)
        .py(PAD)
        .child(label(symbol, false).font(GLYPH))
        .child(col().child(heading(title)).child(copy(shortcut, true)))
        .child(copy(help, false))
        .child(example)
}

fn model_row(symbol: &str, name: &str, details: &str, control: El) -> El {
    col()
        .gap(2.)
        .py(4.)
        .w_full()
        .border_sides([1., 0., 0., 0.], rule())
        .child(
            row()
                .gap(GAP)
                .items_center()
                .child(label(format!("{symbol} {name}"), false).grow(1.).truncate())
                .child(control),
        )
        .child(copy(details, true))
}

fn text_row(title: &str, tokens: El, switch: El, share: El, actions: El) -> El {
    col()
        .w_full()
        .gap(4.)
        .py(GAP)
        .border_sides([1., 0., 0., 0.], rule())
        .child(
            row()
                .gap(GAP)
                .items_center()
                .child(switch)
                .child(label(title, false).grow(1.).truncate())
                .child(tokens),
        )
        .child(share)
        .child(actions)
}

fn preview() -> El {
    col().w_full().px(GAP).py(GAP).fill(Color::BLACK)
}
fn example(line: &str, ghost: &str) -> El {
    let value = format!("{line}{ghost}");
    let span = rune::text::Span::new(line.len(), value.len()).color(muted());
    preview().child(
        label(value, false)
            .color(Color::WHITE)
            .w_full()
            .wrap()
            .spans(vec![span]),
    )
}

pub fn trial_line(seed: El, continuation: El) -> El {
    col().w_full().child(seed).child(continuation)
}
