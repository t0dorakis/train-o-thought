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
            output,
        }
    }
    pub(crate) fn enabled(&self) -> bool {
        self.enabled
    }
    pub(crate) fn enable(&mut self, enabled: bool) {
        self.enabled = enabled;
        if let Some(output) = &self.output {
            output.enabled.store(enabled, Relaxed);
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
struct Output {
    keys: Producer<Hit>,
    enabled: Arc<AtomicBool>,
    _stop: mpsc::Sender<()>, // Dropping the editor disconnects the audio owner without joining it.
}
impl Output {
    fn start(probe: Probe) -> Option<Self> {
        let enabled = Arc::new(AtomicBool::new(true));
        let (keys, mut input) = RingBuffer::<Hit>::new(QUEUE_SIZE);
        let (stop, stopped) = mpsc::channel();
        let playing = enabled.clone();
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
                        let on = playing.load(Relaxed);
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
                            mixer.voices.fill(Voice::default());
                            mixer.resolve.fill(Voice::default());
                            data.fill(0.);
                        }
                        if let Some(report) = &mut report {
                            let filled = Instant::now();
                            for hit in hits[..count].iter().flatten() {
                                let _ = report.push((
                                    hit.strike,
                                    filled - hit.at,
                                    data.len() / channels,
                                    rate,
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
                        while let Ok((strike, elapsed, frames, rate)) = readings.pop() {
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
            enabled,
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
    delay: u32,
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
    resolve: [Voice; 2],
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
            resolve: Default::default(),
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
        if let Strike::Accept(chars) = key {
            self.accept(chars);
            return;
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
            Strike::Accept(_) => unreachable!(),
        };
        self.degree = degree;
        let hz = 293.66 * 2.0_f32.powf((SCALE[degree] as f32 + 0.11 * self.jitter()) / 12.);
        let samples = self.rate * length * (0.55 + 0.45 * speed);
        let voice = Voice {
            left: samples as u32,
            age: 0,
            delay: 0,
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
    fn accept(&mut self, chars: usize) {
        // A to D in the register of the current melody. Keep the key walk, RNG,
        // and speed estimate untouched so ordinary typing sounds the same.
        let root = if self.degree >= 5 { 587.32 } else { 293.66 };
        let note = |hz, delay, length: f32, level| {
            let samples = self.rate * length;
            Voice {
                left: samples as u32,
                delay: (self.rate * delay) as u32,
                ramp: 1. / (self.rate * 0.012),
                step: TAU * hz / self.rate,
                level,
                decay: (-4. / samples).exp(),
                ..Voice::default()
            }
        };
        self.resolve = [
            note(440., 0., 0.080, 0.043),
            note(root, 0.045, 0.095 + chars as f32 * 0.002, 0.061),
        ];
    }
    fn sample(&mut self) -> f32 {
        let mut mix = 0.;
        for v in self
            .voices
            .iter_mut()
            .chain(&mut self.resolve)
            .filter(|v| v.left > 0)
        {
            if v.delay > 0 {
                v.delay -= 1;
                continue;
            }
            let ramp = ((v.age + 1) as f32 * v.ramp).min(1.);
            let tail = (v.left as f32 * v.ramp).min(1.);
            mix += v.level * ramp * tail * (v.phase.sin() + v.click * (v.partial * v.phase).sin());
            v.phase += v.step;
            v.age += 1;
            v.left -= 1;
            v.click *= self.click_decay;
            v.level = if v.left == 0 { 0. } else { v.level * v.decay };
        }
        mix.clamp(-1., 1.)
    }
}

/// Render UTF-8 typing (LF = Return, U+0008 = Backspace, Tab through LF = acceptance).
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
    fn accept_resolves_quietly_without_changing_typing_state() {
        let now = Instant::now();
        let mut mix = Mixer::new(48_000);
        mix.hit(Strike::Glyph('a'), now);
        let state = (mix.degree, mix.seed, mix.last);
        mix.hit(Strike::accept("word"), now);
        let short = mix.resolve[1].left;
        mix.hit(Strike::accept("A much longer sentence."), now);
        assert!(mix.resolve[1].left > short);
        assert_eq!(mix.resolve[1].step, TAU * 293.66 / 48_000.);
        assert_eq!((mix.degree, mix.seed, mix.last), state);
        assert!(matches!(
            Strike::accept(&"é".repeat(100)),
            Strike::Accept(48)
        ));

        mix.voices.fill(Voice::default());
        let peak = (0..12_000).map(|_| mix.sample().abs()).fold(0., f32::max);
        assert!((0.015..0.06).contains(&peak));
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
