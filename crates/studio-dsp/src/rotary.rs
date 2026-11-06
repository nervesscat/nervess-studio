//! Rotary speaker (Leslie 122/147): an 800 Hz crossover splits the signal into a treble horn
//! and a bass drum, each spinning at its own speed with its own inertia (the horn spins up in
//! about a second, the heavy drum takes several). Each rotor gives Doppler (a modulated
//! delay) and amplitude modulation, picked up by two virtual microphones for stereo.

use crate::{DelayLine, OnePole, TAU};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RotarySpeed {
    /// Rotors coast to a halt.
    Stop,
    /// Chorale: horn ≈ 0.8 Hz, drum ≈ 0.7 Hz.
    Slow,
    /// Tremolo: horn ≈ 6.7 Hz, drum ≈ 5.9 Hz.
    Fast,
}

#[derive(Debug, Clone)]
struct Rotor {
    phase: f32,
    speed: f32,
    target: f32,
    /// Per-sample approach coefficient towards the target speed.
    inertia: f32,
    line: DelayLine,
    centre: f32,
    depth: f32,
    am: f32,
}

impl Rotor {
    fn new(sr: f32, spin_up_seconds: f32, centre_ms: f32, depth_ms: f32, am: f32) -> Self {
        Self {
            phase: 0.0,
            speed: 0.0,
            target: 0.0,
            inertia: 1.0 - (-1.0 / (spin_up_seconds * sr)).exp(),
            line: DelayLine::with_seconds((centre_ms + depth_ms) * 0.001 + 0.002, sr),
            centre: centre_ms * 0.001 * sr,
            depth: depth_ms * 0.001 * sr,
            am,
        }
    }

    /// Two microphones on opposite sides of the cabinet.
    #[inline]
    fn process(&mut self, x: f32, sr: f32) -> (f32, f32) {
        self.speed += (self.target - self.speed) * self.inertia;
        self.phase += self.speed / sr;
        if self.phase >= 1.0 {
            self.phase -= 1.0;
        }
        self.line.write(x);
        let (s, c) = (self.phase * TAU).sin_cos();
        // Left mic sees the rotor approach while the right sees it recede.
        let l = self.line.read(self.centre + self.depth * s) * (1.0 - self.am * (0.5 + 0.5 * c));
        let r = self.line.read(self.centre - self.depth * s) * (1.0 - self.am * (0.5 - 0.5 * c));
        (l, r)
    }
}

#[derive(Debug, Clone)]
pub struct Rotary {
    horn: Rotor,
    drum: Rotor,
    split: [OnePole; 2],
    speed: RotarySpeed,
    sr: f32,
}

impl Rotary {
    pub fn new(sample_rate: f32) -> Self {
        let mut r = Self {
            horn: Rotor::new(sample_rate, 0.35, 1.2, 0.35, 0.55),
            drum: Rotor::new(sample_rate, 1.8, 1.0, 0.12, 0.3),
            split: [
                OnePole::new(800.0, sample_rate),
                OnePole::new(800.0, sample_rate),
            ],
            speed: RotarySpeed::Stop,
            sr: sample_rate,
        };
        // Start already turning at chorale speed.
        r.set_speed(RotarySpeed::Slow);
        r.horn.speed = r.horn.target;
        r.drum.speed = r.drum.target;
        r
    }

    pub fn speed(&self) -> RotarySpeed {
        self.speed
    }

    /// Changes the target speed; the rotors accelerate or brake towards it.
    pub fn set_speed(&mut self, speed: RotarySpeed) {
        self.speed = speed;
        let (horn, drum) = match speed {
            RotarySpeed::Stop => (0.0, 0.0),
            RotarySpeed::Slow => (0.8, 0.7),
            RotarySpeed::Fast => (6.7, 5.9),
        };
        self.horn.target = horn;
        self.drum.target = drum;
    }

    pub fn clear(&mut self) {
        self.horn.line.clear();
        self.drum.line.clear();
        for f in &mut self.split {
            f.reset();
        }
    }

    /// Current horn speed in Hz (for meters and tests).
    pub fn horn_hz(&self) -> f32 {
        self.horn.speed
    }

    #[inline]
    pub fn process(&mut self, x: f32) -> (f32, f32) {
        let low = self.split[0].lowpass(x);
        let low = self.split[1].lowpass(low);
        let high = x - low;
        let (hl, hr) = self.horn.process(high, self.sr);
        let (dl, dr) = self.drum.process(low, self.sr);
        (hl + dl, hr + dr)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotors_spin_up_with_inertia_and_output_is_stereo() {
        let sr = 48_000.0;
        let mut r = Rotary::new(sr);
        for _ in 0..24_000 {
            r.process(0.0);
        }
        assert!((r.horn_hz() - 0.8).abs() < 0.05);
        r.set_speed(RotarySpeed::Fast);
        for _ in 0..4_800 {
            r.process(0.0);
        }
        let partway = r.horn_hz();
        assert!(
            partway > 1.0 && partway < 6.7,
            "horn accelerates gradually: {partway}"
        );
        let mut diff = 0f32;
        for i in 0..24_000 {
            let x = 0.5 * (i as f32 * 1_000.0 / sr * TAU).sin();
            let (l, rr) = r.process(x);
            assert!(l.is_finite() && rr.is_finite() && l.abs() < 1.0 && rr.abs() < 1.0);
            diff = diff.max((l - rr).abs());
        }
        assert!(diff > 0.05, "diff {diff}");
    }
}
