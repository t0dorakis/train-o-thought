//! Diffusion: a still selection lights a grain fuse. Click it, press Tab, or
//! let it burn through to preview a rewrite. See DESIGN.md, Diffusion.
use super::*;
use serde_json::{Value, json};
use std::{
    ops::Range,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

const SETTLE: f64 = 0.35;
const FUSE_SECONDS: f64 = 0.8;
const FUSE_FRAME: f64 = 1. / 30.;
const MIN_WORDS: usize = 3;
const MAX_CHARS: usize = 300;
const NOISE: [char; 8] = ['░', '▒', '▓', '█', '▒', '░', '▓', '▒'];
const FPS: f64 = 12.;
// A backend that sends no states gets a calm synthetic reveal of its text.
const REVEAL: f64 = 0.8;

#[derive(Clone)]
enum Seg {
    Text(String),
    Masked(usize),
}

#[derive(Default)]
struct Alt {
    state: Option<Vec<Seg>>,
    text: Option<String>,
    keep: bool,
    revealed_at: Option<f64>,
    probability: Option<f32>,
}

impl Alt {
    fn ready(&self) -> bool {
        self.text.is_some() && self.keep
    }
    fn hidden(&self) -> bool {
        self.text.is_some() && !self.keep
    }
}

struct Run {
    range: Range<usize>,
    original: String,
    lead: String,
    trail: String,
    alts: Vec<Alt>,
    tokens: usize,
    selected: usize,
    inbox: Arc<Mutex<Vec<Value>>>,
    cancel: Arc<AtomicBool>,
    started: std::time::Instant,
    first_state: bool,
    first_final: bool,
    // The engine accepted the request: only then does the span dissolve.
    open: bool,
    done: bool,
    failed: bool,
    landed: bool,
    sounded_masks: Option<(usize, usize)>,
}

impl Drop for Run {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

type Selection = (usize, usize);

struct Fuse {
    range: Selection,
    lights_at: f64,
    lit: bool,
}

#[derive(Default)]
pub struct Diffuse {
    fuse: Option<Fuse>,
    pressing: bool,
    dismissed: Option<Selection>,
    run: Option<Run>,
    download: Option<(Selection, engine::Download)>,
    now: f64,
    waker: Option<rune::Waker>,
}

fn timing(label: &str, run: &Run) {
    if std::env::var_os("TOT_PROOF_DIFFUSE_TIMING").is_some() {
        eprintln!(
            "tot-diffuse {label} ms={}",
            run.started.elapsed().as_millis()
        );
    }
}

fn noise(at: usize, frame: usize) -> char {
    NOISE[(at + frame) % NOISE.len()]
}

/// Settled text in ranges the caller paints Ink; noise in the rest.
fn render(segs: &[Seg], width: usize, frame: usize) -> (String, Vec<Range<usize>>) {
    let mut out = String::new();
    let mut noisy = vec![];
    let mut cells = 0;
    for seg in segs {
        match seg {
            Seg::Text(t) => {
                out.push_str(t);
                cells += t.chars().count();
            }
            Seg::Masked(n) => {
                // Each noisy token reads like a word: a space, then its glyphs.
                for _ in 0..*n {
                    if !out.is_empty() && !out.ends_with(char::is_whitespace) {
                        out.push(' ');
                        cells += 1;
                    }
                    let start = out.len();
                    for _ in 0..width.saturating_sub(1).max(1) {
                        out.push(noise(cells, frame));
                        cells += 1;
                    }
                    noisy.push(start..out.len());
                }
            }
        }
    }
    (out, noisy)
}

/// The original span or a final text with some characters as noise.
fn veil(text: &str, frame: usize, shown: impl Fn(usize) -> bool) -> (String, Vec<Range<usize>>) {
    let mut out = String::new();
    let mut noisy: Vec<Range<usize>> = vec![];
    for (i, c) in text.chars().enumerate() {
        if c.is_whitespace() || shown(i) {
            out.push(c);
        } else {
            let start = out.len();
            out.push(noise(i, frame));
            match noisy.last_mut() {
                Some(r) if r.end == start => r.end = out.len(),
                _ => noisy.push(start..out.len()),
            }
        }
    }
    (out, noisy)
}

fn reveal_rank(i: usize, n: usize) -> usize {
    // A fixed scatter: every character gets a distinct slot in 0..n.
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by_key(|&j| (j as u64 ^ 0x9e37).wrapping_mul(2_654_435_761) % 1_000_003);
    order.iter().position(|&j| j == i).unwrap_or(0)
}

impl Run {
    fn width(&self) -> usize {
        let chars = self.original.trim().chars().count();
        (chars as f64 / self.tokens.max(1) as f64)
            .round()
            .clamp(1., 6.) as usize
    }

    /// What alternative i shows now, with byte ranges of noise.
    fn display(&self, i: usize, now: f64) -> (String, Vec<Range<usize>>) {
        let frame = (now * FPS) as usize;
        let alt = &self.alts[i];
        let (body, noisy) = match (&alt.text, &alt.state, alt.revealed_at) {
            (Some(text), Some(_), _) => return (text.clone(), vec![]),
            (Some(text), None, at) => {
                let core = text.trim();
                let n = core.chars().count();
                let frac = ((now - at.unwrap_or(now)) / REVEAL).clamp(0., 1.);
                if frac >= 1. {
                    return (text.clone(), vec![]);
                }
                let cut = (frac * n as f64) as usize;
                veil(core, frame, |c| reveal_rank(c, n) < cut)
            }
            (None, Some(segs), _) => render(segs, self.width(), frame),
            // Dissolve: the only synthetic frame before the model's own states.
            (None, None, _) => veil(self.original.trim(), frame, |_| false),
        };
        let shift = self.lead.len();
        (
            format!("{}{body}{}", self.lead, self.trail),
            noisy
                .into_iter()
                .map(|r| r.start + shift..r.end + shift)
                .collect(),
        )
    }

    fn take_frames(&mut self, now: f64) -> bool {
        let frames = std::mem::take(&mut *self.inbox.lock().unwrap());
        let mut dirty = false;
        for f in frames {
            dirty = true;
            if f.get("open") == Some(&Value::Bool(true)) {
                self.open = true;
                continue;
            }
            if f.get("available") == Some(&Value::Bool(false))
                || f.get("error").is_some()
                || f.get("end").is_some()
                || f.get("cancelled").is_some()
            {
                self.failed |= f.get("error").is_some() || (!self.done && f.get("end").is_some());
                self.finish();
                continue;
            }
            if let Some(n) = f.get("alts").and_then(Value::as_u64) {
                self.tokens = f["tokens"].as_u64().unwrap_or(1) as usize;
                self.alts.resize_with(n.min(8) as usize, Alt::default);
                continue;
            }
            if f.get("done").is_some() {
                timing("done", self);
                self.finish();
                continue;
            }
            let Some(alt) = f
                .get("alt")
                .and_then(Value::as_u64)
                .and_then(|i| self.alts.get_mut(i as usize))
            else {
                continue;
            };
            if let Some(p) = f
                .get("p")
                .and_then(Value::as_f64)
                .filter(|p| (0. ..=1.).contains(p))
            {
                alt.probability = Some(p as f32);
            }
            if let Some(segs) = f.get("state").and_then(Value::as_array) {
                alt.state = Some(
                    segs.iter()
                        .filter_map(|s| match s {
                            Value::String(t) => Some(Seg::Text(t.clone())),
                            Value::Number(n) => n.as_u64().map(|n| Seg::Masked(n as usize)),
                            _ => None,
                        })
                        .collect(),
                );
                if !self.first_state {
                    self.first_state = true;
                    timing("first-state", self);
                }
            } else if let Some(text) = f.get("text").and_then(Value::as_str) {
                alt.text = Some(text.to_owned());
                alt.keep = f.get("keep") != Some(&Value::Bool(false));
                alt.revealed_at = Some(now);
                if alt.keep && !self.first_final {
                    self.first_final = true;
                    timing("first-final", self);
                }
            }
        }
        if dirty && self.alts.get(self.selected).is_some_and(Alt::hidden) {
            self.step(1);
        }
        dirty
    }

    /// The run is over: drop rows that never got a text or were rejected.
    fn finish(&mut self) {
        if self.done {
            return;
        }
        self.done = true;
        let selected = self.selected;
        let mut kept = 0;
        let mut index = 0;
        let mut next = 0;
        self.alts.retain(|a| {
            let keep = a.ready();
            if keep {
                if index == selected {
                    next = kept;
                }
                kept += 1;
            }
            index += 1;
            keep
        });
        self.selected = next.min(self.alts.len().saturating_sub(1));
    }

    fn visible(&self) -> Vec<usize> {
        (0..self.alts.len())
            .filter(|&i| !self.alts[i].hidden())
            .collect()
    }

    fn step(&mut self, by: isize) {
        let shown = self.visible();
        if shown.is_empty() {
            return;
        }
        let at = shown.iter().position(|&i| i == self.selected).unwrap_or(0) as isize;
        let next = (at + by).clamp(0, shown.len() as isize - 1);
        self.selected = shown[next as usize];
    }

    fn mask_counts(&self) -> Option<(usize, usize)> {
        self.first_state.then(|| {
            let remaining =
                self.alts
                    .iter()
                    .filter(|alt| alt.text.is_none())
                    .fold(0usize, |total, alt| {
                        let n = alt.state.as_ref().map_or(self.tokens, |state| {
                            state.iter().fold(0usize, |sum, seg| match seg {
                                Seg::Masked(n) => sum.saturating_add(*n),
                                Seg::Text(_) => sum,
                            })
                        });
                        total.saturating_add(n)
                    });
            (remaining, self.tokens.saturating_mul(self.alts.len()))
        })
    }

    fn sound_frames(&mut self, now: f64, opened: bool, sound: &mut sound::Sound) {
        if self.landed {
            return;
        }
        if self.done && (self.failed || !self.animating(now)) {
            sound.cancel_diffusion();
            if self.failed {
                sound.play(Cue::Error);
            } else if !self.alts.is_empty() {
                sound.play(Cue::Land);
            }
            self.landed = true;
            return;
        }
        if opened {
            timing("open", self);
            sound.start_diffusion();
        }
        // Open and the first state can arrive in one poll. Publish the newest
        // density without restarting the dissolve or queuing a voice per step.
        if self.open
            && !self.done
            && let Some((masked, total)) = self.mask_counts()
            && self.sounded_masks.replace((masked, total)) != Some((masked, total))
        {
            sound.diffuse_masks(masked, total);
        }
    }

    fn animating(&self, now: f64) -> bool {
        self.alts.is_empty() && !self.done
            || self.alts.iter().any(|a| {
                a.text.is_none()
                    || a.state.is_none() && a.revealed_at.is_some_and(|t| now - t < REVEAL)
            })
    }
}

impl State {
    pub fn setup_diffuse(&mut self, w: rune::Waker) {
        self.diffuse.waker = Some(w);
    }

    pub fn diffusing(&self) -> bool {
        self.diffuse.run.as_ref().is_some_and(|r| r.open)
    }

    fn qualifies(&self, a: usize, b: usize) -> bool {
        let span = &self.edit.text[a..b];
        self.engine.is_some()
            && self.inspector.page().is_none()
            && !self.editing_context()
            && !self.edit.is_composing()
            && a < b
            && span.chars().count() <= MAX_CHARS
            && words::ranges(span).len() >= MIN_WORDS
    }

    /// After any caret or selection change: leave a running mode whose span is no
    /// longer selected, and arm the pause for a new qualifying selection.
    pub fn diffuse_selection(&mut self, now: f64, tx: &mut Tx) {
        let (a, b) = {
            let e = &self.edit;
            (e.anchor.min(e.focus), e.anchor.max(e.focus))
        };
        if let Some(run) = &self.diffuse.run
            && (run.range != (a..b) || self.edit.text.get(a..b) != Some(&run.original))
        {
            self.diffuse.run = None;
            self.sound.cancel_diffusion();
        }
        if self.diffuse.dismissed.is_some_and(|d| d != (a, b)) {
            self.diffuse.dismissed = None;
        }
        self.clear_fuse();
        self.diffuse.download = None;
        if self.diffuse.run.is_none() && self.diffuse.dismissed.is_none() && self.qualifies(a, b) {
            self.diffuse.fuse = Some(Fuse {
                range: (a, b),
                lights_at: now + SETTLE,
                lit: false,
            });
            tx.wake_after(Duration::from_secs_f64(SETTLE));
        }
    }

    pub fn leave_diffuse(&mut self) {
        self.diffuse.run = None;
        self.diffuse.fuse = None;
        self.diffuse.download = None;
        self.diffuse.pressing = false;
        self.sound.cancel_diffusion();
    }

    fn clear_fuse(&mut self) {
        if self.diffuse.fuse.take().is_some_and(|f| f.lit) {
            self.sound.cancel_diffusion();
        }
    }

    fn cancel_offer(&mut self) -> bool {
        let Some(range) = self
            .diffuse
            .fuse
            .as_ref()
            .map(|f| f.range)
            .or_else(|| self.diffuse.download.as_ref().map(|(r, _)| *r))
        else {
            return false;
        };
        self.diffuse.dismissed = Some(range);
        self.clear_fuse();
        self.diffuse.download = None;
        true
    }

    pub fn diffuse_down(&mut self, on_selection: bool, tx: &mut Tx) {
        self.diffuse.pressing = true;
        if !on_selection && self.diffuse.fuse.is_some() && self.cancel_offer() {
            tx.instant();
        }
    }

    pub fn diffuse_pointer(&mut self, pressing: bool, tx: &mut Tx) {
        if std::mem::replace(&mut self.diffuse.pressing, pressing)
            && !pressing
            && let Some(fuse) = &mut self.diffuse.fuse
            && !fuse.lit
        {
            fuse.lights_at = tx.clock() + SETTLE;
            tx.wake_after(Duration::from_secs_f64(SETTLE));
        }
    }

    fn fuse_drag(&mut self, drag: &mut rune::Drag, tx: &mut Tx) {
        let [x, y] = drag.window_point();
        let slop = drag.dx.abs().max(drag.dy.abs());
        if drag.phase == rune::Phase::Down {
            let m = tx.mods();
            drag.data = if m.shift {
                2.
            } else if m.cmd || m.alt || m.ctrl {
                1.
            } else {
                0.
            };
            return;
        }
        if drag.phase == rune::Phase::Move {
            // Latch travel even if the pointer later comes back to the start.
            if slop > 4. && drag.data == 0. {
                drag.data = 1.;
            }
            return;
        }
        self.diffuse_pointer(false, tx);
        if drag.cancelled() {
            if self.cancel_offer() {
                tx.instant();
            }
        } else if drag.data == 0.
            && slop <= 4.
            && (0. ..=drag.w).contains(&drag.x)
            && (0. ..=drag.h).contains(&drag.y)
        {
            if self.start_offered() {
                tx.instant();
            }
        } else if self.cancel_offer() {
            // A drag beginning inside the selection is a new selection, not an
            // activation. Use Rune's own hit offsets for its two endpoints.
            let shift = drag.data == 2.;
            let [from_x, from_y] = [x - drag.dx, y - drag.dy];
            let anchor = std::rc::Rc::new(std::cell::Cell::new(None));
            let start = anchor.clone();
            tx.text_offset_at("editor", from_x, from_y, move |s: &mut State, byte, _| {
                start.set(if shift { Some(s.edit.anchor) } else { byte });
            });
            tx.text_offset_at("editor", x, y, move |s: &mut State, focus, tx| {
                if let (Some(anchor), Some(focus)) = (anchor.get(), focus) {
                    s.edit.break_history_group();
                    s.edit.set_selection(anchor, focus);
                    s.editor_selection(tx);
                }
            });
            tx.instant();
        }
    }

    fn selected(&self) -> Selection {
        let e = &self.edit;
        (e.anchor.min(e.focus), e.anchor.max(e.focus))
    }

    fn start_offered(&mut self) -> bool {
        let Some(range) = self.diffuse.fuse.as_ref().map(|f| f.range) else {
            return false;
        };
        if self.selected() != range || !self.qualifies(range.0, range.1) {
            return false;
        }
        self.start_diffuse(range);
        true
    }

    pub fn resume_diffuse(&mut self, id: &str) {
        if let Some((range, download)) = &self.diffuse.download
            && download.id == id
            && let range = *range
            && self.selected() == range
            && self.qualifies(range.0, range.1)
        {
            self.start_diffuse(range);
        }
    }

    fn start_diffuse(&mut self, range: (usize, usize)) {
        let Some(engine) = self.engine.clone() else {
            return;
        };
        self.close_words();
        self.clear(Outcome::Superseded, None);
        // Leave the quiet fuse texture running until the engine opens the stream;
        // the dissolve changes the same voice's target, without a gap or restart.
        self.diffuse.fuse = None;
        self.diffuse.download = None;
        let t = &self.edit.text;
        let original = t[range.0..range.1].to_owned();
        let lead = original[..original.len() - original.trim_start().len()].to_owned();
        let trail = original[original.trim_end().len()..].to_owned();
        let inbox: Arc<Mutex<Vec<Value>>> = Arc::default();
        let cancel = Arc::new(AtomicBool::new(false));
        let body = json!({"before": &t[..range.0], "span": original, "after": &t[range.1..]});
        let (sink, stop, waker) = (inbox.clone(), cancel.clone(), self.diffuse.waker.clone());
        std::thread::spawn(move || {
            let push = |frame: Value| {
                if stop.load(Ordering::Relaxed) {
                    return false;
                }
                sink.lock().unwrap().push(frame);
                if let Some(w) = &waker {
                    w();
                }
                true
            };
            engine.diffuse(body, push);
            // A stream that breaks before its done frame still ends the run.
            push(json!({"end": true}));
        });
        let run = Run {
            range: range.0..range.1,
            original,
            lead,
            trail,
            alts: vec![],
            tokens: 1,
            selected: 0,
            inbox,
            cancel,
            started: std::time::Instant::now(),
            first_state: false,
            first_final: false,
            open: false,
            done: false,
            failed: false,
            landed: false,
            sounded_masks: None,
        };
        timing("start", &run);
        self.diffuse.run = Some(run);
    }

    pub fn poll_diffuse(&mut self, now: f64, tx: &mut Tx) -> bool {
        self.diffuse.now = now;
        let mut dirty = false;
        if let Some(range) = self.diffuse.fuse.as_ref().map(|f| f.range) {
            if self.selected() != range || !self.qualifies(range.0, range.1) {
                dirty |= self.cancel_offer();
            } else if !self.diffuse.pressing {
                let fuse = self.diffuse.fuse.as_mut().unwrap();
                let until = fuse.lights_at - now;
                if until > 0. {
                    tx.wake_after(Duration::from_secs_f64(until));
                } else if tx.input_waiting() {
                    // Rune polls before queued input. Give Copy, selection changes
                    // and outside presses priority over a timer in the same frame.
                    tx.wake_after(Duration::from_secs_f64(FUSE_FRAME));
                } else if -until >= FUSE_SECONDS {
                    self.start_diffuse(range);
                    dirty = true;
                } else {
                    if !fuse.lit {
                        fuse.lit = true;
                        self.sound.start_fuse();
                    }
                    tx.wake_after(Duration::from_secs_f64(FUSE_FRAME));
                    dirty = true;
                }
            }
        }
        if let Some(run) = &self.diffuse.run {
            let missing = run
                .inbox
                .lock()
                .unwrap()
                .iter()
                .find_map(engine::Engine::missing);
            if let Some(download) = missing {
                let range = (run.range.start, run.range.end);
                self.diffuse.run = None;
                self.sound.cancel_diffusion();
                if self.selected() == range && self.qualifies(range.0, range.1) {
                    self.model_action(&download.id, false, tx);
                    self.diffuse.download = Some((range, download));
                }
                return true;
            }
        }
        if let Some(run) = &mut self.diffuse.run {
            let was_open = run.open;
            dirty |= run.take_frames(now);
            run.sound_frames(now, !was_open && run.open, &mut self.sound);
            if run.done && run.alts.is_empty() {
                // Not available, busy or failed: show nothing, keep the selection.
                self.diffuse.dismissed = Some((run.range.start, run.range.end));
                self.diffuse.run = None;
                return true;
            }
            if run.animating(now) {
                tx.wake_after(Duration::from_secs_f64(1. / FPS));
                dirty = true;
            }
        }
        dirty
    }

    fn keep_diffuse(&mut self, tx: &mut Tx) {
        let Some(run) = self.diffuse.run.take() else {
            return;
        };
        let Some(text) = run.alts.get(run.selected).and_then(|a| a.text.clone()) else {
            return;
        };
        self.sound.cancel_diffusion();
        self.sound.play(Cue::RewriteKeep);
        let end = run.range.start + text.len();
        self.edit.undo_group(|e| {
            e.set_selection(run.range.start, run.range.end);
            e.insert(&text);
        });
        self.edit.set_selection(end, end);
        self.changed(tx);
        tx.focus("editor", false);
    }

    /// Plain Up, Down, Enter and Esc belong to a visible mode; any other key leaves
    /// it and then does what it always does (Shift+arrows extend the selection).
    pub fn diffuse_key(&mut self, k: &KeyEvent, tx: &mut Tx) -> bool {
        let plain = !k.mods.shift && !k.mods.cmd && !k.mods.alt && !k.mods.ctrl;
        if !self.diffusing() {
            if self.diffuse.run.is_some() {
                // Requested but not yet visible: any key leaves quietly.
                let run = self.diffuse.run.take().unwrap();
                self.sound.cancel_diffusion();
                self.diffuse.dismissed = Some((run.range.start, run.range.end));
                return k.key == Key::Escape && plain;
            }
            // Tab has no other meaning with a selection (no ghost shows then).
            if k.key == Key::Tab
                && plain
                && (self.diffuse.download.is_some() || self.start_offered())
            {
                tx.instant();
                return true;
            }
            if self.cancel_offer() {
                tx.instant();
                return k.key == Key::Escape && plain;
            }
            return false;
        }
        match k.key {
            Key::Up | Key::Down if plain => {
                if let Some(run) = &mut self.diffuse.run {
                    let before = run.selected;
                    let down = k.key == Key::Down;
                    run.step(if down { 1 } else { -1 });
                    if run.selected != before {
                        self.sound.play(if down {
                            Cue::RewriteDown
                        } else {
                            Cue::RewriteUp
                        });
                    }
                }
            }
            Key::Enter if plain => {
                if self
                    .diffuse
                    .run
                    .as_ref()
                    .is_some_and(|r| r.alts.get(r.selected).is_some_and(Alt::ready))
                {
                    self.keep_diffuse(tx);
                }
            }
            Key::Escape if plain => {
                let run = self.diffuse.run.take().unwrap();
                self.sound.cancel_diffusion();
                self.sound.play(Cue::Restore);
                self.diffuse.dismissed = Some((run.range.start, run.range.end));
            }
            _ => {
                self.leave_diffuse();
                return false;
            }
        }
        tx.instant();
        true
    }

    /// The draft with the selected alternative in place of the span.
    pub fn diffuse_preview(&self) -> Option<TextEdit> {
        let run = self.diffuse.run.as_ref().filter(|r| r.open)?;
        let (shown, _) = if run.alts.is_empty() {
            run_dissolve(run, self.diffuse.now)
        } else {
            run.display(run.selected, self.diffuse.now)
        };
        let mut e = self.edit.clone();
        e.set_selection(run.range.start, run.range.end);
        e.insert(&shown);
        e.set_selection(run.range.start, run.range.start + shown.len());
        Some(e)
    }

    pub fn diffuse_field(&self, mut field: El, map: &choice_layout::Projection) -> El {
        if let Some((a, b)) = self.offer_range()
            && let Some(span) = self.edit.text.get(a..b)
        {
            for (i, c) in span.char_indices().filter(|(_, c)| *c != '\n') {
                let i = a + i;
                if let Some(r) = map.unchanged(i..i + c.len_utf8()) {
                    field = choice_layout::marker(field, r, &format!("diffuse-at-{i}"));
                }
            }
        }
        let Some(run) = self.diffuse.run.as_ref().filter(|r| r.open) else {
            return field;
        };
        let (shown, noisy) = if run.alts.is_empty() {
            run_dissolve(run, self.diffuse.now)
        } else {
            run.display(run.selected, self.diffuse.now)
        };
        let start = run.range.start;
        for (i, r) in noisy.iter().enumerate() {
            field = field.text_highlight(
                rune::TextHighlight::new(start + r.start..start + r.end, Color::TRANSPARENT)
                    .color(ink("#5C5C5C"))
                    .key(format!("diffuse-noise-{i}"))
                    .pad(0.)
                    .vpad(0.),
            );
        }
        if let Some((i, c)) = shown.trim_end().char_indices().next_back()
            && let Some(r) = map.preview(start + i..start + i + c.len_utf8())
        {
            field = choice_layout::marker(field, r, "diffuse-end");
        }

        field
    }

    pub fn diffuse_replacement(&self, shown: &TextEdit) -> Option<(Range<usize>, usize)> {
        let run = self.diffuse.run.as_ref().filter(|r| r.open)?;
        Some((run.range.clone(), shown.range().1 - run.range.start))
    }

    pub fn diffuse_list(&self, width: f32) -> Option<(f32, El)> {
        let run = self
            .diffuse
            .run
            .as_ref()
            .filter(|r| r.open && !r.alts.is_empty())?;
        let visible = run.visible();
        if visible.is_empty() {
            return None;
        }
        let small = TextStyle::new(12., 400.).mono().lh(20.);
        let mut list = col()
            .key("diffuse-list")
            .w(width)
            .gap(6.)
            .py(4.)
            .preserve_focus_on_press(true);
        let mut height = 8.;
        for i in visible {
            let (shown, _) = run.display(i, self.diffuse.now);
            let shown = shown.trim();
            height += rune::text::measure_with(
                shown,
                &[],
                small,
                Some(width),
                rune::text::RichLayoutOptions::new().wrap_anywhere(),
            )
            .1 + 6.;
            let mut item = col().preserve_focus_on_press(true);
            if let Some(p) = run.alts[i].probability {
                height += 3.;
                item = item.child(
                    el().key(format!("diffuse-score-{i}"))
                        .size(32., 3.)
                        .child(el().absolute(0., 0.).size(32., 1.).fill(ink("#2A2A2A")))
                        .child(el().absolute(0., 0.).size(32. * p, 1.).fill(ink(
                            if i == run.selected {
                                "#E6E6E6"
                            } else {
                                "#5C5C5C"
                            },
                        ))),
                );
            }
            list = list.child(
                item.child(
                    text(shown.to_owned())
                        .key(format!("diffuse-alt-{i}"))
                        .font(small)
                        .color(if i == run.selected {
                            ink("#E6E6E6")
                        } else {
                            ink("#5C5C5C")
                        })
                        .wrap_anywhere()
                        .w_full()
                        .preserve_focus_on_press(true)
                        .on_press_tx(move |s: &mut State, tx| {
                            if let Some(run) = &mut s.diffuse.run
                                && run.alts.get(i).is_some_and(|a| !a.hidden())
                            {
                                let before = run.selected;
                                run.selected = i;
                                if run.alts[i].ready() {
                                    s.keep_diffuse(tx);
                                } else if i != before {
                                    s.sound.play(if i > before {
                                        Cue::RewriteDown
                                    } else {
                                        Cue::RewriteUp
                                    });
                                }
                                tx.instant();
                            }
                        }),
                ),
            );
        }
        Some((height - 6., list))
    }

    pub fn diffuse_rail(&self, content: El, cx: &mut Cx<State>, width: f32, rail_width: f32) -> El {
        let Some((height, list)) = self.diffuse_list(rail_width) else {
            return content;
        };
        let Some([x, y, w, h]) = cx.window_layout("diffuse-end") else {
            return content;
        };
        let Some([ex, ey, _, _]) = cx.window_layout("editor") else {
            return content;
        };
        let end = (x + w - ex).clamp(0., width);
        let top = y - ey;
        let elbow = width + 10.;
        let rail = width + 24.;
        let baseline = top + 14.;
        // Leave the span at its lower edge, then cross below the other words
        // on that line, not through them. The last leg sits outside the measure.
        let gutter = top + h - 2.;
        content
            .min_h(top + height)
            .child(
                el().key("diffuse-connector")
                    .absolute(end, gutter)
                    .size(elbow - end, 1.)
                    .fill(ink("#2A2A2A")),
            )
            .child(
                el().absolute(end, gutter - 4.)
                    .size(1., 4.)
                    .fill(ink("#2A2A2A")),
            )
            .child(
                el().absolute(elbow, baseline)
                    .size(1., (gutter - baseline).max(1.))
                    .fill(ink("#2A2A2A")),
            )
            .child(
                el().absolute(elbow, baseline)
                    .size(rail - elbow - 6., 1.)
                    .fill(ink("#2A2A2A")),
            )
            .child(list.absolute(rail, top).h(height))
    }
}

thread_local! {
    // Same 2 × 2 checker as the grain-fuse sketch, sampled without softening.
    static GRAIN: rune::Pixels = {
        let pixels = rune::Pixels::new();
        pixels.set(2, 2, vec![92, 92, 92, 255, 0, 0, 0, 0, 0, 0, 0, 0, 92, 92, 92, 255]);
        pixels
    };
}

impl State {
    fn offer_range(&self) -> Option<Selection> {
        self.diffuse
            .fuse
            .as_ref()
            .map(|f| f.range)
            .or_else(|| self.diffuse.download.as_ref().map(|(r, _)| *r))
    }

    pub fn diffuse_lines(&self, cx: &mut Cx<State>) -> Vec<[f32; 4]> {
        let Some((a, b)) = self.offer_range() else {
            return vec![];
        };
        let mut lines: Vec<[f32; 4]> = vec![];
        for (i, _) in self.edit.text[a..b].char_indices() {
            let Some([x, y, w, h]) = cx.window_layout(&format!("diffuse-at-{}", a + i)) else {
                continue;
            };
            if let Some(row) = lines.last_mut().filter(|row| (row[1] - y).abs() < 1.) {
                let left = row[0].min(x);
                row[2] = (row[0] + row[2]).max(x + w) - left;
                row[0] = left;
            } else {
                lines.push([x, y, w, h]);
            }
        }
        lines
    }

    pub fn diffuse_overlay(&self, mut root: El, lines: &[[f32; 4]], size: [f32; 2]) -> El {
        if let Some((_, download)) = &self.diffuse.download {
            if let Some(&[x, y, w, h]) = lines.first() {
                let (width, mark) = self.download_mark(download, "diffuse-download");
                return root.child(mark.absolute(
                    (x + w - 3.).min(size[0] - width - 8.).max(0.),
                    y + h / 2. - 21.,
                ));
            }
            return root;
        }
        let Some(fuse) = &self.diffuse.fuse else {
            return root;
        };
        let progress = ((self.diffuse.now - fuse.lights_at) / FUSE_SECONDS).clamp(0., 1.) as f32;
        let mut remaining = (lines.iter().map(|r| r[2]).sum::<f32>() * progress).max(8.);
        for (i, &[x, y, w, h]) in lines.iter().enumerate() {
            let burn = w.min(remaining);
            remaining -= burn;
            let top = y.max(32.);
            let bottom = (y + h).min(size[1]);
            if bottom <= top || w <= 0. {
                continue;
            }
            root = root.child(
                el().key(format!("diffuse-hit-{i}"))
                    .absolute(x, top)
                    .size(w, bottom - top)
                    .cursor(rune::Cursor::Pointer)
                    .wheel_scrolls("viewport")
                    .keeps_text_selection()
                    .a11y_hidden()
                    .on_drag(State::fuse_drag),
            );
            if fuse.lit && burn > 0. && y + h >= 34. {
                root = root.child(GRAIN.with(|grain| {
                    el().key(format!("diffuse-fuse-{i}"))
                        .absolute(x, y + h - 2.)
                        .size(burn, 2.)
                        .pixels_tile(grain, [2., 2.])
                        .image_filter(rune::ImageFilter::Nearest)
                        .a11y_hidden()
                }));
            }
        }
        root
    }
}

fn run_dissolve(run: &Run, now: f64) -> (String, Vec<Range<usize>>) {
    let (body, noisy) = veil(run.original.trim(), (now * FPS) as usize, |_| false);
    let shift = run.lead.len();
    (
        format!("{}{body}{}", run.lead, run.trail),
        noisy
            .into_iter()
            .map(|r| r.start + shift..r.end + shift)
            .collect(),
    )
}
