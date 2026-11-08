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
    /// Per-sample approach coefficients towards the target speed, speeding up and braking.
    accel: f32,
    brake: f32,
    line: DelayLine,
    centre: f32,
    depth: f32,
    am: f32,
}

/// Per-sample one-pole coefficient for a time constant in seconds.
fn coef(seconds: f32, sr: f32) -> f32 {
    1.0 - (-1.0 / (seconds.max(1e-3) * sr)).exp()
}

impl Rotor {
    fn new(sr: f32, spin_up_seconds: f32, centre_ms: f32, depth_ms: f32, am: f32) -> Self {
        Self {
            phase: 0.0,
            speed: 0.0,
            target: 0.0,
            accel: coef(spin_up_seconds, sr),
            brake: coef(spin_up_seconds, sr),
            line: DelayLine::with_seconds((centre_ms + depth_ms) * 0.001 + 0.002, sr),
            centre: centre_ms * 0.001 * sr,
            depth: depth_ms * 0.001 * sr,
            am,
        }
    }

    /// Two microphones: the left at angle 0, the right `(sin, cos)` of its angle further
    /// round the cabinet (opposite sides by default).
    #[inline]
    fn process(&mut self, x: f32, sr: f32, mic: (f32, f32)) -> (f32, f32) {
        let k = if self.target > self.speed {
            self.accel
        } else {
            self.brake
        };
        self.speed += (self.target - self.speed) * k;
        self.phase += self.speed / sr;
        if self.phase >= 1.0 {
            self.phase -= 1.0;
        }
        self.line.write(x);
        let (s, c) = (self.phase * TAU).sin_cos();
        let (sa, ca) = mic;
        let (s2, c2) = (s * ca + c * sa, c * ca - s * sa);
        // With the mics opposite, the left sees the rotor approach while the right sees it
        // recede.
        let l =
            self.line.read_cubic(self.centre + self.depth * s) * (1.0 - self.am * (0.5 + 0.5 * c));
        let r = self.line.read_cubic(self.centre + self.depth * s2)
            * (1.0 - self.am * (0.5 + 0.5 * c2));
        (l, r)
    }

    fn clear(&mut self) {
        self.line.clear();
    }
}

#[derive(Debug, Clone)]
pub struct Rotary {
    horn: Rotor,
    drum: Rotor,
    split: [OnePole; 2],
    speed: RotarySpeed,
    /// `(horn, drum)` Hz at Slow and at Fast.
    slow: (f32, f32),
    fast: (f32, f32),
    /// `(sin, cos)` of the right microphone's angle from the left one.
    mic: (f32, f32),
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
            slow: (0.8, 0.7),
            fast: (6.7, 5.9),
            mic: (0.0, -1.0),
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
            RotarySpeed::Slow => self.slow,
            RotarySpeed::Fast => self.fast,
        };
        self.horn.target = horn;
        self.drum.target = drum;
    }

    /// Rotor speeds in Hz: `(horn, drum)` at Slow (chorale) and at Fast (tremolo). The
    /// rotors ramp to the new speeds like any other speed change.
    pub fn set_rates(&mut self, slow: (f32, f32), fast: (f32, f32)) {
        let c = |(h, d): (f32, f32)| (h.clamp(0.0, 20.0), d.clamp(0.0, 20.0));
        self.slow = c(slow);
        self.fast = c(fast);
        self.set_speed(self.speed);
    }

    /// Time constants in seconds of the rotors' approach to a new speed (about a third of
    /// the time to get there): the horn's and the drum's, speeding up and braking.
    pub fn set_spin_times(&mut self, horn: (f32, f32), drum: (f32, f32)) {
        self.horn.accel = coef(horn.0, self.sr);
        self.horn.brake = coef(horn.1, self.sr);
        self.drum.accel = coef(drum.0, self.sr);
        self.drum.brake = coef(drum.1, self.sr);
    }

    /// The angle between the two microphones, 0 (both in one place: mono) to 1 (opposite
    /// sides of the cabinet, the default: widest).
    pub fn set_mic_spread(&mut self, spread: f32) {
        let a = spread.clamp(0.0, 1.0) * std::f32::consts::PI;
        self.mic = a.sin_cos();
    }

    pub fn clear(&mut self) {
        self.horn.clear();
        self.drum.clear();
        for f in &mut self.split {
            f.reset();
        }
    }

    /// Clears the audio state and puts the rotors at their start position, already turning
    /// at the target speed: the same output for the same input after every reset.
    pub fn reset(&mut self) {
        self.clear();
        for r in [&mut self.horn, &mut self.drum] {
            r.phase = 0.0;
            r.speed = r.target;
        }
    }

    /// Current horn speed in Hz (for meters and tests).
    pub fn horn_hz(&self) -> f32 {
        self.horn.speed
    }

    /// Current drum speed in Hz.
    pub fn drum_hz(&self) -> f32 {
        self.drum.speed
    }

    /// The horn's and the drum's `(left, right)` microphone signals, separately.
    #[inline]
    pub fn process_split(&mut self, x: f32) -> [(f32, f32); 2] {
        let low = self.split[0].lowpass(x);
        let low = self.split[1].lowpass(low);
        let high = x - low;
        [
            self.horn.process(high, self.sr, self.mic),
            self.drum.process(low, self.sr, self.mic),
        ]
    }

    #[inline]
    pub fn process(&mut self, x: f32) -> (f32, f32) {
        let [(hl, hr), (dl, dr)] = self.process_split(x);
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

    #[test]
    fn mic_spread_and_spin_times() {
        let sr = 48_000.0;
        let mut r = Rotary::new(sr);
        r.set_mic_spread(0.0);
        for i in 0..4_800 {
            let (l, rr) = r.process((i as f32 * 0.07).sin());
            assert!((l - rr).abs() < 1e-5, "both mics in one place are mono");
        }
        // Custom rates and a quick ramp: the horn gets to its new fast speed.
        r.set_rates((1.0, 0.5), (7.0, 6.0));
        r.set_spin_times((0.05, 0.05), (1.0, 1.0));
        r.set_speed(RotarySpeed::Fast);
        for _ in 0..24_000 {
            r.process(0.0);
        }
        assert!((r.horn_hz() - 7.0).abs() < 0.01 && r.drum_hz() < 6.0);
        r.set_speed(RotarySpeed::Stop);
        r.reset();
        assert_eq!((r.horn_hz(), r.drum_hz()), (0.0, 0.0));
    }
}
