//! Band-limited oscillators.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Waveform {
    Sine,
    Saw,
    Square,
    Triangle,
}

/// Oscillator with PolyBLEP anti-aliasing on the saw and square edges.
#[derive(Debug, Clone)]
pub struct PolyBlepOsc {
    phase: f32,
    inc: f32,
    pub waveform: Waveform,
    /// Pulse width for the square, 0..1.
    pub pulse_width: f32,
    tri_state: f32,
}

impl PolyBlepOsc {
    pub fn new(waveform: Waveform) -> Self {
        Self {
            phase: 0.0,
            inc: 0.0,
            waveform,
            pulse_width: 0.5,
            tri_state: 0.0,
        }
    }

    pub fn set_freq(&mut self, hz: f32, sample_rate: f32) {
        self.inc = (hz / sample_rate).clamp(0.0, 0.5);
    }

    pub fn reset(&mut self, phase: f32) {
        self.phase = phase.fract();
        self.tri_state = 0.0;
    }

    #[inline]
    pub fn next(&mut self) -> f32 {
        let t = self.phase;
        let dt = self.inc;
        let out = match self.waveform {
            Waveform::Sine => (t * crate::TAU).sin(),
            Waveform::Saw => 2.0 * t - 1.0 - poly_blep(t, dt),
            Waveform::Square | Waveform::Triangle => {
                let pw = self.pulse_width.clamp(0.01, 0.99);
                let mut sq = if t < pw { 1.0 } else { -1.0 };
                sq += poly_blep(t, dt);
                sq -= poly_blep(crate::math::fract(t - pw + 1.0), dt);
                if self.waveform == Waveform::Triangle {
                    // Leaky integration of the band-limited square.
                    self.tri_state = dt * 4.0 * sq + (1.0 - dt) * self.tri_state;
                    self.tri_state
                } else {
                    sq
                }
            }
        };
        self.phase += dt;
        if self.phase >= 1.0 {
            self.phase -= 1.0;
        }
        out
    }
}

#[inline]
fn poly_blep(t: f32, dt: f32) -> f32 {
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
    fn saw_stays_in_range_and_has_no_dc() {
        let mut o = PolyBlepOsc::new(Waveform::Saw);
        o.set_freq(440.0, 48_000.0);
        let s: Vec<f32> = (0..48_000).map(|_| o.next()).collect();
        assert!(s.iter().all(|x| x.abs() <= 1.1));
        let mean = s.iter().sum::<f32>() / s.len() as f32;
        assert!(mean.abs() < 0.01, "mean {mean}");
    }
}
