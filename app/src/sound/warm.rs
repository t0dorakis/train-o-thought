//! Device-rate, sample-free voices. Inspired by generic synth techniques, not firmware code.
use super::{Cue, TAU};

const ROOT: f32 = 293.66;
const ROOM: [(f32, f32); 4] = [(0.013, 0.36), (0.021, -0.29), (0.032, 0.21), (0.047, 0.14)];
const ECHO: [(f32, f32); 3] = [(0.075, 0.05), (0.150, 0.015), (0.225, 0.0045)];

pub(super) fn pitch(semitones: i8) -> f32 {
    ROOT * 2_f32.powf(f32::from(semitones) / 12.)
}

fn pole(hz: f32, rate: f32) -> f32 {
    1. - (-TAU * hz.min(rate * 0.45) / rate).exp()
}

fn knee(x: f32) -> f32 {
    let peak = x.abs() - 0.5;
    if peak > 0. {
        x.signum() * (0.5 + 0.5 * (2. * peak).tanh())
    } else {
        x
    }
}

fn sin(phase: f32) -> f32 {
    (TAU * phase).sin()
}

fn triangle(phase: f32) -> f32 {
    // A band-limited approximation at our cue pitches, not a table or a sharp corner.
    0.9 * (sin(phase) - sin(3. * phase) / 9. + sin(5. * phase) / 25.)
}

fn saw(phase: f32, step: f32) -> f32 {
    let f = phase.fract();
    let edge = if f < step {
        -(1. - f / step).powi(2)
    } else if f > 1. - step {
        (1. + (f - 1.) / step).powi(2)
    } else {
        0.
    };
    2. * f - 1. - edge
}

#[derive(Clone, Copy, Default)]
pub(super) enum Color {
    Felt,
    Sub,
    Muted,
    Pluck,
    Organ,
    #[default]
    Tine,
    Wood,
    Bell,
    Bloom,
    Breath,
    Grain,
    Thud,
}
impl Color {
    // Attack, cutoff at D4, and an initial filter boost (or a dark-to-light bloom).
    fn shape(self) -> (f32, f32, f32) {
        match self {
            Self::Felt | Self::Sub => (0.002, 1100., 0.8),
            Self::Muted => (0.003, 620., 0.35),
            Self::Pluck => (0.004, 950., 1.7),
            Self::Organ => (0.008, 1100., 0.55),
            Self::Tine => (0.003, 1180., 0.8),
            Self::Wood => (0.004, 760., 0.55),
            Self::Bell => (0.005, 1200., 1.1),
            Self::Bloom => (0.008, 1120., -0.72),
            Self::Breath => (0.006, 650., 2.3),
            Self::Grain => (0.003, 950., 1.3),
            Self::Thud => (0.005, 600., 0.35),
        }
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct Note {
    color: Color,
    delay: u32,
    frames: u32,
    age: u32,
    rate: f32,
    phase: f32,
    step: f32,
    glide: f32, // Fractional step change over 70 ms.
    twin: f32,
    gain: f32,
    envelope: f32,
    decay: f32,
    attack: f32,
    cutoff: f32,
    sweep: f32,
    filter: [f32; 2],
    seed: u32,
}
impl Note {
    pub(super) fn new(
        color: Color,
        hz: f32,
        delay: f32,
        length: f32,
        gain: f32,
        rate: f32,
    ) -> Self {
        let (attack, cutoff, sweep) = color.shape();
        Self {
            color,
            delay: (delay * rate).round() as u32,
            frames: (length * rate).round() as u32,
            rate,
            step: hz / rate,
            gain,
            envelope: 1.,
            decay: (-6.9 / ((length - attack) * rate).max(1.)).exp(),
            attack: attack * rate,
            cutoff: cutoff * (hz / ROOT).sqrt(),
            sweep,
            seed: 0x5367_a91b ^ hz.to_bits(),
            ..Self::default()
        }
    }
    pub(super) fn level(&self) -> f32 {
        if self.age < self.frames {
            self.gain * self.envelope
        } else {
            0.
        }
    }
    fn end(&self) -> u32 {
        self.delay + self.frames
    }
    pub(super) fn sample(&mut self) -> f32 {
        if self.delay > 0 {
            self.delay -= 1;
            return 0.;
        }
        if self.age >= self.frames {
            return 0.;
        }
        let t = self.age as f32 / self.rate;
        let p = self.phase;
        let fundamental = sin(p);
        let strike = |tau: f32| (-t / tau).exp();
        let step = self.step * (1. + self.glide * (t / 0.070).min(1.));
        let body = match self.color {
            Color::Felt | Color::Sub | Color::Muted => {
                fundamental
                    + 0.32 * sin(2. * p) * strike(0.012)
                    + match self.color {
                        Color::Sub => 0.34 * sin(0.5 * p),
                        Color::Felt => 0.16 * sin(3. * p) * strike(0.007),
                        _ => 0.,
                    }
            }
            Color::Pluck => 0.83 * saw(p, step) + 0.37 * saw(2. * p, 2. * step),
            Color::Organ => {
                fundamental
                    + 0.51 * sin(0.5 * p)
                    + 0.39 * sin(2. * p)
                    + 0.19 * sin(3. * p)
                    + 0.16 * sin(4. * p)
                    + 0.22 * sin(1.5 * p)
                    + 0.32 * sin(self.twin)
            }
            Color::Tine => fundamental + 0.42 * triangle(4. * p) * strike(0.009),
            Color::Wood => triangle(p) + 0.44 * sin(2. * p),
            Color::Bell => {
                fundamental * (1. + 0.55 * sin(2. * p) * strike(0.06)) + 0.20 * sin(self.twin)
            }
            Color::Bloom => 0.70 * saw(p, step) + 0.36 * sin(2. * p),
            Color::Breath | Color::Grain => {
                self.seed ^= self.seed << 13;
                self.seed ^= self.seed >> 17;
                self.seed ^= self.seed << 5;
                let noise = (self.seed >> 8) as f32 / 8_388_608. - 1.;
                if matches!(self.color, Color::Breath) {
                    0.58 * saw(p, step) + 0.77 * noise * (t / 0.024).min(1.)
                } else {
                    0.82 * fundamental + self.sweep * 0.58 * noise * strike(0.023)
                }
            }
            Color::Thud => 0.85 * (saw(p, step) - saw(p + 0.32, step)) + 0.65 * triangle(p),
        };
        // Cascaded real poles (no resonant peak), with half-key tracking and a brief sweep.
        let a = pole(self.cutoff * (1. + self.sweep * strike(0.036)), self.rate);
        self.filter[0] += a * (body - self.filter[0]);
        self.filter[1] += a * (self.filter[0] - self.filter[1]);
        // Two cycles keep both the integer and half-integer drawbars phase continuous.
        self.phase = (p + step) % 2.;
        if matches!(self.color, Color::Organ | Color::Bell) {
            self.twin = (self.twin + 1.004 * step).fract();
        }
        let attack = (self.age as f32 / self.attack).min(1.);
        let tail = ((self.frames - self.age - 1) as f32 / (0.004 * self.rate)).min(1.);
        self.age += 1;
        if attack == 1. {
            self.envelope *= self.decay;
        }
        self.gain * attack * tail * self.envelope * knee(1.6 * self.filter[1])
    }
}

#[derive(Default)]
pub(super) struct Phrase {
    notes: [Note; 4],
    echo: bool,
}
impl Phrase {
    fn new(color: Color, rate: f32, gain: f32, notes: &[(i8, u16, u16)]) -> Self {
        let mut phrase = Self::default();
        for (note, &(pitch_offset, at, ms)) in phrase.notes.iter_mut().zip(notes) {
            *note = Note::new(
                color,
                pitch(pitch_offset),
                f32::from(at) / 1000.,
                f32::from(ms) / 1000.,
                gain,
                rate,
            );
        }
        phrase
    }
    pub(super) fn startup(rate: f32) -> Self {
        Self {
            echo: true,
            ..Self::new(
                Color::Organ,
                rate,
                0.042,
                &[(-12, 0, 720), (-5, 155, 650), (0, 320, 570)],
            )
        }
    }
    pub(super) fn tab(chars: usize, rate: f32) -> Self {
        let tail = 84 + 2 * chars.min(48) as u16;
        Self::new(
            Color::Pluck,
            rate,
            0.065,
            &[(0, 0, 93), (4, 18, 98), (7, 36, tail)],
        )
    }
    pub(super) fn interaction(cue: Cue, rate: f32) -> Self {
        use Color::*;
        use Cue::*;
        let (color, notes): (_, &[(i8, u16, u16)]) = match cue {
            RewriteMark => (Tine, &[(2, 0, 44), (4, 16, 54)]),
            Dissolve => (Breath, &[(-5, 0, 180)]),
            Cue::Grain(masked) => {
                let n = masked.clamp(1, 24) as u16;
                let degree = [12, 9, 7, 4, 2, 0][usize::from(n - 1) / 4];
                let mut grain = Self::new(Color::Grain, rate, 0.055, &[(degree, 0, 28 + 3 * n)]);
                grain.notes[0].sweep = f32::from(n) * 0.085;
                if n > 3 {
                    grain.notes[1] = Note::new(
                        Color::Grain,
                        pitch(degree + 12),
                        f32::from(22 - n / 2) / 1000.,
                        0.029,
                        0.022,
                        rate,
                    );
                    grain.notes[1].sweep = grain.notes[0].sweep;
                }
                return grain;
            }
            Land => {
                let mut phrase = Self::new(Bloom, rate, 0.064, &[(0, 0, 194)]);
                phrase.notes[1] = Note::new(Felt, pitch(7), 0.087, 0.106, 0.043, rate);
                return phrase;
            }
            RewriteUp => (Tine, &[(0, 0, 39), (7, 16, 53)]),
            RewriteDown => (Tine, &[(7, 0, 39), (0, 16, 60)]),
            RewriteKeep => (Pluck, &[(4, 0, 56), (0, 31, 104)]),
            Restore => (Wood, &[(0, 0, 52), (-5, 28, 73)]),
            Word => (Felt, &[(9, 0, 44)]),
            WordPick => (Tine, &[(12, 0, 54)]),
            WordKeep => (Sub, &[(7, 0, 43), (2, 23, 64)]),
            Download => (Pluck, &[(-12, 0, 51), (-5, 24, 57), (0, 49, 82)]),
            Use => (Sub, &[(-5, 0, 55), (0, 25, 82)]),
            Remove => (Thud, &[(-5, 0, 62), (-12, 31, 78)]),
            Confirm => (Wood, &[(-5, 0, 51), (0, 31, 52), (-12, 58, 86)]),
            Keep => (Pluck, &[(7, 0, 42), (4, 22, 77)]),
            Cancel => (Muted, &[(0, 0, 41), (-12, 22, 63)]),
            ToggleOn => (Tine, &[(7, 0, 59)]),
            ToggleOff => (Tine, &[(4, 0, 62)]),
            Creativity => (Tine, &[(9, 0, 39), (14, 12, 54)]),
            Length => (Sub, &[(-3, 0, 57), (4, 21, 93)]),
            TextOn => (Felt, &[(2, 0, 50), (9, 25, 61)]),
            TextOff => (Muted, &[(9, 0, 50), (2, 25, 61)]),
            Share => (Tine, &[(0, 0, 29), (2, 15, 32), (4, 30, 38)]),
            OpenPrompt => (Wood, &[(-12, 0, 69), (0, 32, 92)]),
            OpenText => (Felt, &[(-3, 0, 46), (2, 20, 73)]),
            NewText => (Pluck, &[(0, 0, 55), (2, 19, 64), (9, 41, 85)]),
            SettingsIn => (Sub, &[(-12, 0, 57), (-5, 26, 71), (0, 55, 86)]),
            SettingsOut => (Sub, &[(0, 0, 57), (-5, 26, 71), (-12, 55, 86)]),
            Back => {
                let mut phrase = Self::new(Wood, rate, 0.064, &[(0, 0, 90)]);
                phrase.notes[0].glide = 2_f32.powf(-5. / 12.) - 1.;
                return phrase;
            }
            DownloadDone => {
                return Self {
                    echo: true,
                    ..Self::new(
                        Bell,
                        rate,
                        0.044,
                        &[(0, 0, 335), (4, 25, 335), (7, 50, 335), (12, 75, 335)],
                    )
                };
            }
            Error => (Thud, &[(-12, 0, 108), (-17, 67, 123)]),
        };
        Self::new(color, rate, 0.055, notes)
    }
}

/// Fixed, dark early reflections: a finite small room (5% wet), with optional
/// feedback-style echo taps. Memory is allocated once, never on the audio callback.
pub(super) struct Lane {
    phrase: Phrase,
    buffer: Vec<f32>,
    reflections: [(usize, f32); ROOM.len()],
    echoes: [(usize, f32); ECHO.len()],
    damp: f32,
    low: f32,
    age: usize,
    dry_end: usize,
    end: usize,
    last: f32,
    held: f32,
    release: f32,
    fade: f32,
}
impl Lane {
    pub(super) fn new(rate: f32, long_echo: bool) -> Self {
        let taps = |(delay, gain): (f32, f32)| ((delay * rate).round() as usize, gain);
        let reflections = ROOM.map(taps);
        let echoes = ECHO.map(taps);
        let max_delay = if long_echo {
            echoes.last()
        } else {
            reflections.last()
        }
        .unwrap()
        .0;
        Self {
            phrase: Phrase::default(),
            buffer: vec![0.; max_delay + 1],
            reflections,
            echoes,
            damp: pole(4000., rate),
            low: 0.,
            age: 0,
            dry_end: 0,
            end: 0,
            last: 0.,
            held: 0.,
            release: 0.,
            fade: 1. / (0.003 * rate),
        }
    }
    pub(super) fn hit(&mut self, phrase: Phrase) {
        self.release();
        self.dry_end = phrase
            .notes
            .iter()
            .map(|n| n.end() as usize)
            .max()
            .unwrap_or(0);
        let tail = if phrase.echo {
            self.echoes.last()
        } else {
            self.reflections.last()
        }
        .unwrap()
        .0;
        self.end = self.dry_end + tail;
        self.phrase = phrase;
        self.age = 0;
        self.low = 0.;
    }
    pub(super) fn clear(&mut self) {
        self.end = 0;
        self.last = 0.;
        self.held = 0.;
        self.release = 0.;
    }
    pub(super) fn release(&mut self) {
        if self.age < self.end {
            self.held = self.last + self.held * self.release;
            self.release = 1.;
        }
        self.end = 0;
        self.last = 0.;
    }
    pub(super) fn sample(&mut self) -> f32 {
        let tail = self.held * self.release;
        self.release = (self.release - self.fade).max(0.);
        if self.age >= self.end {
            return tail;
        }
        let dry: f32 = self.phrase.notes.iter_mut().map(Note::sample).sum();
        self.low = if self.age < self.dry_end {
            self.low + self.damp * (dry - self.low)
        } else {
            0.
        };
        let index = self.age % self.buffer.len();
        let tap = |(delay, gain): (usize, f32)| {
            if self.age >= delay {
                self.buffer[(index + self.buffer.len() - delay) % self.buffer.len()] * gain
            } else {
                0.
            }
        };
        let room = self.reflections.into_iter().map(tap).sum::<f32>();
        let echo = if self.phrase.echo {
            self.echoes.into_iter().map(tap).sum()
        } else {
            0.
        };
        self.buffer[index] = self.low;
        self.age += 1;
        // Fade filtered residue too, so the last reflection reaches exact zero.
        let end = (((self.end - self.age) as f32) * self.fade).min(1.);
        self.last = end * (0.95 * dry + 0.05 * room + echo);
        self.last + tail
    }
}
