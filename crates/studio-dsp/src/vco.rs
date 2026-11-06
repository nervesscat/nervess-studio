//! Analog-style VCO core with simultaneous saw, pulse and triangle outputs (mixable, as on
//! the Prophet-5 and most polysynths), PolyBLEP-corrected edges, and hard sync: the slave is
//! reset when the master wraps, at the sub-sample position where it wrapped.

#[derive(Debug, Clone, Copy, Default)]
pub struct VcoOut {
    pub saw: f32,
    pub pulse: f32,
    pub tri: f32,
    /// When the phase wrapped during this sample: how far past the wrap it is now, as a
    /// fraction of one sample (0..1). Feed this to a slave's `sync`.
    pub wrapped: Option<f32>,
}

#[derive(Debug, Clone)]
pub struct Vco {
    phase: f32,
    inc: f32,
    /// Pulse width 0..1 (0.5 = square).
    pub pw: f32,
}

impl Default for Vco {
    fn default() -> Self {
        Self {
            phase: 0.0,
            inc: 0.0,
            pw: 0.5,
        }
    }
}

impl Vco {
    pub fn set_freq(&mut self, hz: f32, sample_rate: f32) {
        self.inc = (hz / sample_rate).clamp(0.0, 0.5);
    }

    pub fn set_phase(&mut self, phase: f32) {
        self.phase = phase.rem_euclid(1.0);
    }

    pub fn phase(&self) -> f32 {
        self.phase
    }

    /// Hard sync: restart the cycle as the master did, `frac` of a sample ago.
    #[inline]
    pub fn sync(&mut self, frac: f32) {
        self.phase = (frac * self.inc).min(0.999_999);
    }

    #[inline]
    pub fn next(&mut self) -> VcoOut {
        let t = self.phase;
        let dt = self.inc;
        let pw = self.pw.clamp(0.02, 0.98);
        let saw = 2.0 * t - 1.0 - blep(t, dt);
        let mut pulse = if t < pw { 1.0 } else { -1.0 };
        pulse += blep(t, dt);
        pulse -= blep(crate::math::fract(t - pw + 1.0), dt);
        let tri = 1.0 - 4.0 * (t - 0.5).abs();
        self.phase += dt;
        let wrapped = if self.phase >= 1.0 {
            self.phase -= 1.0;
            Some(if dt > 0.0 { self.phase / dt } else { 0.0 })
        } else {
            None
        };
        VcoOut {
            saw,
            pulse,
            tri,
            wrapped,
        }
    }
}

#[inline]
fn blep(t: f32, dt: f32) -> f32 {
    if dt <= 0.0 {
        0.0
    } else if t < dt {
        let x = t / dt;
        x + x - x * x - 1.0
    } else if t > 1.0 - dt {
        let x = (t - 1.0) / dt;
        x * x + x + x + 1.0
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outputs_stay_in_range_and_sync_follows_the_master() {
        let sr = 48_000.0;
        let (mut master, mut slave) = (Vco::default(), Vco::default());
        master.set_freq(110.0, sr);
        slave.set_freq(317.0, sr);
        let mut wraps = 0;
        for _ in 0..48_000 {
            let m = master.next();
            if let Some(f) = m.wrapped {
                wraps += 1;
                slave.sync(f);
                assert!(slave.phase() < 0.01);
            }
            let s = slave.next();
            for x in [s.saw, s.pulse, s.tri] {
                assert!(x.is_finite() && x.abs() <= 1.1);
            }
        }
        assert!((109..=111).contains(&wraps), "wraps {wraps}");
    }
}
