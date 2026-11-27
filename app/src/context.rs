use crate::{FONT, Outcome, State, engine, ink};
use rune::{Color, El, KeyEvent, Latest, ScrollSpec, TextStyle, Tx, col, el, row, text};

#[derive(serde::Deserialize)]
pub struct Context {
    voice_text: String,
    model: String,
    parts: [Piece; 3],
}

#[derive(serde::Deserialize)]
pub struct Piece {
    chars: usize,
    tokens: Option<usize>,
}

#[derive(Default)]
pub struct Inspector {
    pub open: bool,
    pub reply: Latest<Option<Context>>,
    // None while waiting, Some(None) when inspection is unavailable.
    snapshot: Option<Option<Context>>,
}

impl State {
    fn toggle_context(&mut self, tx: &mut Tx) {
        if self.edit.is_composing() {
            return;
        }
        self.inspector.open = !self.inspector.open;
        if self.inspector.open {
            self.finish_word_press(Outcome::Deviated);
            self.clear(Outcome::Superseded, Some(tx.clock()));
            self.close_words();
            self.inspector.snapshot = None;
            if !self.model_busy {
                self.request_context();
            }
        } else {
            self.inspector.reply.cancel();
            self.inspector.snapshot = None;
            self.needs_focus = true;
            self.follow_caret = true;
            self.active_at = tx.clock();
        }
        tx.settle();
    }

    pub fn context_key(&mut self, key: &KeyEvent, tx: &mut Tx) -> bool {
        if key.is_command('i') && !key.mods.shift && !key.mods.alt && !key.mods.ctrl {
            self.toggle_context(tx);
            return true;
        }
        false
    }

    pub fn request_context(&mut self) {
        let prefix = &self.edit.text[..self.edit.focus];
        if let Some(engine) = self.engine.clone() {
            self.inspector
                .reply
                .request(engine::prefix(prefix), move |text| {
                    engine.post("context", serde_json::json!({"text": text}))
                });
        } else {
            self.inspector.snapshot = Some(None);
        }
    }

    pub fn poll_context(&mut self) -> bool {
        if let Some(reply) = self.inspector.reply.take() {
            self.inspector.snapshot = Some(reply);
            true
        } else {
            false
        }
    }

    pub fn context_dot(&self, width: f32) -> El {
        let (label, color) = if self.inspector.open {
            ("Return to writing", Color::BLACK)
        } else {
            ("Inspect Tab context", ink("#E6E6E6"))
        };
        el().key("context-dot")
            .role("button")
            .label_static(label)
            .size(32., 32.)
            .absolute(width - 40., 8.)
            .center()
            .child(el().key("context-mark").size(8., 8.).radius(4.).fill(color))
            .on_press_tx(State::toggle_context)
    }
}

pub fn view(s: &State, w: f32, left: f32, measure: f32, titlebar: El) -> El {
    let available = (w - left - 32.).max(1.);
    let mut page = col().pl(left).pt(112.).pb(56.);
    match &s.inspector.snapshot {
        Some(Some(c)) => {
            page = page.child(graph(c, available.min(64. * 12.))).child(
                text(if c.voice_text.is_empty() {
                    "—".into()
                } else {
                    c.voice_text.clone()
                })
                .key("context-voice-text")
                .font(FONT)
                .color(ink("#1A1A1A"))
                .w(measure)
                .mt(56.)
                .wrap(),
            );
        }
        status => {
            page = page.child(
                text(if status.is_none() {
                    "…"
                } else {
                    "context unavailable"
                })
                .key("context-status")
                .font(FONT)
                .color(ink("#5C5C5C")),
            );
        }
    }
    col()
        .key("ground")
        .w_full()
        .h_full()
        .fill(Color::WHITE)
        .child(
            col()
                .key("context-view")
                .w_full()
                .h_full()
                .scroll(ScrollSpec::default())
                .child(page),
        )
        .child(titlebar)
        .child(s.context_dot(w))
}

fn graph(c: &Context, width: f32) -> El {
    let labels = ["voice", "* * *", "draft", "model", "ghost"];
    let has_tokens = c.parts.iter().all(|p| p.tokens.is_some());
    let shares = c.parts.each_ref().map(|p| {
        if has_tokens {
            p.tokens.unwrap_or(0)
        } else {
            p.chars
        }
    });
    let total = shares.iter().sum::<usize>().max(1) as f32;
    let arrow = (width * 0.06).min(36.);
    let station = (width - 4. * arrow) / 5.;
    let font = TextStyle::new(12., 400.).mono().lh(20.);
    let mut chain = row().key("context-graph").w(width);
    for (i, label) in labels.into_iter().enumerate() {
        let tone = if shares.get(i) == Some(&0) || i == 4 {
            "#5C5C5C"
        } else {
            "#1A1A1A"
        };
        let mut node = col().w(station).child(
            text(label)
                .key(format!("context-node-{i}"))
                .font(font)
                .color(ink(tone)),
        );
        if let Some(&share) = shares.get(i) {
            let track = (station - 8.).max(0.);
            node = node.child(
                el().w(track).h(4.).mt(8.).fill(ink("#E6E6E6")).child(
                    el().key(format!("context-share-{i}"))
                        .w(track * share as f32 / total)
                        .h(4.)
                        .fill(Color::BLACK),
                ),
            );
        } else if i == 3 {
            node = node.help(&c.model);
        }
        if i != 0 {
            chain = chain.child(text("→").font(font).color(ink("#5C5C5C")).w(arrow));
        }
        chain = chain.child(node);
    }
    chain
}
