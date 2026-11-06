//! Level detection for dynamics processors: an envelope follower with separate attack and
//! release, and the static gain curve of a compressor (Giannoulis, Massberg and Reiss,
//! "Digital Dynamic Range Compressor Design", 2012).

/// Linear gain to dB, floored at -120 dB so silence stays finite.
#[inline]
pub fn lin_to_db(x: f32) -> f32 {
    20.0 * x.abs().max(1e-6).log10()
}

#[inline]
pub fn db_to_lin(db: f32) -> f32 {
    10f32.powf(db * 0.05)
}

/// One-pole coefficient that covers ~63% of a step in `ms`.
#[inline]
pub fn time_coeff(ms: f32, sample_rate: f32) -> f32 {
    (-1.0 / (ms.max(0.001) * 0.001 * sample_rate)).exp()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Detect {
    /// Follows the rectified signal: fast, catches transients.
    #[default]
    Peak,
    /// Follows the mean square (then the root): smoother, closer to loudness.
    Rms,
}

/// Branching one-pole follower: rises with the attack time, falls with the release time.
/// [`EnvelopeFollower::process`] detects and smooths a signal (linear out);
/// [`EnvelopeFollower::smooth`] smooths any value, e.g. a gain reduction in dB.
#[derive(Debug, Clone, Default)]
pub struct EnvelopeFollower {
    att: f32,
    rel: f32,
    detect: Detect,
    env: f32,
}

impl EnvelopeFollower {
    pub fn new(attack_ms: f32, release_ms: f32, detect: Detect, sample_rate: f32) -> Self {
        let mut f = Self {
            detect,
            ..Self::default()
        };
        f.set_times(attack_ms, release_ms, sample_rate);
        f
    }

    pub fn set_times(&mut self, attack_ms: f32, release_ms: f32, sample_rate: f32) {
        self.att = time_coeff(attack_ms, sample_rate);
        self.rel = time_coeff(release_ms, sample_rate);
    }

    pub fn set_detect(&mut self, detect: Detect) {
        self.detect = detect;
    }

    /// The current envelope (linear for `process`, whatever was fed for `smooth`).
    pub fn value(&self) -> f32 {
        match self.detect {
            Detect::Rms => self.env.sqrt(),
            Detect::Peak => self.env,
        }
    }

    pub fn reset(&mut self) {
        self.env = 0.0;
    }

    /// Smooths `target` with attack when it rises and release when it falls.
    #[inline]
    pub fn smooth(&mut self, target: f32) -> f32 {
        let a = if target > self.env {
            self.att
        } else {
            self.rel
        };
        self.env = target + (self.env - target) * a;
        self.env
    }

    /// Detects the level of one sample and returns the envelope (linear).
    #[inline]
    pub fn process(&mut self, x: f32) -> f32 {
        match self.detect {
            Detect::Peak => self.smooth(x.abs()),
            Detect::Rms => self.smooth(x * x).sqrt(),
        }
    }
}

/// Static compressor curve with a soft knee: maps a level in dB to the gain change in dB
/// (zero or negative).
#[derive(Debug, Clone, Copy)]
pub struct GainComputer {
    pub threshold_db: f32,
    pub ratio: f32,
    pub knee_db: f32,
}

impl Default for GainComputer {
    fn default() -> Self {
        Self {
            threshold_db: 0.0,
            ratio: 1.0,
            knee_db: 0.0,
        }
    }
}

impl GainComputer {
    #[inline]
    pub fn gain_db(&self, level_db: f32) -> f32 {
        let over = level_db - self.threshold_db;
        let slope = 1.0 / self.ratio.max(1.0) - 1.0;
        let w = self.knee_db.max(0.0);
        if 2.0 * over < -w {
            0.0
        } else if 2.0 * over.abs() <= w && w > 0.0 {
            let t = over + w * 0.5;
            slope * t * t / (2.0 * w)
        } else {
            slope * over
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follower_attack_and_release_times() {
        let sr = 48_000.0;
        let mut f = EnvelopeFollower::new(10.0, 100.0, Detect::Peak, sr);
        // After one attack time on a unit step it sits near 63%.
        let mut y = 0.0;
        for _ in 0..480 {
            y = f.process(1.0);
        }
        assert!((y - 0.632).abs() < 0.02, "{y}");
        for _ in 0..48_000 {
            f.process(1.0);
        }
        for _ in 0..4800 {
            y = f.process(0.0);
        }
        assert!((y - 0.368).abs() < 0.02, "{y}");
    }

    #[test]
    fn gain_computer_curve() {
        let c = GainComputer {
            threshold_db: -20.0,
            ratio: 4.0,
            knee_db: 0.0,
        };
        assert_eq!(c.gain_db(-30.0), 0.0);
        assert!((c.gain_db(-8.0) + 9.0).abs() < 1e-4);
        let soft = GainComputer { knee_db: 6.0, ..c };
        assert!(soft.gain_db(-20.0) < 0.0 && soft.gain_db(-20.0) > -1.0);
        assert_eq!(soft.gain_db(-24.0), 0.0);
        assert!((soft.gain_db(-8.0) + 9.0).abs() < 1e-4);
        assert!((lin_to_db(db_to_lin(-12.0)) + 12.0).abs() < 1e-3);
    }
}
