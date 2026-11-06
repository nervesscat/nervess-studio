//! DC blocker: the output coupling capacitor of an analog synth, as a first-order high pass
//! (`y[n] = x[n] - x[n-1] + r * y[n-1]`) a few hertz up. Pulse waves off 50% duty, combined SID
//! waveforms and FM feedback all carry an offset that eats headroom and thumps at note edges.

#[derive(Debug, Clone, Copy)]
pub struct DcBlocker {
    r: f32,
    x1: f32,
    y1: f32,
}

impl DcBlocker {
    /// A blocker with its corner at `hz` (5-20 Hz keeps the bass intact).
    pub fn new(hz: f32, sample_rate: f32) -> Self {
        let r = (1.0 - std::f32::consts::TAU * hz / sample_rate).clamp(0.9, 0.99999);
        DcBlocker {
            r,
            x1: 0.0,
            y1: 0.0,
        }
    }

    #[inline]
    pub fn process(&mut self, x: f32) -> f32 {
        let y = x - self.x1 + self.r * self.y1;
        self.x1 = x;
        self.y1 = y;
        y
    }

    pub fn reset(&mut self) {
        self.x1 = 0.0;
        self.y1 = 0.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removes_an_offset_and_keeps_a_bass_note() {
        let sr = 48_000.0;
        let mut dc = DcBlocker::new(5.0, sr);
        let mut mean = 0.0;
        let mut peak = 0f32;
        for n in 0..48_000 {
            let x = 0.5 + (std::f32::consts::TAU * 60.0 * n as f32 / sr).sin() * 0.5;
            let y = dc.process(x);
            if n >= 24_000 {
                mean += y / 24_000.0;
                peak = peak.max(y.abs());
            }
        }
        assert!(mean.abs() < 1e-3, "mean {mean}");
        assert!(peak > 0.48 && peak < 0.52, "60 Hz peak {peak}");
    }
}
