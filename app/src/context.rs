use crate::{Cue, Outcome, State, engine, ink, markdown, sound::Palette, storage};
use rune::{Color, El, Key, KeyEvent, Latest, TextEdit, Tx, Waker, el};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    cell::Cell,
    collections::BTreeMap,
    io,
    path::PathBuf,
    rc::Rc,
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
    pub sound_palette: Palette,
    pub surprise: bool,
    pub agent_draft_read: bool,
    pub checked_recommended: bool,
    pub show_graph: bool,
    pub positions: BTreeMap<String, [f32; 2]>,
    pub trial: String,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            grammar: false,
            sound: true,
            sound_palette: Palette::default(),
            surprise: false,
            agent_draft_read: false,
            checked_recommended: false,
            show_graph: false,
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
    Progress(String, engine::Transfer),
    Finished(
        String,
        Result<bool, String>,
        Option<Vec<engine::Checkpoint>>,
    ),
    CancelFailed,
    Cancelled(Option<Vec<engine::Checkpoint>>),
}

struct Draft {
    edit: TextEdit,
    seals: crate::seals::Seals,
    saver: storage::Saver,
    saved: mpsc::Receiver<()>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SettingsPage {
    Sheet,
    Graph,
}

enum Screen {
    Writing,
    Settings(SettingsPage),
    Document {
        from: SettingsPage,
        draft: Box<Draft>,
    },
}

pub struct Inspector {
    screen: Screen,
    pub settings: Option<engine::Settings>,
    pub snapshot: Option<Context>,
    pub catalog: Option<Vec<engine::Checkpoint>>,
    pub model_transfers: BTreeMap<String, engine::Transfer>,
    pub model_errors: BTreeMap<String, String>,
    catalog_pending: bool,
    catalog_poll_at: f64,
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
    sheet_scroll: Rc<Cell<f32>>,
    graph_scroll: Rc<Cell<f32>>,
    pub restore_settings_scroll: bool,
    preferences_path: Option<PathBuf>,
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
            screen: Screen::Writing,
            settings: None,
            snapshot: None,
            catalog: None,
            model_transfers: BTreeMap::new(),
            model_errors: BTreeMap::new(),
            catalog_pending: false,
            catalog_poll_at: 0.,
            model_error: None,
            confirm_model: None,
            model_replies: None,
            seed,
            trial: None,
            confirm_delete: None,
            error: None,
            share_drag: None,
            node_drag: None,
            sheet_scroll: Default::default(),
            graph_scroll: Default::default(),
            restore_settings_scroll: false,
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

    pub fn page(&self) -> Option<SettingsPage> {
        match self.screen {
            Screen::Settings(page) => Some(page),
            _ => None,
        }
    }

    pub fn scroll(&self, page: SettingsPage) -> &Rc<Cell<f32>> {
        match page {
            SettingsPage::Sheet => &self.sheet_scroll,
            SettingsPage::Graph => &self.graph_scroll,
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
        self.sound.set_palette(self.inspector.prefs.sound_palette);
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
                    let mut reply: Reply = match request {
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
                    if let Some(settings) = &mut reply.2 {
                        for sample in &mut settings.texts {
                            sample.sealed = storage::sample_path(&sample.path).is_ok_and(|path| {
                                let sidecar = crate::provenance::path(&storage::home(), &path);
                                sidecar.is_file()
                                    && std::fs::read_to_string(path).is_ok_and(|text| {
                                        !crate::provenance::load(&sidecar, &text).is_empty()
                                    })
                            });
                        }
                    }
                    let _ = replies.send(reply);
                    w();
                }
            }));
        }
        self.refresh_models();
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

    fn refresh_models(&mut self) {
        if self.inspector.catalog_pending {
            return;
        }
        if let (Some(engine), Some((out, _)), Some(wake)) = (
            self.engine.clone(),
            &self.inspector.model_replies,
            &self.inspector.waker,
        ) {
            self.inspector.catalog_pending = true;
            let (out, wake) = (out.clone(), wake.clone());
            thread::spawn(move || {
                let _ = out.send(ModelsReply::Catalog(engine.models()));
                wake();
            });
        }
    }

    fn recommended(&mut self, tx: &mut Tx) {
        let i = &mut self.inspector;
        if i.prefs.checked_recommended {
            return;
        }
        let Some(models) = &i.catalog else { return };
        let Some(id) = models.iter().find(|m| m.recommended).map(|m| m.id.clone()) else {
            return;
        };
        let missing = !models.iter().any(|m| m.kind == "completion" && m.installed);
        i.prefs.checked_recommended = true;
        i.persist();
        if missing {
            self.model_action(&id, false, tx);
        }
    }

    pub fn model_status(&self, id: &str) -> Option<engine::Transfer> {
        self.inspector.model_transfers.get(id).copied().or_else(|| {
            let model = self
                .inspector
                .catalog
                .as_ref()?
                .iter()
                .find(|m| m.id == id)?;
            model
                .downloading
                .map(engine::Transfer::Running)
                .or(model.queued.then_some(engine::Transfer::Queued))
        })
    }

    pub fn toggle_agent_draft_read(&mut self, tx: &mut Tx) {
        let on = !self.inspector.prefs.agent_draft_read;
        self.inspector.prefs.agent_draft_read = on;
        self.inspector.persist();
        self.sound.play(Cue::toggle(on));
        tx.instant();
    }

    pub fn set_sound(&mut self, on: bool) {
        self.sound.enable(on);
        self.sound.play(Cue::toggle(on)); // Turning sound off is immediately silent.
        self.inspector.prefs.sound = on;
        self.inspector.persist();
    }

    pub(crate) fn set_sound_palette(&mut self, palette: Palette) {
        self.sound.set_palette(palette);
        self.sound.play(Cue::toggle(palette == Palette::Warm));
        self.inspector.prefs.sound_palette = palette;
        self.inspector.persist();
    }

    pub fn set_text_on(&mut self, path: &str, on: bool, tx: &mut Tx) {
        self.sound.play(Cue::text(on));
        self.update_setting(json!({"texts":[{"path":path,"on":on}]}), tx);
    }

    pub fn use_model(&mut self, id: &str, tx: &mut Tx) {
        self.sound.play(Cue::Use);
        self.update_setting(json!({"model":id}), tx);
    }

    pub fn download_model(&mut self, id: &str, tx: &mut Tx) {
        self.sound.play(Cue::Download);
        self.model_action(id, false, tx);
    }

    pub fn cancel_model(&mut self, id: &str) {
        if let (Some(engine), Some((out, _)), Some(wake)) = (
            self.engine.clone(),
            self.inspector.model_replies.as_ref(),
            self.inspector.waker.as_ref(),
        ) {
            let (id, out, wake) = (id.to_owned(), out.clone(), wake.clone());
            self.sound.play(Cue::Cancel);
            thread::spawn(move || {
                let result = engine.post::<Value>("models/cancel", json!({"id":id}));
                let _ = out.send(if result.is_some() {
                    ModelsReply::Cancelled(engine.models())
                } else {
                    ModelsReply::CancelFailed
                });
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
        if self.inspector.model_transfers.contains_key(id) {
            return;
        }
        self.inspector.model_error = None;
        self.inspector.model_errors.remove(id);
        if delete && self.inspector.confirm_model.as_deref() != Some(id) {
            self.sound.play(Cue::Remove);
            self.inspector.confirm_model = Some(id.into());
            tx.instant();
            return;
        }
        self.inspector.confirm_model = None;
        self.inspector
            .model_transfers
            .insert(id.into(), engine::Transfer::Starting);
        let (out, wake, id) = (out.clone(), wake.clone(), id.to_owned());
        if delete {
            self.sound.play(Cue::Confirm);
        }
        thread::spawn(move || {
            let result = if delete {
                engine
                    .post::<Value>("models/delete", json!({"id": id}))
                    .map(|_| false)
                    .ok_or_else(|| "cannot remove model · try again".into())
            } else {
                engine.download_model(&id, |status| {
                    let _ = out.send(ModelsReply::Progress(id.clone(), status));
                    wake();
                })
            };
            let _ = out.send(ModelsReply::Finished(id, result, engine.models()));
            wake();
        });
        tx.instant();
    }

    /// The first press arms a text's delete; a second press on the same text deletes its file.
    pub fn delete_sample(&mut self, path: &str, tx: &mut Tx) {
        if self.inspector.confirm_delete.as_deref() == Some(path) {
            self.sound.play(Cue::Confirm);
            self.inspector.confirm_delete = None;
            self.inspector
                .prefs
                .positions
                .remove(&format!("text:{path}"));
            self.inspector.persist();
            self.enqueue(Request::Delete(path.to_owned()));
        } else {
            self.sound.play(Cue::Remove);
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
        if let Screen::Document { draft, .. } = &self.inspector.screen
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
                ModelsReply::Catalog(catalog) => {
                    self.inspector.catalog_pending = false;
                    if catalog.is_some() {
                        self.inspector.catalog = catalog;
                        self.recommended(tx);
                    }
                }
                ModelsReply::Cancelled(catalog) => {
                    if catalog.is_some() {
                        self.inspector.catalog = catalog;
                    }
                }
                ModelsReply::CancelFailed => {
                    self.sound.play(Cue::Error);
                    self.inspector.model_error = Some("cannot cancel download · try again".into());
                }
                ModelsReply::Progress(id, status) => {
                    self.inspector.model_transfers.insert(id, status);
                }
                ModelsReply::Finished(id, result, catalog) => {
                    self.inspector.model_transfers.remove(&id);
                    if catalog.is_some() {
                        self.inspector.catalog = catalog;
                    }
                    match result {
                        Ok(true) => {
                            self.sound.play(Cue::DownloadDone);
                            self.resume_word(&id, tx);
                            self.resume_diffuse(&id);
                        }
                        Ok(false) => {}
                        Err(error) => {
                            self.sound.play(Cue::Error);
                            self.inspector.model_errors.insert(id, error.clone());
                            self.inspector.model_error = Some(error);
                        }
                    }
                    self.enqueue(Request::Read);
                }
            }
            changed = true;
        }
        // Reflect queue changes made by another HTTP client, too.
        if self.inspector.page().is_some()
            && self
                .inspector
                .catalog
                .as_ref()
                .is_some_and(|models| models.iter().any(|m| m.queued || m.downloading.is_some()))
        {
            if now >= self.inspector.catalog_poll_at {
                self.inspector.catalog_poll_at = now + 0.5;
                self.refresh_models();
            }
            tx.wake_after(Duration::from_secs_f64(
                (self.inspector.catalog_poll_at - now).max(0.001),
            ));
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
                if self.inspector.page().is_some() && self.inspector.error.is_none() {
                    self.sound.play(Cue::Error);
                }
                self.inspector.error = Some(format!("{failure} · reopen to retry"));
            }
            if self.inspector.page().is_some()
                && !self.settings_pending()
                && self.inspector.error.is_none()
            {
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
                if self.inspector.page().is_some() && !self.settings_pending() {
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
        self.sound.play(if self.inspector.page().is_some() {
            Cue::SettingsOut
        } else {
            Cue::SettingsIn
        });
        match self.inspector.screen {
            Screen::Writing => {
                self.finish_word_press(Outcome::Deviated);
                self.clear(Outcome::Superseded, Some(tx.clock()));
                self.close_words();
                self.leave_diffuse();
                let page = if self.inspector.prefs.show_graph {
                    SettingsPage::Graph
                } else {
                    SettingsPage::Sheet
                };
                self.inspector.sheet_scroll.set(0.);
                self.inspector.graph_scroll.set(0.);
                self.enter_settings(page, tx);
            }
            Screen::Settings(_) => self.leave_settings(Screen::Writing, tx),
            Screen::Document { .. } => self.return_from_document(tx),
        }
    }

    fn clear_confirmations(&mut self) {
        self.inspector.confirm_delete = None;
        self.inspector.confirm_model = None;
    }

    fn enter_settings(&mut self, page: SettingsPage, tx: &mut Tx) {
        self.seals.close();
        self.inspector.screen = Screen::Settings(page);
        self.clear_confirmations();
        self.inspector.restore_settings_scroll = true;
        self.inspector.snapshot = None;
        self.enqueue(Request::Read);
        self.refresh_models();
        tx.settle();
    }

    fn leave_settings(&mut self, screen: Screen, tx: &mut Tx) {
        self.inspector.screen = screen;
        self.clear_confirmations();
        self.inspector.context.cancel();
        self.save_seed();
        self.stop_trial();
        self.needs_focus = true;
        self.follow_caret = true;
        self.active_at = tx.clock();
        tx.settle();
    }

    pub fn switch_settings_page(&mut self, page: SettingsPage, tx: &mut Tx) {
        if page == SettingsPage::Graph {
            self.inspector.scroll(page).set(0.);
        }
        self.inspector.screen = Screen::Settings(page);
        self.clear_confirmations();
        self.inspector.prefs.show_graph = page == SettingsPage::Graph;
        self.inspector.persist();
        self.inspector.restore_settings_scroll = true;
        tx.instant();
    }

    pub fn editing_context(&self) -> bool {
        matches!(self.inspector.screen, Screen::Document { .. })
    }

    fn return_from_document(&mut self, tx: &mut Tx) {
        if let Some(page) = self.finish_context_edit() {
            self.grammar.invalidate(tx.clock());
            self.words_changed(tx.clock());
            self.enter_settings(page, tx);
        }
    }

    pub fn finish_context_edit(&mut self) -> Option<SettingsPage> {
        if !self.editing_context() {
            return None;
        }
        let Screen::Document { from, draft } =
            std::mem::replace(&mut self.inspector.screen, Screen::Writing)
        else {
            unreachable!();
        };
        self.edit = draft.edit;
        self.seals = draft.seals;
        self.saver = draft.saver; // Drop flushes the last queued Markdown snapshot.
        self.reset_editor();
        self.enqueue(Request::Rescan);
        Some(from)
    }

    pub fn go_back(&mut self, tx: &mut Tx) -> bool {
        if self.edit.is_composing() {
            return false;
        }
        match self.inspector.screen {
            Screen::Writing => return false,
            Screen::Settings(SettingsPage::Sheet) => self.leave_settings(Screen::Writing, tx),
            Screen::Settings(SettingsPage::Graph) => {
                self.switch_settings_page(SettingsPage::Sheet, tx)
            }
            Screen::Document { .. } => self.return_from_document(tx),
        }
        self.sound.play(Cue::Back);
        true
    }

    pub fn back_key(&mut self, key: &KeyEvent, tx: &mut Tx) -> bool {
        let back = !key.mods.shift
            && !key.mods.alt
            && !key.mods.ctrl
            && (key.is_command('[') || (key.key == Key::Escape && !key.mods.cmd));
        back && (if tx.key_repeat() {
            !matches!(self.inspector.screen, Screen::Writing)
        } else {
            self.go_back(tx)
        })
    }

    fn reset_editor(&mut self) {
        self.seals.close();
        self.leave_diffuse();
        self.last_len = self.edit.text.len();
        self.selection = (self.edit.anchor, self.edit.focus);
        self.spans = markdown::spans(&self.edit.text);
        self.needs_focus = true;
        self.follow_caret = true;
    }

    pub fn open_sample(&mut self, relative: &str, tx: &mut Tx) {
        self.open_context_file(storage::sample_path(relative), Cue::OpenText, tx);
    }

    pub fn add_sample(&mut self, tx: &mut Tx) {
        self.open_context_file(storage::new_sample(), Cue::NewText, tx);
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
            self.open_context_file(result, Cue::OpenPrompt, tx);
        }
    }

    fn open_context_file(&mut self, path: io::Result<PathBuf>, cue: Cue, tx: &mut Tx) {
        let Some(from) = self.inspector.page() else {
            return;
        };
        match path.and_then(|p| std::fs::read_to_string(&p).map(|text| (p, text))) {
            Ok((path, text)) => {
                if cue == Cue::NewText {
                    self.enqueue(Request::Rescan);
                    self.enqueue(Request::Update(json!({"texts": [{"path": path.file_name().unwrap().to_str().unwrap(), "on": true}]})));
                }
                let w = self.inspector.waker.clone().unwrap();
                let (send, saved) = mpsc::channel();
                let seals = crate::seals::Seals::load(&path, &text);
                let draft = Box::new(Draft {
                    seals: std::mem::replace(&mut self.seals, seals),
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
                self.sound.play(cue);
                self.grammar.invalidate(tx.clock());
                self.words_changed(tx.clock());
                self.leave_settings(Screen::Document { from, draft }, tx);
            }
            Err(e) => {
                self.sound.play(Cue::Error);
                self.inspector.error = Some(format!("cannot open file: {e}"));
            }
        }
        tx.instant();
    }

    pub fn context_key(&mut self, key: &KeyEvent, tx: &mut Tx) -> bool {
        if key.is_command('i') && !key.mods.shift && !key.mods.alt && !key.mods.ctrl {
            self.toggle_context(tx);
            return true;
        }
        self.back_key(key, tx)
    }

    pub fn context_dot(&self, width: f32) -> El {
        let (label, color) = match self.inspector.screen {
            Screen::Settings(_) => ("Return to writing", Color::BLACK),
            Screen::Document { .. } => ("Return to settings", ink("#E6E6E6")),
            Screen::Writing => ("Open context settings", ink("#E6E6E6")),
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
