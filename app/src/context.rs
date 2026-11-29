use crate::{Outcome, State, engine, ink, markdown, storage};
use rune::{Color, El, KeyEvent, Latest, TextEdit, Tx, Waker, el};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    io,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};

pub const TRIAL_SEED: &str = "I hate Terrance Malick.";
const TRIAL_WAIT: f64 = 0.4;

#[derive(Deserialize)]
pub struct Context {
    pub tokens: Option<usize>,
    #[serde(default)]
    pub context_window: Option<usize>,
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
    pub trial: String,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            grammar: false,
            sound: true,
            surprise: false,
            positions: BTreeMap::new(),
            trial: TRIAL_SEED.into(),
        }
    }
}

enum Request {
    Read,
    Rescan,
    Update(Value),
    Delete(String),
}

/// A reply from the settings worker: whether files were reread, what failed, and the view.
type Reply = (bool, &'static str, Option<engine::Settings>);

enum ModelsReply {
    Catalog(Option<Vec<engine::Checkpoint>>),
    Progress(u64, bool),
    Finished(Result<(), String>, Option<Vec<engine::Checkpoint>>),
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
    pub catalog: Option<Vec<engine::Checkpoint>>,
    pub model_transfer: Option<(String, u64, bool)>,
    pub model_error: Option<String>,
    pub confirm_model: Option<String>,
    model_replies: Option<(mpsc::Sender<ModelsReply>, mpsc::Receiver<ModelsReply>)>,
    /// The trial seed line and the selected model's continuation; None while it is generating.
    pub seed: TextEdit,
    pub trial: Option<String>,
    /// A text path whose delete waits for a second press.
    pub confirm_delete: Option<String>,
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
    replies: Option<mpsc::Receiver<Reply>>,
    worker: Option<thread::JoinHandle<()>>,
    pending: usize,
    context: Latest<Option<Context>>,
    trial_due: Option<f64>,
    trial_answer: Latest<Option<String>>,
    // One trial generation at a time; a newer request skips older queued ones.
    trial_lane: Arc<(Mutex<()>, AtomicU64)>,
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
        let seed = TextEdit::new(Preferences::trial_seed(&prefs));
        Self {
            preferences_path,
            prefs,
            open: false,
            settings: None,
            snapshot: None,
            catalog: None,
            model_transfer: None,
            model_error: None,
            confirm_model: None,
            model_replies: None,
            seed,
            trial: None,
            confirm_delete: None,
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
            trial_due: None,
            trial_answer: Latest::default(),
            trial_lane: Arc::default(),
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

impl Preferences {
    fn trial_seed(&self) -> String {
        if self.trial.trim().is_empty() {
            TRIAL_SEED.into()
        } else {
            self.trial.clone()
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
        // A restored switch checks the opened draft without waiting for an edit.
        self.grammar.invalidate(0.);
        self.sound.enable(self.inspector.prefs.sound);
        self.restore_surprise(self.inspector.prefs.surprise);
    }

    pub fn setup_context(&mut self, w: Waker) {
        self.inspector.waker = Some(w.clone());
        self.inspector.model_replies = Some(mpsc::channel());
        self.inspector.context.set_waker(w.clone());
        self.inspector.trial_answer.set_waker(w.clone());
        if let Some(engine) = self.engine.clone() {
            let (send, requests) = mpsc::channel();
            let (replies, receive) = mpsc::channel();
            self.inspector.requests = Some(send);
            self.inspector.replies = Some(receive);
            // Preserve mutation order and drain queued rescans on quit.
            self.inspector.worker = Some(thread::spawn(move || {
                for request in requests {
                    let reply = match request {
                        Request::Read => (false, "context unavailable", engine.settings()),
                        Request::Rescan => (
                            true,
                            "context unavailable",
                            engine.post("rescan", json!({})),
                        ),
                        Request::Update(value) => {
                            (false, "context unavailable", engine.post("settings", value))
                        }
                        Request::Delete(path) => (
                            true,
                            "cannot delete text",
                            engine.post("texts/delete", json!({"path": path})),
                        ),
                    };
                    let _ = replies.send(reply);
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
        self.inspector.snapshot = None;
        self.inspector.confirm_delete = None;
        self.inspector.confirm_model = None;
        self.inspector.trial = None;
        tx.instant();
    }

    fn refresh_models(&self) {
        if self.inspector.model_transfer.is_some() {
            return;
        }
        if let (Some(engine), Some((out, _)), Some(wake)) = (
            self.engine.clone(),
            &self.inspector.model_replies,
            &self.inspector.waker,
        ) {
            let (out, wake) = (out.clone(), wake.clone());
            thread::spawn(move || {
                let _ = out.send(ModelsReply::Catalog(engine.models()));
                wake();
            });
        }
    }

    pub fn model_action(&mut self, id: &str, delete: bool, tx: &mut Tx) {
        let (Some(engine), Some((out, _)), Some(wake)) = (
            self.engine.clone(),
            &self.inspector.model_replies,
            &self.inspector.waker,
        ) else {
            return;
        };
        if self.inspector.model_transfer.is_some() {
            return;
        }
        self.inspector.model_error = None;
        if delete && self.inspector.confirm_model.as_deref() != Some(id) {
            self.inspector.confirm_model = Some(id.into());
            tx.instant();
            return;
        }
        self.inspector.confirm_model = None;
        self.inspector.model_transfer = Some((id.into(), 0, false));
        let (out, wake, id) = (out.clone(), wake.clone(), id.to_owned());
        thread::spawn(move || {
            let result = if delete {
                engine
                    .post::<Value>("models/delete", json!({"id": id}))
                    .map(|_| ())
                    .ok_or_else(|| "cannot remove model · try again".into())
            } else {
                engine.download_model(&id, |bytes, preparing| {
                    let _ = out.send(ModelsReply::Progress(bytes, preparing));
                    wake();
                })
            };
            let _ = out.send(ModelsReply::Finished(result, engine.models()));
            wake();
        });
        tx.instant();
    }

    /// The first press arms a text's delete; a second press on the same text deletes its file.
    pub fn delete_sample(&mut self, path: &str, tx: &mut Tx) {
        if self.inspector.confirm_delete.as_deref() == Some(path) {
            self.inspector.confirm_delete = None;
            self.inspector
                .prefs
                .positions
                .remove(&format!("text:{path}"));
            self.inspector.persist();
            self.enqueue(Request::Delete(path.to_owned()));
        } else {
            self.inspector.confirm_delete = Some(path.to_owned());
        }
        tx.instant();
    }

    /// The seed line changed: regenerate after a pause in typing.
    pub fn seed_changed(&mut self, tx: &mut Tx) {
        self.inspector.confirm_delete = None;
        self.inspector.trial_due = Some(tx.clock() + TRIAL_WAIT);
        tx.wake_after(Duration::from_secs_f64(TRIAL_WAIT));
        tx.instant();
    }

    fn save_seed(&mut self) {
        if self.inspector.prefs.trial != self.inspector.seed.text {
            self.inspector
                .prefs
                .trial
                .clone_from(&self.inspector.seed.text);
            self.inspector.persist();
        }
    }

    fn request_trial(&mut self) {
        self.save_seed();
        self.inspector.trial_due = None;
        let Some(engine) = self.engine.clone() else {
            return;
        };
        let lane = self.inspector.trial_lane.clone();
        let turn = lane.1.fetch_add(1, Ordering::SeqCst) + 1;
        self.inspector.trial = None;
        // A preview is not an inline offer: no displayed or feedback events.
        self.inspector
            .trial_answer
            .request_opt(self.inspector.seed.text.clone(), move |seed| {
                let _lane = lane.0.lock().unwrap();
                // The engine runs one generation at a time and answers a busy lane with no model.
                for _ in 0..3 {
                    if lane.1.load(Ordering::SeqCst) != turn {
                        return None;
                    }
                    match engine.suggest(seed.clone()) {
                        Some(offer) if !offer.model.is_empty() => return Some(Some(offer.text)),
                        Some(_) => thread::sleep(Duration::from_millis(400)),
                        None => break,
                    }
                }
                Some(None)
            });
    }

    fn stop_trial(&mut self) {
        self.inspector.trial_due = None;
        self.inspector.trial_lane.1.fetch_add(1, Ordering::SeqCst);
        self.inspector.trial_answer.cancel();
    }

    pub fn read_settings(&mut self) {
        if self.inspector.settings.is_none() && !self.settings_pending() && self.engine.is_some() {
            self.enqueue(Request::Read);
        }
    }

    fn request_context(&mut self) {
        let prefix = engine::prefix(&self.edit.text[..self.edit.focus]);
        if let Some(engine) = self.engine.clone() {
            self.inspector.context.request(prefix, move |text| {
                engine.post("context", json!({"text": text}))
            });
        }
        self.request_trial();
    }

    pub fn poll_context(&mut self, now: f64, tx: &mut Tx) -> bool {
        if let Some(draft) = &self.inspector.draft
            && draft.saved.try_iter().count() > 0
        {
            self.enqueue(Request::Rescan);
        }
        let mut changed = false;
        while let Some(reply) = self
            .inspector
            .model_replies
            .as_ref()
            .and_then(|(_, r)| r.try_recv().ok())
        {
            match reply {
                ModelsReply::Catalog(catalog) if self.inspector.model_transfer.is_none() => {
                    self.inspector.catalog = catalog
                }
                ModelsReply::Catalog(_) => {}
                ModelsReply::Progress(bytes, preparing) => {
                    if let Some((_, progress, prep)) = &mut self.inspector.model_transfer {
                        *progress = bytes;
                        *prep = preparing;
                    }
                }
                ModelsReply::Finished(result, catalog) => {
                    self.inspector.model_transfer = None;
                    self.inspector.model_error = result.err();
                    self.inspector.catalog = catalog;
                    self.enqueue(Request::Read);
                }
            }
            changed = true;
        }
        while let Some((rescanned, failure, reply)) = self
            .inspector
            .replies
            .as_ref()
            .and_then(|r| r.try_recv().ok())
        {
            self.inspector.pending -= 1;
            self.inspector.confirm_delete = None;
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
                self.inspector.error = Some(format!("{failure} · reopen to retry"));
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
        if let Some(due) = self.inspector.trial_due {
            if now + 0.0001 >= due {
                self.inspector.trial_due = None;
                if self.inspector.open && !self.settings_pending() {
                    self.request_trial();
                } else {
                    self.save_seed();
                }
                changed = true;
            } else {
                tx.wake_after(Duration::from_secs_f64(due - now));
            }
        }
        if let Some(trial) = self.inspector.trial_answer.take() {
            self.inspector.trial = Some(trial.unwrap_or_else(|| "—".into()));
            changed = true;
        }
        changed
    }

    fn toggle_context(&mut self, tx: &mut Tx) {
        if self.edit.is_composing() {
            return;
        }
        self.inspector.open = !self.inspector.open;
        self.inspector.confirm_delete = None;
        self.inspector.confirm_model = None;
        if self.inspector.open {
            self.finish_word_press(Outcome::Deviated);
            self.clear(Outcome::Superseded, Some(tx.clock()));
            self.close_words();
            self.leave_diffuse();
            self.inspector.restore_graph_scroll = self.editing_context();
            if self.editing_context() {
                self.finish_context_edit();
                self.grammar.invalidate(tx.clock());
                self.words_changed(tx.clock());
            }
            self.inspector.snapshot = None;
            self.enqueue(Request::Read);
            self.refresh_models();
        } else {
            self.inspector.context.cancel();
            self.save_seed();
            self.stop_trial();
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
        self.leave_diffuse();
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
