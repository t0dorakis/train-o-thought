//! Quiet, synthesized typing and completion sounds. Core Audio owns the mix.
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use rtrb::{Producer, RingBuffer};
use rune::{Key, KeyEvent};
use std::{
    f32::consts::TAU,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::Relaxed},
        mpsc,
    },
    time::{Duration, Instant},
};

#[derive(Clone, Copy)]
enum Strike {
    Glyph(char),
    Space,
    Enter,
    Backspace,
    Accept(usize), // Number of characters, capped before queuing.
    Startup,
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
}

pub(crate) struct Sound {
    enabled: bool,
    started: bool,
    output: Option<Output>,
}
impl Sound {
    pub(crate) fn new() -> Self {
        let proof = std::env::var("TOT_PROOF_SOUND").ok();
        let output = match (rune::is_headless(), proof.as_deref()) {
            (true, Some("live")) => Output::start(Probe::Latency),
            (true, Some("no-device")) => Output::start(Probe::NoDevice),
            (true, _) => None,
            (false, _) => Output::start(Probe::Off),
        };
        Self {
            enabled: true,
            started: false,
            output,
        }
    }
    pub(crate) fn enabled(&self) -> bool {
        self.enabled
    }
    pub(crate) fn enable(&mut self, enabled: bool) {
        self.enabled = enabled;
        if let Some(output) = &self.output {
            if !enabled {
                output.controls.startup.store(false, Relaxed);
            }
            output.controls.enabled.store(enabled, Relaxed);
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
    fn strike(&mut self, strike: Strike, at: Instant) {
        if self.enabled
            && let Some(output) = &mut self.output
        {
            // Whole strike or nothing. Never make the writer wait for an audio buffer.
            let _ = output.keys.push(Hit { strike, at });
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
    enabled: AtomicBool,
    startup: AtomicBool,
}
enum Reading {
    Startup,
    Hit(Strike, Duration, usize, u32),
}
struct Output {
    keys: Producer<Hit>,
    controls: Arc<Controls>,
    _stop: mpsc::Sender<()>, // Dropping the editor disconnects the audio owner without joining it.
}
impl Output {
    fn start(probe: Probe) -> Option<Self> {
        let controls = Arc::new(Controls {
            enabled: AtomicBool::new(true),
            startup: AtomicBool::new(false),
        });
        let (keys, mut input) = RingBuffer::<Hit>::new(QUEUE_SIZE);
        let (stop, stopped) = mpsc::channel();
        let playing = controls.clone();
        std::thread::Builder::new()
            .name("tot-sound".into())
            .spawn(move || {
                let (mut report, mut readings) = if probe == Probe::Latency {
                    let (p, c) = RingBuffer::new(128);
                    (Some(p), Some(c))
                } else {
                    (None, None)
                };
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
                let config = config.config(); // Keep the device's current buffer size and rate.
                let channels = usize::from(config.channels);
                let rate = config.sample_rate;
                let mut mixer = Mixer::new(rate);
                let Ok(stream) = device.build_output_stream(
                    config,
                    move |data: &mut [f32], _| {
                        let on = playing.enabled.load(Relaxed);
                        if playing.startup.load(Relaxed) && playing.startup.swap(false, Relaxed) && on {
                            mixer.hit(Strike::Startup, Instant::now());
                            if let Some(report) = &mut report {
                                let _ = report.push(Reading::Startup);
                            }
                        }
                        let count = input.slots();
                        let mut hits = [const { None }; QUEUE_SIZE];
                        for consumed in &mut hits[..count] {
                            if let Ok(hit) = input.pop()
                                && on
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
                            mixer.silence();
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
                    },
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
                            let source = if matches!(strike, Strike::Accept(_)) {
                                "tab"
                            } else {
                                "key"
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
            _stop: stop,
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
    degree: usize,
    seed: u32,
    last: Option<Instant>,
    voices: [Voice; 8],
    tab: RoughCue,
    startup: RoughCue,
    attack: f32,
    click_decay: f32,
}
impl Mixer {
    fn new(rate: u32) -> Self {
        let rate = rate as f32;
        Self {
            rate,
            degree: 0,
            seed: 0x243f_6a88,
            last: None,
            voices: Default::default(),
            tab: RoughCue::default(),
            startup: RoughCue::default(),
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
        // The rough cues never touch the typing walk, RNG or speed estimate.
        match key {
            Strike::Accept(chars) => {
                self.tab = RoughCue::tab(chars, self.rate);
                return;
            }
            Strike::Startup => {
                self.startup = RoughCue::startup(self.rate);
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
            Strike::Accept(_) | Strike::Startup => unreachable!(),
        };
        self.degree = degree;
        let hz = 293.66 * 2.0_f32.powf((SCALE[degree] as f32 + 0.11 * self.jitter()) / 12.);
        let samples = self.rate * length * (0.55 + 0.45 * speed);
        let voice = Voice {
            left: samples as u32,
            age: 0,
            ramp: self.attack,
            phase: 0.,
            step: TAU * hz / self.rate,
            level: 0.085 * force * (0.5 + 0.5 * speed) * (1. + 0.13 * self.jitter()),
            decay: (-5. / samples).exp(),
            click,
            partial: 4.8 + 0.8 * self.jitter(),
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
    fn silence(&mut self) {
        self.voices.fill(Voice::default());
        self.tab = RoughCue::default();
        self.startup = RoughCue::default();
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
        (mix + self.tab.sample() + self.startup.sample()).clamp(-1., 1.)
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
struct Pulse {
    hz: f32,
    delay: f32,
    end: f32,
    gain: f32,
}
impl Pulse {
    fn new(hz: f32, delay: f32, length: f32, gain: f32) -> Self {
        Self {
            hz,
            delay,
            end: delay + length,
            gain,
        }
    }
    fn sample(self, t: f32, texture: &Texture, noise: f32) -> (f32, f32) {
        if !(self.delay..self.end).contains(&t) {
            return (0., 0.);
        }
        let age = t - self.delay;
        // Hard attack, short noise burst, and a quiet detuned pulse pair with a falling pitch.
        let envelope =
            ((age + 0.00025) * 1250.).min(1.) * ((self.end - t) / (self.end - self.delay)).powi(3);
        let phase = age * self.hz * (1. + 0.20 / (1. + 45. * age));
        let pulse = |p: f32| f32::from(p.fract() < texture.duty) - texture.duty;
        let body = pulse(phase) + 0.55 * pulse(0.3 + phase * (1. + texture.detune));
        let click = (1. - age / 0.019).max(0.).powi(2);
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
}
impl RoughCue {
    fn new(family: Family, pulses: [Pulse; 3], rate: f32) -> Self {
        Self {
            family,
            end: pulses.iter().map(|pulse| pulse.end).fold(0., f32::max),
            pulses,
            phase: 1., // First sample in the next device buffer, without a resampling delay.
            step: family.texture().rate / rate,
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
    fn sample(&mut self) -> f32 {
        if self.end == 0. {
            return 0.;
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

/// Render startup and UTF-8 typing (LF = Return, U+0008 = Backspace, Tab through LF = acceptance).
pub(crate) fn render(script: &Path, out: &Path) -> Result<(), Box<dyn std::error::Error>> {
    const RATE: u32 = 48_000;
    let text = std::fs::read_to_string(script)?;
    let mut wav = hound::WavWriter::create(
        out,
        hound::WavSpec {
            channels: 1,
            sample_rate: RATE,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        },
    )?;
    let start = Instant::now();
    let mut mix = Mixer::new(RATE);
    let mut elapsed = 100;
    let mut write = |mix: &mut Mixer, ms| -> Result<(), hound::Error> {
        for _ in 0..u64::from(RATE) * ms / 1000 {
            wav.write_sample((mix.sample() * f32::from(i16::MAX)).round() as i16)?;
        }
        Ok(())
    };
    write(&mut mix, elapsed)?;
    mix.hit(Strike::Startup, start + Duration::from_millis(elapsed));
    write(&mut mix, 1750)?;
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
        write(&mut mix, gap)?;
        elapsed += gap;
    }
    write(&mut mix, 180)?;
    wav.finalize()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn melody_resolves_and_repeated_keys_vary() {
        let start = Instant::now();
        let mut mix = Mixer::new(48_000);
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
    fn rough_cues_do_not_change_typing_state_and_mute_clears_them() {
        let now = Instant::now();
        let mut mix = Mixer::new(48_000);
        mix.hit(Strike::Glyph('a'), now);
        let state = (mix.degree, mix.seed, mix.last);
        mix.hit(Strike::accept("word"), now);
        mix.hit(Strike::Startup, now);
        for _ in 0..100 {
            mix.sample();
        }
        assert_eq!((mix.degree, mix.seed, mix.last), state);
        assert!(mix.tab.tick > 0 && mix.startup.tick > 0);
        mix.silence();
        assert_eq!(mix.sample(), 0.);
    }

    #[test]
    fn burst_is_quieter_and_shorter_and_mix_returns_to_silence() {
        let start = Instant::now();
        let mut mix = Mixer::new(48_000);
        mix.hit(Strike::Enter, start + Duration::from_millis(500));
        mix.hit(Strike::Enter, start + Duration::from_millis(520));
        assert!(mix.voices[1].level < mix.voices[0].level);
        assert!(mix.voices[1].left < mix.voices[0].left);
        let peak = (0..4800).map(|_| mix.sample().abs()).fold(0., f32::max);
        assert!((0.01..0.2).contains(&peak));
        assert_eq!(mix.sample(), 0.);
    }
}
