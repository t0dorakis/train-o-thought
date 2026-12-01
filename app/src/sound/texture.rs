//! One sustained denoising voice, steered by the latest mask fraction. No
//! oscillator, envelope or grain clock is restarted by a model frame.
use super::{Palette, TAU, bent_cosine};

pub(super) struct TextureVoice {
    rate: f32,
    target: usize,
    gain: f32,
    density: f32,
    level: f32,
    palette: Palette,
    smooth: f32,
    phase: f32,
    flutter: f32,
    clock: f32,
    held: f32,
    noise: f32,
    seed: u32,
}

impl TextureVoice {
    // Zero means stopped. One means still running but with no masked tokens
    // left (e.g. between the last state and the final text frame).
    pub(super) const FULL: usize = 1025;
    pub(super) const FUSE: usize = Self::FULL + 1;

    pub(super) fn density(masked: usize, total: usize) -> usize {
        1 + ((masked.min(total) as f32 / total.max(1) as f32) * 1024.).round() as usize
    }

    pub(super) fn new(rate: f32) -> Self {
        Self {
            rate,
            target: 0,
            gain: 0.,
            density: 1.,
            level: 0.,
            palette: Palette::Warm,
            smooth: 1. - (-1. / (0.022 * rate)).exp(),
            phase: 0.,
            flutter: 0.,
            clock: 1.,
            held: 0.,
            noise: 0.,
            seed: 0xa4ca_77b1,
        }
    }

    pub(super) fn clear(&mut self) {
        *self = Self::new(self.rate);
    }

    pub(super) fn target(&mut self, state: usize, palette: Palette) {
        if state != 0 && self.level == 0. {
            self.palette = palette;
            self.density = 1.;
            self.gain = if state == Self::FUSE { 0.22 } else { 1. };
        }
        self.target = state;
    }

    pub(super) fn sample(&mut self) -> f32 {
        if self.target == 0 {
            if self.level == 0. {
                return 0.;
            }
            // Release in at most 3 ms even if stopped midway through attack.
            self.level = (self.level - 1. / (0.003 * self.rate)).max(0.);
        } else {
            self.level = (self.level + 1. / (0.014 * self.rate)).min(1.);
            let density = (self.target.min(Self::FULL) - 1) as f32 / 1024.;
            let gain = if self.target == Self::FUSE { 0.22 } else { 1. };
            self.gain += self.smooth * (gain - self.gain);
            self.density += self.smooth * (density - self.density);
        }

        let d = self.density;
        let bright = 1. - d;
        let rough = self.palette == Palette::Rough;
        let rate = if rough { 11_025. } else { self.rate };
        self.clock += rate / self.rate;
        if self.clock >= 1. {
            self.clock = self.clock.fract();
            self.seed ^= self.seed << 13;
            self.seed ^= self.seed >> 17;
            self.seed ^= self.seed << 5;
            let white = (self.seed >> 8) as f32 / 8_388_608. - 1.;
            self.noise += ((270. + 1320. * bright) / rate) * (white - self.noise);
            self.phase = (self.phase + (125. + 155. * bright) / rate).fract();
            self.flutter = (self.flutter + (11. + 24. * d) / rate).fract();
            let grain = 0.5 + 0.5 * (TAU * self.flutter).cos();
            let body = if rough {
                let grit = 0.58 * bent_cosine(self.phase, 0.22 + 0.42 * d) + 0.42 * self.noise;
                (grit * 16.).round() / 16.
            } else {
                let pitch = TAU * self.phase;
                0.24 * pitch.sin() + (0.03 + 0.11 * bright) * (2. * pitch).sin() + 0.62 * self.noise
            };
            self.held = body * (0.48 + 0.52 * grain) * (0.024 + 0.025 * d);
        }
        self.held * self.level * self.gain
    }
}
