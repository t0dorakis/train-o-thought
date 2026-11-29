use crate::{Outcome, State, engine, ink, markdown, storage};
use rune::{Color, El, KeyEvent, Latest, TextEdit, Tx, Waker, el};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::BTreeMap, io, path::PathBuf, sync::mpsc, thread};

#[derive(Deserialize)]
pub struct Context {
    pub tokens: Option<usize>,
    pub parts: Vec<Piece>,
}

#[derive(Deserialize)]
pub struct Piece {
    pub kind: String,
    pub path: Option<String>,
    pub tokens: Option<usize>,
}

#[derive(Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub grammar: bool,
    pub sound: bool,
    pub surprise: bool,
    pub positions: BTreeMap<String, [f32; 2]>,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            grammar: false,
            sound: true,
            surprise: false,
            positions: BTreeMap::new(),
        }
    }
}

enum Request {
    Read,
    Rescan,
    Update(Value),
}

struct Draft {
    edit: TextEdit,
    saver: storage::Saver,
    saved: mpsc::Receiver<()>,
}

pub struct Inspector {
    pub open: bool,
    pub settings: Option<engine::Settings>,
    pub snapshot: Option<Context>,
    pub ghost: String,
    pub error: Option<String>,
    pub prefs: Preferences,
    pub share_drag: Option<(String, f32)>,
    pub node_drag: Option<(String, [f32; 2])>,
    pub graph_scroll: std::rc::Rc<std::cell::Cell<f32>>,
    pub restore_graph_scroll: bool,
    preferences_path: Option<PathBuf>,
    draft: Option<Draft>,
    waker: Option<Waker>,
    requests: Option<mpsc::Sender<Request>>,
    replies: Option<mpsc::Receiver<(bool, Option<engine::Settings>)>>,
    worker: Option<thread::JoinHandle<()>>,
    pending: usize,
    context: Latest<Option<Context>>,
    suggestion: Latest<Option<engine::Offer>>,
}

impl Inspector {
    pub fn new(fake: bool) -> Self {
        let preferences_path = (!fake || std::env::var_os("TOT_HOME").is_some())
            .then(|| storage::home().join(".train-o-thought/app.json"));
        let prefs = preferences_path
            .as_ref()
            .and_then(|p| std::fs::read(p).ok())
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        Self {
            preferences_path,
            prefs,
            open: false,
            settings: None,
            snapshot: None,
            ghost: String::new(),
            error: None,
            share_drag: None,
            node_drag: None,
            graph_scroll: Default::default(),
            restore_graph_scroll: false,
            draft: None,
            waker: None,
            requests: None,
            replies: None,
            worker: None,
            pending: 0,
            context: Latest::default(),
            suggestion: Latest::default(),
        }
    }

    pub fn persist(&self) {
        if let Some(path) = &self.preferences_path
            && let Err(e) = storage::save(path, &serde_json::to_vec(&self.prefs).unwrap())
        {
            eprintln!("Saving {}: {e}", path.display());
        }
    }
}

impl Drop for Inspector {
    fn drop(&mut self) {
        self.requests.take();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

impl State {
    pub fn restore_preferences(&mut self) {
        self.grammar.enabled = self.inspector.prefs.grammar;
        self.sound.enable(self.inspector.prefs.sound);
        self.restore_surprise(self.inspector.prefs.surprise);
    }

    pub fn setup_context(&mut self, w: Waker) {
        self.inspector.waker = Some(w.clone());
        self.inspector.context.set_waker(w.clone());
        self.inspector.suggestion.set_waker(w.clone());
        if let Some(engine) = self.engine.clone() {
            let (send, requests) = mpsc::channel();
            let (replies, receive) = mpsc::channel();
            self.inspector.requests = Some(send);
            self.inspector.replies = Some(receive);
            // Preserve mutation order and drain queued rescans on quit.
            self.inspector.worker = Some(thread::spawn(move || {
                for request in requests {
                    let rescanned = matches!(request, Request::Rescan);
                    let reply = match request {
                        Request::Read => engine.settings(),
                        Request::Rescan => engine.post("rescan", json!({})),
                        Request::Update(value) => engine.post("settings", value),
                    };
                    let _ = replies.send((rescanned, reply));
                    w();
                }
            }));
        }
        if self.grammar.enabled && self.engine.is_some() {
            self.enqueue(Request::Read);
        }
    }

    pub fn settings_pending(&self) -> bool {
        self.inspector.pending > 0
    }

    fn enqueue(&mut self, request: Request) {
        if let Some(send) = &self.inspector.requests {
            if send.send(request).is_ok() {
                self.inspector.pending += 1;
            }
        } else {
            self.inspector.error = Some("context unavailable".into());
        }
    }

    pub fn update_setting(&mut self, value: Value, tx: &mut Tx) {
        self.enqueue(Request::Update(value));
        self.inspector.context.cancel();
        self.inspector.suggestion.cancel();
        self.inspector.snapshot = None;
        self.inspector.ghost.clear();
        tx.instant();
    }

    pub fn read_settings(&mut self) {
        if self.inspector.settings.is_none() && !self.settings_pending() && self.engine.is_some() {
            self.enqueue(Request::Read);
        }
    }

    fn request_context(&mut self) {
        let prefix = engine::prefix(&self.edit.text[..self.edit.focus]);
        if let Some(engine) = self.engine.clone() {
            let preview = engine.clone();
            self.inspector.context.request(prefix.clone(), move |text| {
                engine.post("context", json!({"text": text}))
            });
            // A preview is not an inline offer: no displayed or feedback events.
            self.inspector
                .suggestion
                .request(prefix, move |text| preview.suggest(text));
        }
    }

    pub fn poll_context(&mut self, now: f64) -> bool {
        if let Some(draft) = &self.inspector.draft
            && draft.saved.try_iter().count() > 0
        {
            self.enqueue(Request::Rescan);
        }
        let mut changed = false;
        while let Some((rescanned, reply)) = self
            .inspector
            .replies
            .as_ref()
            .and_then(|r| r.try_recv().ok())
        {
            self.inspector.pending -= 1;
            if let Some(settings) = reply {
                let paths = settings
                    .texts
                    .iter()
                    .filter(|t| t.on)
                    .map(|t| t.path.clone())
                    .collect();
                if self.grammar.set_samples(paths, rescanned, now) {
                    self.close_grammar_menu();
                }
                self.inspector.settings = Some(settings);
                self.inspector.error = None;
            } else {
                self.inspector.error = Some("context unavailable · reopen to retry".into());
            }
            if self.inspector.open && !self.settings_pending() && self.inspector.error.is_none() {
                self.request_context();
            }
            changed = true;
        }
        if let Some(snapshot) = self.inspector.context.take() {
            self.inspector.snapshot = snapshot;
            changed = true;
        }
        if let Some(ghost) = self.inspector.suggestion.take() {
            self.inspector.ghost = ghost.map_or_else(String::new, |o| o.text);
            changed = true;
        }
        changed
    }

    fn toggle_context(&mut self, tx: &mut Tx) {
        if self.edit.is_composing() {
            return;
        }
        self.inspector.open = !self.inspector.open;
        if self.inspector.open {
            self.inspector.ghost = match &self.phase {
                crate::Phase::Showing(o) => o.rest().into(),
                _ => String::new(),
            };
            self.finish_word_press(Outcome::Deviated);
            self.clear(Outcome::Superseded, Some(tx.clock()));
            self.close_words();
            self.inspector.restore_graph_scroll = self.editing_context();
            if self.editing_context() {
                self.finish_context_edit();
                self.grammar.invalidate(tx.clock());
                self.words_changed(tx.clock());
            }
            self.inspector.snapshot = None;
            self.enqueue(Request::Read);
        } else {
            self.inspector.context.cancel();
            self.inspector.suggestion.cancel();
            self.needs_focus = true;
            self.follow_caret = true;
            self.active_at = tx.clock();
        }
        tx.settle();
    }

    pub fn editing_context(&self) -> bool {
        self.inspector.draft.is_some()
    }

    pub fn finish_context_edit(&mut self) {
        if let Some(draft) = self.inspector.draft.take() {
            self.edit = draft.edit;
            self.saver = draft.saver; // Drop flushes the last queued Markdown snapshot.
            self.reset_editor();
            self.enqueue(Request::Rescan);
        }
    }

    fn reset_editor(&mut self) {
        self.last_len = self.edit.text.len();
        self.selection = (self.edit.anchor, self.edit.focus);
        self.spans = markdown::spans(&self.edit.text);
        self.needs_focus = true;
        self.follow_caret = true;
    }

    pub fn open_sample(&mut self, relative: &str, tx: &mut Tx) {
        self.open_context_file(storage::sample_path(relative), false, tx);
    }

    pub fn add_sample(&mut self, tx: &mut Tx) {
        self.open_context_file(storage::new_sample(), true, tx);
    }

    pub fn open_prompt(&mut self, tx: &mut Tx) {
        if let Some(settings) = &self.inspector.settings {
            let path = &settings.prompt_path;
            let result = if path == &storage::home().join("prompt.md") {
                Ok(path.clone())
            } else {
                Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "unexpected prompt path",
                ))
            };
            self.open_context_file(result, false, tx);
        }
    }

    fn open_context_file(&mut self, path: io::Result<PathBuf>, created: bool, tx: &mut Tx) {
        match path.and_then(|p| std::fs::read_to_string(&p).map(|text| (p, text))) {
            Ok((path, text)) => {
                if created {
                    self.enqueue(Request::Rescan);
                    self.enqueue(Request::Update(json!({"texts": [{"path": path.file_name().unwrap().to_str().unwrap(), "on": true}]})));
                }
                let w = self.inspector.waker.clone().unwrap();
                let (send, saved) = mpsc::channel();
                self.inspector.draft = Some(Draft {
                    edit: std::mem::replace(&mut self.edit, TextEdit::new(text)),
                    saver: std::mem::replace(
                        &mut self.saver,
                        storage::Saver::new(path, move || {
                            let _ = send.send(());
                            w();
                        }),
                    ),
                    saved,
                });
                self.reset_editor();
                self.grammar.invalidate(tx.clock());
                self.words_changed(tx.clock());
                self.toggle_context(tx);
            }
            Err(e) => self.inspector.error = Some(format!("cannot open file: {e}")),
        }
        tx.instant();
    }

    pub fn context_key(&mut self, key: &KeyEvent, tx: &mut Tx) -> bool {
        if key.is_command('i') && !key.mods.shift && !key.mods.alt && !key.mods.ctrl {
            self.toggle_context(tx);
            return true;
        }
        false
    }

    pub fn context_dot(&self, width: f32) -> El {
        let (label, color) = if self.inspector.open {
            ("Return to writing", Color::BLACK)
        } else {
            ("Open context settings", ink("#E6E6E6"))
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
