//! Quiet, synthesized typing and interaction sounds. Core Audio owns the mix.
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use rtrb::{Producer, RingBuffer};
use rune::{Key, KeyEvent};
use serde::{Deserialize, Serialize};

mod texture;
mod warm;

use texture::TextureVoice;

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Palette {
    #[default]
    Warm,
    Rough,
}
impl Palette {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Warm => "warm",
            Self::Rough => "rough",
        }
    }
}
use std::{
    f32::consts::TAU,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed},
        mpsc,
    },
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Cue {
    Dissolve,
    Land,
    RewriteUp,
    RewriteDown,
    RewriteKeep,
    Restore,
    Word,
    WordPick,
    WordKeep,
    Download,
    Use,
    Remove,
    Confirm,
    Keep,
    Cancel,
    ToggleOn,
    ToggleOff,
    Creativity,
    Length,
    TextOn,
    TextOff,
    Share,
    OpenPrompt,
    OpenText,
    NewText,
    SettingsIn,
    SettingsOut,
    Back,
    DownloadDone,
    Error,
}

impl Cue {
    pub(crate) fn toggle(on: bool) -> Self {
        if on { Self::ToggleOn } else { Self::ToggleOff }
    }
    pub(crate) fn text(on: bool) -> Self {
        if on { Self::TextOn } else { Self::TextOff }
    }
    fn follows_diffusion(self) -> bool {
        matches!(self, Self::Dissolve | Self::Land)
    }
}

#[derive(Clone, Copy)]
enum Strike {
    Glyph(char),
    Space,
    Enter,
    Backspace,
    Accept(usize), // Number of characters, capped before queuing.
    Startup,
    Cue(Cue, usize), // Diffusion epoch at enqueue time.
}
impl Strike {
    fn glyph(c: char) -> Option<Self> {
        match c {
            ' ' => Some(Self::Space),
            '\n' => Some(Self::Enter),
            '\x08' => Some(Self::Backspace),
            c if !c.is_control() => Some(Self::Glyph(c)),
            _ => None,
        }
    }
    fn accept(text: &str) -> Self {
        Self::Accept(text.chars().take(48).count())
    }
    fn key(event: &KeyEvent) -> Option<Self> {
        if event.mods.cmd || event.mods.ctrl {
            return None;
        }
        match &event.key {
            Key::Text(s) => Self::glyph(s.chars().next()?),
            Key::Enter => Some(Self::Enter),
            Key::Backspace => Some(Self::Backspace),
            _ => None,
        }
    }
}

struct Hit {
    strike: Strike,
    at: Instant,
    mute_epoch: usize,
}

pub(crate) struct Sound {
    enabled: bool,
    palette: Palette,
    started: bool,
    trace: bool,
    output: Option<Output>,
}
impl Sound {
    pub(crate) fn new() -> Self {
        let proof = std::env::var("TOT_PROOF_SOUND").ok();
        let headless = rune::is_headless();
        let output = match (headless, proof.as_deref()) {
            (true, Some("live")) => Output::start(Probe::Latency, None),
            (true, Some("no-device")) => Output::start(Probe::NoDevice, None),
            (true, Some("capture")) => {
                let path = std::env::var_os("TOT_PROOF_SOUND_WAV").expect("capture WAV path");
                Output::start(
                    Probe::Off,
                    Some(open_wav(path.as_ref()).expect("open capture WAV")),
                )
            }
            (true, _) => None,
            (false, _) => Output::start(Probe::Off, None),
        };
        Self {
            enabled: true,
            palette: Palette::default(),
            started: false,
            trace: headless && matches!(proof.as_deref(), Some("trace" | "capture")),
            output,
        }
    }
    pub(crate) fn enabled(&self) -> bool {
        self.enabled
    }
    pub(crate) fn set_palette(&mut self, palette: Palette) {
        self.palette = palette;
        if let Some(output) = &self.output {
            output
                .controls
                .rough
                .store(palette == Palette::Rough, Relaxed);
        }
    }
    pub(crate) fn enable(&mut self, enabled: bool) {
        if self.enabled == enabled {
            return;
        }
        self.enabled = enabled;
        if let Some(output) = &self.output {
            if !enabled {
                output.controls.startup.store(false, Relaxed);
                output.controls.texture.store(0, Relaxed);
            }
            // Low bit is mute; upper bits change even if both flips occur in one buffer.
            output.controls.mute_epoch.fetch_add(1, Relaxed);
        }
    }
    pub(crate) fn startup(&mut self) {
        if !std::mem::replace(&mut self.started, true)
            && self.enabled
            && let Some(output) = &self.output
        {
            // Keep the request while Core Audio opens; unlike keystrokes it doesn't go stale.
            output.controls.startup.store(true, Relaxed);
        }
    }
    pub(crate) fn key(&mut self, event: &KeyEvent) {
        if self.enabled
            && self.output.is_some()
            && let Some(strike) = Strike::key(event)
        {
            self.strike(strike, Instant::now());
        }
    }
    pub(crate) fn accept(&mut self, text: &str, at: Instant) {
        if !text.is_empty() {
            self.strike(Strike::accept(text), at);
        }
    }
    pub(crate) fn play(&mut self, cue: Cue) {
        if self.trace && self.enabled {
            eprintln!("tot-cue {cue:?}");
            eprintln!("tot-palette {} {cue:?}", self.palette.label());
        }
        let epoch = self
            .output
            .as_ref()
            .map_or(0, |o| o.controls.diffusion.load(Relaxed));
        self.strike(Strike::Cue(cue, epoch), Instant::now());
    }
    pub(crate) fn start_fuse(&self) {
        if !self.enabled {
            return;
        }
        if self.trace {
            eprintln!("tot-cue Fuse");
        }
        if let Some(o) = &self.output {
            o.controls.texture.store(TextureVoice::FUSE, Relaxed);
        }
    }
    pub(crate) fn start_diffusion(&mut self) {
        if self.enabled
            && let Some(o) = &self.output
        {
            o.controls.texture.store(TextureVoice::FULL, Relaxed);
        }
        self.play(Cue::Dissolve);
    }
    pub(crate) fn diffuse_masks(&self, masked: usize, total: usize) {
        if !self.enabled {
            return;
        }
        if self.trace {
            eprintln!("tot-cue Texture({masked}/{total})");
        }
        if let Some(o) = &self.output {
            o.controls
                .texture
                .store(TextureVoice::density(masked, total), Relaxed);
        }
    }
    pub(crate) fn cancel_diffusion(&self) {
        if let Some(o) = &self.output {
            o.controls.texture.store(0, Relaxed);
            o.controls.diffusion.fetch_add(1, Relaxed);
        }
    }
    fn strike(&mut self, strike: Strike, at: Instant) {
        if self.enabled
            && let Some(output) = &mut self.output
        {
            // Whole strike or nothing. Never make the writer wait for an audio buffer.
            let mute_epoch = output.controls.mute_epoch.load(Relaxed);
            let _ = output.keys.push(Hit {
                strike,
                at,
                mute_epoch,
            });
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Probe {
    Off,
    NoDevice,
    Latency,
}
struct Controls {
    mute_epoch: AtomicUsize,
    rough: AtomicBool,
    startup: AtomicBool,
    diffusion: AtomicUsize,
    texture: AtomicUsize,
}
enum Reading {
    Startup,
    Hit(Strike, Duration, usize, u32),
}
struct Output {
    keys: Producer<Hit>,
    controls: Arc<Controls>,
    stop: mpsc::Sender<()>, // Dropping the editor disconnects the audio owner without joining it.
    capture: Option<std::thread::JoinHandle<()>>,
}
impl Drop for Output {
    fn drop(&mut self) {
        // Wait for the WAV header to be finalized only in the headless proof run.
        if let Some(capture) = self.capture.take() {
            let _ = self.stop.send(());
            capture.join().expect("sound capture");
        }
    }
}
impl Output {
    fn start(probe: Probe, capture: Option<Wav>) -> Option<Self> {
        let controls = Arc::new(Controls {
            mute_epoch: AtomicUsize::new(0),
            rough: AtomicBool::new(false),
            startup: AtomicBool::new(false),
            diffusion: AtomicUsize::new(0),
            texture: AtomicUsize::new(0),
        });
        let (keys, mut input) = RingBuffer::<Hit>::new(QUEUE_SIZE);
        let (stop, stopped) = mpsc::channel();
        let playing = controls.clone();
        let capturing = capture.is_some();
        let thread = std::thread::Builder::new()
            .name("tot-sound".into())
            .spawn(move || {
                let (mut report, mut readings) = if probe == Probe::Latency {
                    let (p, c) = RingBuffer::new(128);
                    (Some(p), Some(c))
                } else {
                    (None, None)
                };
                let hardware = if capture.is_none() {
                    let device = (probe != Probe::NoDevice)
                        .then(|| cpal::default_host().default_output_device())
                        .flatten();
                    let Some(device) = device else {
                        if probe != Probe::Off {
                            eprintln!("tot-sound no output device");
                        }
                        return;
                    };
                    let Ok(config) = device.default_output_config() else {
                        return;
                    };
                    Some((device, config.config())) // Keep the device's buffer size and rate.
                } else {
                    None
                };
                let (channels, rate) = hardware.as_ref().map_or((1, RENDER_RATE), |(_, config)| {
                    (usize::from(config.channels), config.sample_rate)
                });
                let mut mixer = Mixer::new(rate);
                let mut last_mute = 0;
                let mut fill = move |data: &mut [f32]| {
                    let count = input.slots();
                    mixer.palette = if playing.rough.load(Relaxed) { Palette::Rough } else { Palette::Warm };
                    let mute_epoch = playing.mute_epoch.load(Relaxed);
                    let on = mute_epoch & 1 == 0;
                    if last_mute != mute_epoch {
                        mixer.silence();
                        last_mute = mute_epoch;
                    }
                    if playing.startup.load(Relaxed) && playing.startup.swap(false, Relaxed) && on {
                        mixer.hit(Strike::Startup, Instant::now());
                        if let Some(report) = &mut report {
                            let _ = report.push(Reading::Startup);
                        }
                    }
                    mixer.diffusion_epoch(playing.diffusion.load(Relaxed));
                    mixer.texture.target(playing.texture.load(Relaxed), mixer.palette);
                    let mut hits = [const { None }; QUEUE_SIZE];
                    for consumed in &mut hits[..count] {
                        if let Ok(hit) = input.pop()
                            && on
                            && hit.mute_epoch == mute_epoch
                            && hit.at.elapsed() < Duration::from_millis(50)
                        {
                            mixer.hit(hit.strike, hit.at);
                            *consumed = Some(hit);
                        }
                    }
                    if on {
                        for frame in data.chunks_exact_mut(channels) {
                            frame.fill(mixer.sample());
                        }
                    } else {
                        data.fill(0.);
                    }
                    if let Some(report) = &mut report {
                        let filled = Instant::now();
                        for hit in hits[..count].iter().flatten() {
                            let _ = report.push(Reading::Hit(
                                hit.strike, filled - hit.at, data.len() / channels, rate,
                            ));
                        }
                    }
                };
                if let Some(wav) = capture {
                    capture_wav(wav, stopped, fill).expect("write capture WAV");
                    return;
                }
                let Some((device, config)) = hardware else { return };
                let Ok(stream) = device.build_output_stream(
                    config,
                    move |data: &mut [f32], _| fill(data),
                    |_| {}, // A route change or unavailable output must not affect writing.
                    Some(Duration::from_millis(500)),
                ) else {
                    return;
                };
                if stream.play().is_err() {
                    return;
                }
                if let Some(readings) = readings.as_mut() {
                    while stopped.recv_timeout(Duration::from_millis(20))
                        == Err(mpsc::RecvTimeoutError::Timeout)
                    {
                        while let Ok(reading) = readings.pop() {
                            let Reading::Hit(strike, elapsed, frames, rate) = reading else {
                                eprintln!("tot-sound startup");
                                continue;
                            };
                            let source = match strike {
                                Strike::Accept(_) => "tab",
                                Strike::Cue(..) => "cue",
                                _ => "key",
                            };
                            eprintln!(
                                "tot-sound {source}-to-buffer {:.3} ms ({frames} frames at {rate} Hz)",
                                elapsed.as_secs_f64() * 1000.
                            );
                        }
                    }
                } else {
                    let _ = stopped.recv();
                }
            })
            .ok()?;
        Some(Self {
            keys,
            controls,
            stop,
            capture: capturing.then_some(thread),
        })
    }
}

const QUEUE_SIZE: usize = 32;
const SCALE: [i32; 8] = [0, 2, 4, 7, 9, 12, 14, 16]; // D major pentatonic, across two octaves.

#[derive(Clone, Copy, Default)]
struct Voice {
    left: u32,
    age: u32,
    ramp: f32,
    phase: f32,
    step: f32,
    level: f32,
    decay: f32,
    click: f32,
    partial: f32,
}

struct Mixer {
    rate: f32,
    palette: Palette,
    warm_keys: [warm::Note; 8],
    warm_tab: warm::Lane,
    warm_startup: warm::Lane,
    warm_interaction: warm::Lane,
    warm_diffusion: warm::Lane,
    degree: usize,
    seed: u32,
    last: Option<Instant>,
    voices: [Voice; 8],
    tab: RoughCue,
    startup: RoughCue,
    interaction: RoughCue,
    diffusion: RoughCue,
    texture: TextureVoice,
    epoch: usize,
    attack: f32,
    click_decay: f32,
}
impl Mixer {
    fn new(rate: u32) -> Self {
        let rate = rate as f32;
        Self {
            rate,
            palette: Palette::default(),
            warm_keys: Default::default(),
            warm_tab: warm::Lane::new(rate, false),
            warm_startup: warm::Lane::new(rate, true),
            warm_interaction: warm::Lane::new(rate, true),
            warm_diffusion: warm::Lane::new(rate, false),
            degree: 0,
            seed: 0x243f_6a88,
            last: None,
            voices: Default::default(),
            tab: RoughCue::default(),
            startup: RoughCue::default(),
            interaction: RoughCue::default(),
            diffusion: RoughCue::default(),
            texture: TextureVoice::new(rate),
            epoch: 0,
            attack: 1. / (rate * 0.0007),
            click_decay: (-1. / (rate * 0.0015)).exp(),
        }
    }
    fn jitter(&mut self) -> f32 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 17;
        self.seed ^= self.seed << 5;
        (self.seed >> 8) as f32 / 8_388_608. - 1.
    }
    fn hit(&mut self, key: Strike, now: Instant) {
        // Interaction cues never touch the typing walk, RNG or speed estimate.
        match key {
            Strike::Accept(chars) if self.palette == Palette::Warm => {
                self.warm_tab.hit(warm::Phrase::tab(chars, self.rate));
                return;
            }
            Strike::Startup if self.palette == Palette::Warm => {
                self.warm_startup.hit(warm::Phrase::startup(self.rate));
                return;
            }
            Strike::Cue(cue, epoch) if self.palette == Palette::Warm => {
                if cue.follows_diffusion() {
                    if epoch == self.epoch {
                        self.warm_diffusion
                            .hit(warm::Phrase::interaction(cue, self.rate));
                    }
                } else {
                    self.warm_interaction
                        .hit(warm::Phrase::interaction(cue, self.rate));
                }
                return;
            }
            Strike::Accept(chars) => {
                self.tab = RoughCue::tab(chars, self.rate);
                return;
            }
            Strike::Startup => {
                self.startup = RoughCue::startup(self.rate);
                return;
            }
            Strike::Cue(cue, epoch) => {
                if cue.follows_diffusion() {
                    if epoch == self.epoch {
                        self.diffusion = RoughCue::interaction(cue, self.rate);
                    }
                } else {
                    self.interaction = RoughCue::interaction(cue, self.rate);
                }
                return;
            }
            _ => {}
        }
        let speed = self.last.replace(now).map_or(1., |last| {
            (now.saturating_duration_since(last).as_secs_f32() / 0.15).clamp(0.25, 1.)
        });
        let (degree, force, length, click) = match key {
            Strike::Glyph(c) => {
                let up = (c.to_lowercase().next().unwrap_or(c) as u32) % 5 < 3;
                let next = match (self.degree, up) {
                    (0, _) => 1,
                    (7, _) => 6,
                    (d, true) => d + 1,
                    (d, false) => d - 1,
                };
                (next, 1., 0.038, 0.42)
            }
            Strike::Space => (if self.degree >= 5 { 5 } else { 0 }, 0.78, 0.042, 0.3),
            Strike::Enter => (0, 1.08, 0.056, 0.38),
            Strike::Backspace => (self.degree.saturating_sub(1), 0.48, 0.032, 0.24),
            Strike::Accept(_) | Strike::Startup | Strike::Cue(..) => unreachable!(),
        };
        self.degree = degree;
        let cents = 0.11 * self.jitter();
        let gain = 0.085 * force * (0.5 + 0.5 * speed) * (1. + 0.13 * self.jitter());
        let partial = 4.8 + 0.8 * self.jitter();
        let speed_length = 0.55 + 0.45 * speed;
        if self.palette == Palette::Warm {
            let length = length * speed_length;
            use warm::Color::*;
            let hz = warm::pitch(SCALE[degree] as i8);
            let color = match key {
                Strike::Space => Sub,
                Strike::Backspace => Muted,
                _ => Felt,
            };
            self.warm_key(warm::Note::new(color, hz, 0., length, gain, self.rate));
            if matches!(key, Strike::Enter) {
                self.warm_key(warm::Note::new(
                    Felt,
                    warm::pitch(7),
                    0.028,
                    length * 0.72,
                    gain * 0.62,
                    self.rate,
                ));
            }
            return;
        }
        let hz = 293.66 * 2.0_f32.powf((SCALE[degree] as f32 + cents) / 12.);
        let samples = self.rate * length * speed_length;
        let voice = Voice {
            left: samples as u32,
            age: 0,
            ramp: self.attack,
            phase: 0.,
            step: TAU * hz / self.rate,
            level: gain,
            decay: (-5. / samples).exp(),
            click,
            partial,
        };
        // Use an empty slot first, otherwise replace the quietest tail.
        let slot = self
            .voices
            .iter_mut()
            .min_by(|a, b| a.level.total_cmp(&b.level));
        if let Some(slot) = slot {
            *slot = voice;
        }
    }
    fn warm_key(&mut self, note: warm::Note) {
        if let Some(slot) = self
            .warm_keys
            .iter_mut()
            .min_by(|a, b| a.level().total_cmp(&b.level()))
        {
            *slot = note;
        }
    }
    fn silence(&mut self) {
        self.warm_keys.fill(warm::Note::default());
        self.warm_tab.clear();
        self.warm_startup.clear();
        self.warm_interaction.clear();
        self.warm_diffusion.clear();
        self.voices.fill(Voice::default());
        self.tab = RoughCue::default();
        self.startup = RoughCue::default();
        self.interaction = RoughCue::default();
        self.diffusion = RoughCue::default();
        self.texture.clear();
    }
    fn diffusion_epoch(&mut self, epoch: usize) {
        if self.epoch != epoch {
            self.epoch = epoch;
            self.diffusion.release();
            self.warm_diffusion.release();
        }
    }
    fn sample(&mut self) -> f32 {
        let mut mix = 0.;
        for v in self.voices.iter_mut().filter(|v| v.left > 0) {
            let ramp = ((v.age + 1) as f32 * v.ramp).min(1.);
            let tail = (v.left as f32 * v.ramp).min(1.);
            mix += v.level * ramp * tail * (v.phase.sin() + v.click * (v.partial * v.phase).sin());
            v.phase += v.step;
            v.age += 1;
            v.left -= 1;
            v.click *= self.click_decay;
            v.level = if v.left == 0 { 0. } else { v.level * v.decay };
        }
        mix += self
            .warm_keys
            .iter_mut()
            .map(warm::Note::sample)
            .sum::<f32>();
        (mix + self.warm_tab.sample()
            + self.warm_startup.sample()
            + self.warm_interaction.sample()
            + self.warm_diffusion.sample()
            + self.tab.sample()
            + self.startup.sample()
            + self.interaction.sample()
            + self.diffusion.sample()
            + self.texture.sample())
        .clamp(-1., 1.)
    }
}

#[derive(Clone, Copy, Default)]
enum Family {
    #[default] // Placeholder for a silent cue.
    Relay,
    Ratchet,
    Motor,
}
const TAB_FAMILY: Family = Family::Ratchet;
const STARTUP_FAMILY: Family = Family::Motor;

struct Texture {
    rate: f32,
    duty: f32,
    detune: f32,
    noise: f32,
    filter: f32,
}
impl Family {
    const fn texture(self) -> Texture {
        match self {
            Self::Relay => Texture {
                rate: 16_000.,
                duty: 0.33,
                detune: 0.019,
                noise: 0.95,
                filter: 0.31,
            },
            Self::Ratchet => Texture {
                rate: 11_025.,
                duty: 0.20,
                detune: 0.052,
                noise: 1.45,
                filter: 0.49,
            },
            Self::Motor => Texture {
                rate: 22_050.,
                duty: 0.48,
                detune: 0.033,
                noise: 0.65,
                filter: 0.17,
            },
        }
    }
}

#[derive(Clone, Copy, Default)]
enum Source {
    #[default]
    Relay,
    PhaseSweep {
        from: f32,
        to: f32,
    },
    Metal,
    Snarl,
    Chip,
}

// FM-1 scene inspiration: Felucca-Engines PHASE, NOISE and LOFI; see the MIT
// notice in app/Felucca-Engines-LICENSE. The waveforms and cue recipes are local.
fn bent_cosine(phase: f32, bend: f32) -> f32 {
    let phase = phase.fract();
    let corner = 0.5 - 0.44 * bend;
    let shifted = if phase < corner {
        phase / corner
    } else {
        1. + (phase - corner) / (1. - corner)
    };
    -(std::f32::consts::PI * shifted).cos()
}

// One 15-clock period of a four-bit Fibonacci register (x^4 + x + 1).
const METAL: [f32; 15] = {
    let mut reg = 1u8;
    let mut table = [0.; 15];
    let mut i = 0;
    while i < table.len() {
        table[i] = if reg & 1 == 1 { 0.65 } else { -0.65 };
        reg = (reg >> 1) | (((reg ^ (reg >> 1)) & 1) << 3);
        i += 1;
    }
    table
};

#[derive(Clone, Copy, Default)]
struct Pulse {
    hz: f32,
    delay: f32,
    end: f32,
    gain: f32,
    source: Source,
}
impl Pulse {
    fn new(hz: f32, delay: f32, length: f32, gain: f32) -> Self {
        Self {
            hz,
            delay,
            end: delay + length,
            gain,
            source: Source::Relay,
        }
    }
    fn sample(self, t: f32, texture: &Texture, noise: f32) -> (f32, f32) {
        if !(self.delay..self.end).contains(&t) {
            return (0., 0.);
        }
        let age = t - self.delay;
        // Hard attack, short noise burst, and a quiet detuned pulse pair with a falling pitch.
        let tail = (self.end - t) / (self.end - self.delay);
        let mut decay = tail.powi(3);
        let phase = age * self.hz * (1. + 0.20 / (1. + 45. * age));
        let pulse = |p: f32| f32::from(p.fract() < texture.duty) - texture.duty;
        let metal = || METAL[(phase.fract() * METAL.len() as f32) as usize];
        let (body, grit) = match self.source {
            Source::Relay => (
                pulse(phase) + 0.55 * pulse(0.3 + phase * (1. + texture.detune)),
                1.,
            ),
            Source::PhaseSweep { from, to } => {
                let bend = to + (from - to) * tail * tail;
                decay = tail * tail; // Leave the sweep audible through the grain's tail.
                let main = bent_cosine(phase, bend);
                let pair = bent_cosine(phase * (1. + texture.detune) + 0.16, bend * 0.8);
                (0.70 * main + 0.22 * pair, bend * 0.7)
            }
            Source::Metal => (0.7 * metal() + 0.35 * pulse(phase), 0.60),
            Source::Snarl => {
                let fold = ((TAU * phase).sin() * (1.8 + 4.2 * tail)).sin();
                (0.76 * fold + 0.38 * metal(), 0.55)
            }
            Source::Chip => {
                // Volume sampled at 240 Hz and quantized to sixteen steps.
                let clock = (age * 240.).floor() / 240.;
                let remaining = 1. - clock / (self.end - self.delay);
                decay = (15. * remaining.powi(2)).round() / 15.;
                (0.92 * pulse(phase), 0.30)
            }
        };
        let envelope = ((age + 0.00025) * 1250.).min(1.) * decay;
        let click = grit * (1. - age / 0.019).max(0.).powi(2);
        let gain = self.gain * envelope;
        (gain * (body + texture.noise * click * noise), gain)
    }
}

#[derive(Default)]
struct RoughCue {
    family: Family,
    pulses: [Pulse; 3],
    end: f32,
    tick: u32,
    phase: f32,
    step: f32,
    held: f32,
    seed: u32,
    low_noise: f32,
    predictor: f32,
    release: f32,
    release_step: f32,
}
impl RoughCue {
    fn new(family: Family, pulses: [Pulse; 3], rate: f32) -> Self {
        Self {
            family,
            end: pulses.iter().map(|pulse| pulse.end).fold(0., f32::max),
            pulses,
            phase: 1., // First sample in the next device buffer, without a resampling delay.
            step: family.texture().rate / rate,
            release_step: 1. / (0.003 * rate),
            seed: 0xa4b5_c639,
            ..Self::default()
        }
    }
    fn tab(chars: usize, rate: f32) -> Self {
        let tail = 0.078 + chars as f32 * 0.002;
        let pulse = Pulse::new;
        let pulses = match TAB_FAMILY {
            Family::Relay => [
                pulse(243., 0., 0.069, 1.),
                pulse(151., 0.025, tail, 0.86),
                Pulse::default(),
            ],
            Family::Ratchet => [
                pulse(369., 0., 0.051, 0.8),
                pulse(282., 0.014, 0.047, 0.76),
                pulse(188., 0.034, tail - 0.012, 0.9),
            ],
            Family::Motor => [
                pulse(143., 0., 0.080, 1.),
                pulse(109., 0.019, tail, 0.88),
                Pulse::default(),
            ],
        };
        Self::new(TAB_FAMILY, pulses, rate)
    }
    fn startup(rate: f32) -> Self {
        let pulse = Pulse::new;
        let pulses = match STARTUP_FAMILY {
            Family::Relay => [
                pulse(149., 0., 0.52, 0.66),
                pulse(223.5, 0.21, 0.58, 0.49),
                pulse(173., 0.43, 0.90, 0.55),
            ],
            Family::Ratchet => [
                pulse(369., 0., 0.25, 0.52),
                pulse(282., 0.13, 0.40, 0.49),
                pulse(188., 0.39, 0.88, 0.55),
            ],
            Family::Motor => [
                pulse(101., 0., 0.68, 0.72),
                pulse(147., 0.22, 0.88, 0.46),
                pulse(113., 0.53, 1.03, 0.48),
            ],
        };
        Self::new(STARTUP_FAMILY, pulses, rate)
    }
    fn interaction(cue: Cue, rate: f32) -> Self {
        use Cue::*;
        use Family::{Motor, Ratchet, Relay};
        // Recipes in Hz and milliseconds: single catches, paired latches, and
        // staggered knocks. Keep the pitch low and the transients dry, not bell-like.
        let (family, recipe): (_, [(u16, u16, u16); 3]) = match cue {
            Dissolve => (Ratchet, [(132, 0, 78), (173, 17, 63), (0, 0, 0)]),
            Land => (Motor, [(207, 0, 67), (0, 0, 0), (0, 0, 0)]),
            RewriteUp => (Relay, [(238, 0, 22), (367, 11, 24), (0, 0, 0)]),
            RewriteDown => (Relay, [(367, 0, 22), (238, 11, 24), (0, 0, 0)]),
            RewriteKeep => (Ratchet, [(291, 0, 25), (146, 21, 66), (0, 0, 0)]),
            Restore => (Motor, [(156, 0, 52), (111, 28, 48), (0, 0, 0)]),
            Word => (Relay, [(475, 0, 26), (0, 0, 0), (0, 0, 0)]),
            WordPick => (Ratchet, [(505, 0, 24), (0, 0, 0), (0, 0, 0)]),
            WordKeep => (Relay, [(353, 0, 29), (222, 17, 42), (0, 0, 0)]),
            Download => (Motor, [(106, 0, 54), (163, 27, 45), (228, 59, 62)]),
            Use => (Relay, [(204, 0, 39), (289, 27, 65), (0, 0, 0)]),
            Remove => (Ratchet, [(170, 0, 60), (114, 13, 42), (0, 0, 0)]),
            Confirm => (Ratchet, [(272, 0, 24), (182, 32, 54), (122, 43, 71)]),
            Keep => (Motor, [(258, 0, 32), (192, 30, 49), (0, 0, 0)]),
            Cancel => (Ratchet, [(231, 0, 25), (115, 21, 47), (0, 0, 0)]),
            ToggleOn => (Ratchet, [(262, 0, 20), (393, 20, 31), (0, 0, 0)]),
            ToggleOff => (Ratchet, [(330, 0, 20), (196, 20, 31), (0, 0, 0)]),
            Creativity => (Ratchet, [(363, 0, 26), (469, 8, 32), (0, 0, 0)]),
            Length => (Motor, [(183, 0, 32), (273, 12, 48), (0, 0, 0)]),
            TextOn => (Motor, [(133, 0, 36), (298, 16, 42), (0, 0, 0)]),
            TextOff => (Motor, [(284, 0, 22), (139, 16, 41), (0, 0, 0)]),
            Share => (Ratchet, [(165, 0, 21), (215, 9, 22), (257, 20, 23)]),
            OpenPrompt => (Motor, [(116, 0, 47), (213, 26, 63), (0, 0, 0)]),
            OpenText => (Relay, [(185, 0, 47), (252, 18, 56), (0, 0, 0)]),
            NewText => (Relay, [(246, 0, 27), (308, 18, 27), (399, 33, 44)]),
            SettingsIn => (Motor, [(115, 0, 42), (184, 23, 61), (284, 53, 50)]),
            SettingsOut => (Motor, [(284, 0, 37), (184, 21, 48), (115, 45, 58)]),
            Back => (Relay, [(320, 0, 31), (158, 24, 58), (0, 0, 0)]),
            DownloadDone => (Motor, [(196, 0, 25), (247, 25, 25), (294, 50, 65)]),
            Error => (Ratchet, [(93, 0, 54), (101, 41, 72), (0, 0, 0)]),
        };
        let source = match cue {
            Dissolve => Source::PhaseSweep { from: 0.25, to: 1. },
            Land => Source::PhaseSweep { from: 0.05, to: 0. },
            Back => Source::Metal,
            Error => Source::Snarl,
            ToggleOn | ToggleOff | DownloadDone => Source::Chip,
            _ => Source::Relay,
        };
        let mut i = 0;
        let pulses = recipe.map(|(hz, at, ms)| {
            let gain = [0.54, 0.43, 0.36][i];
            i += 1;
            if ms == 0 {
                Pulse::default()
            } else {
                Pulse {
                    source,
                    ..Pulse::new(
                        f32::from(hz),
                        f32::from(at) / 1000.,
                        f32::from(ms) / 1000.,
                        gain,
                    )
                }
            }
        });
        Self::new(family, pulses, rate)
    }
    fn release(&mut self) {
        if self.end > 0. {
            self.end = 0.;
            self.release = 1.;
        }
    }
    fn sample(&mut self) -> f32 {
        if self.end == 0. {
            let tail = self.held * self.release;
            self.release = (self.release - self.release_step).max(0.);
            return tail;
        }
        let texture = self.family.texture();
        // Low-rate synthesis, zero-order hold at the device rate. The discontinuous pulse
        // intentionally aliases; the quantized prediction residual is not a console codec.
        while self.phase >= 1. {
            self.phase -= 1.;
            let t = self.tick as f32 / texture.rate;
            if t >= self.end {
                self.end = 0.;
                return 0.;
            }
            self.tick += 1;
            self.seed ^= self.seed << 13;
            self.seed ^= self.seed >> 17;
            self.seed ^= self.seed << 5;
            let white = (self.seed >> 8) as f32 / 8_388_608. - 1.;
            self.low_noise += texture.filter * (white - self.low_noise);
            let (signal, gain) = self
                .pulses
                .iter()
                .map(|p| p.sample(t, &texture, self.low_noise))
                .fold((0., 0.), |(sum, gain), (body, envelope)| {
                    (sum + body, gain + envelope)
                });
            // Scale the quantizer with the envelope so quiet tails don't drop out early.
            let predicted = self.predictor * 0.72;
            let normalized = signal / gain.max(f32::EPSILON);
            self.predictor =
                predicted + ((normalized - predicted) * 8.).round().clamp(-8., 7.) / 8.;
            self.held = self.predictor * gain * 0.062 * ((self.end - t) * 125.).min(1.);
        }
        self.phase += self.step;
        self.held
    }
}

const RENDER_RATE: u32 = 48_000;
type Wav = hound::WavWriter<std::io::BufWriter<std::fs::File>>;

fn open_wav(out: &Path) -> Result<Wav, hound::Error> {
    hound::WavWriter::create(
        out,
        hound::WavSpec {
            channels: 1,
            sample_rate: RENDER_RATE,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        },
    )
}

// Call the same buffer fill as Core Audio (including queue expiry, mute and epochs),
// paced at 48 kHz without opening a device. Use with Rune --realtime.
fn capture_wav(
    mut wav: Wav,
    stopped: mpsc::Receiver<()>,
    mut fill: impl FnMut(&mut [f32]),
) -> Result<(), hound::Error> {
    const PERIOD: Duration = Duration::from_millis(5);
    let mut block = [0.; (RENDER_RATE / 200) as usize];
    let mut next = Instant::now();
    loop {
        fill(&mut block);
        for sample in block {
            wav.write_sample((sample * f32::from(i16::MAX)).round() as i16)?;
        }
        next += PERIOD;
        if stopped.recv_timeout(next.saturating_duration_since(Instant::now()))
            != Err(mpsc::RecvTimeoutError::Timeout)
        {
            return wav.finalize();
        }
    }
}

fn write_wav(wav: &mut Wav, mix: &mut Mixer, ms: u64) -> Result<(), hound::Error> {
    for _ in 0..u64::from(RENDER_RATE) * ms / 1000 {
        wav.write_sample((mix.sample() * f32::from(i16::MAX)).round() as i16)?;
    }
    Ok(())
}

/// Render startup and UTF-8 typing (LF = Return, U+0008 = Backspace, Tab through LF = acceptance).
pub(crate) fn render(script: &Path, out: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let text = std::fs::read_to_string(script)?;
    let mut wav = open_wav(out)?;
    let start = Instant::now();
    let mut mix = Mixer::new(RENDER_RATE);
    let mut elapsed = 100;
    write_wav(&mut wav, &mut mix, elapsed)?;
    mix.hit(Strike::Startup, start + Duration::from_millis(elapsed));
    write_wav(&mut wav, &mut mix, 1750)?;
    elapsed += 1750;
    let mut remaining = text.as_str();
    let strikes = std::iter::from_fn(|| {
        let c = remaining.chars().next()?;
        remaining = &remaining[c.len_utf8()..];
        Some(if c == '\t' {
            let (accepted, rest) = remaining.split_once('\n').unwrap_or((remaining, ""));
            remaining = rest;
            (!accepted.is_empty()).then(|| Strike::accept(accepted))
        } else {
            Strike::glyph(c)
        })
    });
    for (i, strike) in strikes.flatten().enumerate() {
        mix.hit(strike, start + Duration::from_millis(elapsed));
        let gap = match strike {
            Strike::Enter => 290,
            Strike::Space => 125,
            Strike::Accept(_) => 380,
            _ => [73, 60, 49, 83, 52, 96, 57][i % 7],
        };
        write_wav(&mut wav, &mut mix, gap)?;
        elapsed += gap;
    }
    write_wav(&mut wav, &mut mix, 180)?;
    wav.finalize()?;
    Ok(())
}

const PALETTE: &[Cue] = &{
    use Cue::*;
    [
        Dissolve,
        Land,
        RewriteUp,
        RewriteDown,
        RewriteKeep,
        Restore,
        Word,
        WordPick,
        WordKeep,
        Download,
        Use,
        Remove,
        Confirm,
        Keep,
        Cancel,
        ToggleOn,
        ToggleOff,
        Creativity,
        Length,
        TextOn,
        TextOff,
        Share,
        OpenPrompt,
        OpenText,
        NewText,
        SettingsIn,
        SettingsOut,
        Back,
        DownloadDone,
        Error,
    ]
};

pub(crate) fn render_cues(out: &Path, index: &Path) -> Result<(), Box<dyn std::error::Error>> {
    use std::fmt::Write;
    let now = Instant::now();
    let mut wav = open_wav(out)?;
    let mut cues = String::from("Start (seconds)   Palette  Cue\n");
    let mut mix = Mixer::new(RENDER_RATE);
    let mut ms = 100;
    write_wav(&mut wav, &mut mix, ms)?;
    let mut hit = |mix: &mut Mixer, strike, label: &str, gap| -> Result<(), hound::Error> {
        writeln!(
            cues,
            "{:>7}.{:03}       {:<7}  {label}",
            ms / 1000,
            ms % 1000,
            mix.palette.label()
        )
        .unwrap();
        if let Some(strike) = strike {
            mix.hit(strike, now + Duration::from_millis(ms));
        }
        write_wav(&mut wav, mix, gap)?;
        ms += gap;
        Ok(())
    };
    for (strike, label, gap) in examples() {
        for palette in [Palette::Rough, Palette::Warm] {
            // Give the two halves the same starting pitch, jitter and speed history.
            let mut mix = Mixer::new(RENDER_RATE);
            mix.palette = palette;
            hit(&mut mix, Some(strike), &label, gap)?;
        }
    }
    // Also hear how each palette follows a denoising run at natural spacing.
    for palette in [Palette::Rough, Palette::Warm] {
        mix.palette = palette;
        let epoch = mix.epoch + 1;
        mix.diffusion_epoch(epoch);
        mix.texture.target(TextureVoice::FUSE, palette);
        hit(&mut mix, None, "Diffusion demo: Fuse", 800)?;
        mix.texture.target(TextureVoice::FULL, palette);
        hit(
            &mut mix,
            Some(Strike::Cue(Cue::Dissolve, epoch)),
            "Diffusion demo: Dissolve",
            280,
        )?;
        for masks in [16, 8, 3, 1] {
            mix.texture
                .target(TextureVoice::density(masks, 24), palette);
            hit(
                &mut mix,
                None,
                &format!("Diffusion demo: {masks}/24 masks"),
                135,
            )?;
        }
        mix.texture.target(0, palette);
        hit(
            &mut mix,
            Some(Strike::Cue(Cue::Land, epoch)),
            "Diffusion demo: Land",
            450,
        )?;
        mix.texture.target(TextureVoice::FUSE, palette);
        hit(&mut mix, None, "Cancelled fuse: Fuse", 400)?;
        mix.texture.target(0, palette);
        hit(&mut mix, None, "Cancelled fuse: Release", 350)?;
    }
    wav.finalize()?;
    std::fs::write(index, cues)?;
    Ok(())
}

fn examples() -> impl Iterator<Item = (Strike, String, u64)> {
    [
        (Strike::Startup, "Startup", 1800),
        (Strike::Glyph('a'), "Glyph (a)", 250),
        (Strike::Space, "Space", 250),
        (Strike::Enter, "Return", 280),
        (Strike::Backspace, "Backspace", 250),
        (Strike::Accept(15), "Tab (15 characters)", 410),
    ]
    .into_iter()
    .map(|(strike, label, gap)| (strike, label.into(), gap))
    .chain(PALETTE.iter().map(|&cue| {
        (
            Strike::Cue(cue, 0),
            format!("{cue:?}"),
            if cue == Cue::DownloadDone { 760 } else { 340 },
        )
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rough_mixer() -> Mixer {
        let mut mix = Mixer::new(48_000);
        mix.palette = Palette::Rough;
        mix
    }

    #[test]
    fn palettes_cover_every_strike_with_quiet_distinct_click_free_tails() {
        let now = Instant::now();
        for rate in [44_100, 48_000, 96_000] {
            for palette in [Palette::Rough, Palette::Warm] {
                let mut signatures = std::collections::HashSet::new();
                for (strike, label, ms) in examples() {
                    let mut mix = Mixer::new(rate);
                    mix.palette = palette;
                    mix.hit(strike, now);
                    let wave: Vec<_> = (0..u64::from(rate) * ms / 1000)
                        .map(|_| mix.sample())
                        .collect();
                    let peak = wave.iter().map(|s| s.abs()).fold(0., f32::max);
                    assert!(
                        (0.005..0.15).contains(&peak),
                        "{palette:?} {label}: peak {peak}"
                    );
                    assert!(
                        wave.iter().all(|&p| p == 0. || p.is_normal()),
                        "{palette:?} {label}: non-normal"
                    );
                    let last = wave.iter().rposition(|&p| p != 0.).unwrap();
                    let window_size = (rate / 100) as usize;
                    assert!(
                        last + window_size < wave.len(),
                        "{palette:?} {label}: duration"
                    );
                    assert!(
                        wave[last].abs() < 0.001,
                        "{palette:?} {label}: end sample {}",
                        wave[last]
                    );
                    let signature: Vec<_> = wave
                        .chunks(window_size)
                        .map(|window| {
                            (
                                (window.iter().map(|s| s * s).sum::<f32>() * 20_000.).round()
                                    as u32,
                                window
                                    .windows(2)
                                    .filter(|s| (s[0] < 0.) != (s[1] < 0.))
                                    .count(),
                            )
                        })
                        .take(last / window_size + 1)
                        .collect();
                    assert!(
                        signatures.insert(signature),
                        "{palette:?} {label}: duplicate"
                    );
                }
            }
        }
    }

    #[test]
    fn warm_startup_samples_at_the_device_rate() {
        let now = Instant::now();
        let mut mix = Mixer::new(96_000);
        mix.hit(Strike::Startup, now);
        let samples: Vec<_> = (0..2048).map(|_| mix.sample()).collect();
        // A low-rate hold would repeat most samples at this device rate.
        let changed = samples.windows(2).filter(|w| w[0] != w[1]).count();
        assert!(changed > 2_000, "{changed} device-rate transitions");
    }

    #[test]
    fn runtime_palette_change_routes_new_strikes_without_cutting_tails() {
        let now = Instant::now();
        let mut live = Mixer::new(48_000);
        let mut warm = Mixer::new(48_000);
        let mut rough = rough_mixer();
        assert_eq!(live.palette, Palette::Warm);
        for mix in [&mut live, &mut warm] {
            mix.hit(Strike::Startup, now);
        }
        for _ in 0..480 {
            assert_eq!(live.sample(), warm.sample());
        }
        live.palette = Palette::Rough;
        for mix in [&mut live, &mut rough] {
            mix.hit(Strike::Cue(Cue::Back, 0), now);
        }
        for _ in 0..480 {
            assert_eq!(live.sample(), warm.sample() + rough.sample());
        }
        live.silence();
        assert_eq!(live.sample(), 0.);
        live.palette = Palette::Warm;
        live.hit(Strike::Cue(Cue::Back, 0), now);
        let mut fresh = Mixer::new(48_000);
        fresh.hit(Strike::Cue(Cue::Back, 0), now);
        for _ in 0..480 {
            assert_eq!(live.sample(), fresh.sample());
        }
    }

    #[test]
    fn melody_resolves_and_repeated_keys_vary() {
        let start = Instant::now();
        let mut mix = rough_mixer();
        let mut hit = |key, ms| mix.hit(key, start + Duration::from_millis(ms));
        hit(Strike::Glyph('s'), 500);
        hit(Strike::Glyph('s'), 700);
        // Same degree, different tuning/level/timbre after resolving to the root.
        hit(Strike::Enter, 900);
        hit(Strike::Enter, 1100);
        assert_eq!(mix.degree, 0);
        assert_ne!(mix.voices[2].step, mix.voices[3].step);
        assert_ne!(mix.voices[2].level, mix.voices[3].level);
        assert_ne!(mix.voices[2].partial, mix.voices[3].partial);
        mix.hit(Strike::Glyph('a'), start + Duration::from_millis(1300));
        assert_eq!(mix.degree, 1);
        mix.hit(Strike::Backspace, start + Duration::from_millis(1500));
        assert_eq!(mix.degree, 0);
        assert!(mix.voices[5].level < mix.voices[4].level);
        mix.hit(Strike::Glyph('a'), start + Duration::from_millis(1700));
        mix.hit(Strike::Space, start + Duration::from_millis(1900));
        assert_eq!(mix.degree, 0);
    }

    #[test]
    fn rough_cues_use_independent_families() {
        let tab = RoughCue::tab(4, 48_000.);
        let startup = RoughCue::startup(48_000.);
        assert!(matches!(tab.family, Family::Ratchet));
        assert!(matches!(startup.family, Family::Motor));
        assert_eq!(tab.step, 11_025. / 48_000.);
        assert_eq!(startup.step, 22_050. / 48_000.);
    }

    #[test]
    fn rough_cues_have_bounded_length_and_level() {
        let peak = |mut cue: RoughCue, frames| {
            let result = (0..frames).map(|_| cue.sample().abs()).fold(0., f32::max);
            assert_eq!(cue.sample(), 0.);
            result
        };
        assert!(RoughCue::tab(4, 48_000.).end < RoughCue::tab(48, 48_000.).end);
        assert!(matches!(
            Strike::accept(&"é".repeat(100)),
            Strike::Accept(48)
        ));
        assert!((0.02..0.09).contains(&peak(RoughCue::tab(48, 48_000.), 9_600)));
        let startup = RoughCue::startup(48_000.);
        assert!((1. ..2.).contains(&startup.end));
        assert!((0.01..0.068).contains(&peak(startup, 96_000)));
    }

    #[test]
    fn interaction_cues_have_distinct_timing_and_spectra_at_quiet_levels() {
        let mut signatures = std::collections::HashSet::new();
        let rate = 48_000.;
        for &cue in PALETTE {
            let mut voice = RoughCue::interaction(cue, rate);
            let length = voice.end;
            assert!((0.020..=0.14).contains(&length), "{cue:?}: {length}");
            let wave: Vec<f32> = (0..6_750).map(|_| voice.sample()).collect();
            let peak = wave.iter().map(|s| s.abs()).fold(0., f32::max);
            assert!((0.01..0.065).contains(&peak), "{cue:?}: peak {peak}");
            assert_eq!(voice.sample(), 0., "{cue:?}");
            // Per-10 ms energy and zero crossings: envelope and a coarse pitch/noise signature.
            let signature: Vec<_> = wave
                .chunks(480)
                .map(|window| {
                    let energy =
                        (window.iter().map(|s| s * s).sum::<f32>() * 5_000.).round() as u32;
                    let crossing = window
                        .windows(2)
                        .filter(|s| (s[0] < 0.) != (s[1] < 0.))
                        .count();
                    (energy, crossing)
                })
                .collect();
            assert!(signatures.insert(signature), "indistinguishable: {cue:?}");
        }
    }

    #[test]
    fn cancellation_releases_the_tail_and_rejects_queued_diffusion_but_not_restore() {
        let now = Instant::now();
        for palette in [Palette::Rough, Palette::Warm] {
            let mut mix = Mixer::new(48_000);
            mix.palette = palette;
            mix.hit(Strike::Cue(Cue::Dissolve, 0), now);
            assert!((0..100).map(|_| mix.sample()).any(|p| p != 0.));
            mix.diffusion_epoch(1);
            mix.hit(Strike::Cue(Cue::Dissolve, 0), now);
            for _ in 0..150 {
                mix.sample();
            }
            assert_eq!(mix.sample(), 0.);
            mix.hit(Strike::Cue(Cue::Restore, 1), now);
            assert!((0..100).map(|_| mix.sample()).any(|p| p != 0.));
        }
    }

    #[test]
    fn fuse_is_quiet_and_continues_into_diffusion_or_releases() {
        for palette in [Palette::Warm, Palette::Rough] {
            let mut voice = TextureVoice::new(48_000.);
            let peak = |voice: &mut TextureVoice, n| {
                (0..n).map(|_| voice.sample().abs()).fold(0., f32::max)
            };
            voice.target(TextureVoice::FUSE, palette);
            let fuse_peak = peak(&mut voice, 4_800);
            assert!(
                (0.0005..0.008).contains(&fuse_peak),
                "{palette:?}: {fuse_peak}"
            );
            // Switching modes must not restart at a zero-amplitude attack.
            let before = voice.sample();
            voice.target(TextureVoice::FULL, palette);
            assert!((voice.sample() - before).abs() < 0.002);
            assert!(peak(&mut voice, 4_800) > fuse_peak * 2.);
            voice.target(0, palette);
            peak(&mut voice, 150);
            voice.target(TextureVoice::FUSE, palette);
            peak(&mut voice, 4_800);
            voice.target(0, palette);
            assert!(peak(&mut voice, 145) <= fuse_peak * 1.1);
            assert_eq!(voice.sample(), 0.);
        }
    }

    #[test]
    fn texture_spans_sparse_frames_resolves_and_releases() {
        let now = Instant::now();
        for rate in [44_100, 48_000, 96_000] {
            for palette in [Palette::Warm, Palette::Rough] {
                let mut mix = Mixer::new(rate);
                mix.palette = palette;
                assert_eq!(mix.sample(), 0.);
                mix.texture.target(TextureVoice::FULL, palette);
                mix.hit(Strike::Cue(Cue::Dissolve, 0), now);
                let crossings = |mix: &mut Mixer| {
                    let mut count = 0;
                    for _ in 0..20 {
                        let mut peak = 0_f32;
                        let mut previous = mix.sample();
                        for _ in 0..rate / 50 {
                            let next = mix.sample();
                            peak = peak.max(next.abs());
                            count += usize::from((next < 0.) != (previous < 0.));
                            previous = next;
                        }
                        assert!((0.002..0.12).contains(&peak), "{palette:?}: {peak}");
                    }
                    count
                };
                let dense = crossings(&mut mix);
                // Rapid, coalesced state changes do not add voices or reset the envelope.
                for n in (0..=200).rev() {
                    mix.texture.target(TextureVoice::density(n, 200), palette);
                }
                let sparse = crossings(&mut mix);
                assert!(sparse > dense, "{palette:?}: {dense} -> {sparse}");
                for landed in [true, false] {
                    mix.texture.target(0, palette);
                    mix.diffusion_epoch(mix.epoch + 1);
                    if landed {
                        mix.hit(Strike::Cue(Cue::Land, mix.epoch), now);
                    }
                    let frames = if landed {
                        rate / 2
                    } else {
                        rate * 3 / 1000 + 2
                    };
                    let peak = (0..frames).map(|_| mix.sample().abs()).fold(0., f32::max);
                    assert!((0.002..0.12).contains(&peak));
                    assert_eq!(mix.sample(), 0.);
                    if landed {
                        mix.texture.target(TextureVoice::FULL, palette);
                        crossings(&mut mix);
                    }
                }
                mix.texture.target(TextureVoice::FULL, palette);
                crossings(&mut mix);
                mix.silence();
                assert_eq!(mix.sample(), 0.);
            }
        }
    }

    #[test]
    fn rough_cues_do_not_change_typing_state_and_mute_clears_them() {
        let now = Instant::now();
        let mut mix = rough_mixer();
        mix.hit(Strike::Glyph('a'), now);
        let state = (mix.degree, mix.seed, mix.last);
        mix.hit(Strike::accept("word"), now);
        mix.hit(Strike::Startup, now);
        mix.hit(Strike::Cue(Cue::Word, 0), now);
        mix.hit(Strike::Cue(Cue::Dissolve, 0), now);
        for _ in 0..100 {
            mix.sample();
        }
        assert_eq!((mix.degree, mix.seed, mix.last), state);
        assert!(mix.tab.tick > 0 && mix.startup.tick > 0);
        assert!(mix.interaction.tick > 0 && mix.diffusion.tick > 0);
        mix.silence();
        assert_eq!(mix.sample(), 0.);
    }

    #[test]
    fn burst_is_quieter_and_shorter_and_mix_returns_to_silence() {
        let start = Instant::now();
        let mut mix = rough_mixer();
        mix.hit(Strike::Enter, start + Duration::from_millis(500));
        mix.hit(Strike::Enter, start + Duration::from_millis(520));
        assert!(mix.voices[1].level < mix.voices[0].level);
        assert!(mix.voices[1].left < mix.voices[0].left);
        let peak = (0..4800).map(|_| mix.sample().abs()).fold(0., f32::max);
        assert!((0.01..0.2).contains(&peak));
        assert_eq!(mix.sample(), 0.);
    }
}
