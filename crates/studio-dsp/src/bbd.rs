//! Bucket-brigade (BBD) delay: a modulated delay line with the BBD's band-limited, slightly
//! saturated sound, and the Roland Juno-60/106 stereo chorus built on two of them.

use crate::{DelayLine, Lfo, LfoShape, OnePole};

/// One BBD chip with its anti-aliasing and reconstruction filters (two poles each side).
/// The buffer is sized in `new`; `process` never allocates.
#[derive(Debug, Clone)]
pub struct Bbd {
    line: DelayLine,
    pre: [OnePole; 2],
    post: [OnePole; 2],
    sr: f32,
}

impl Bbd {
    /// A BBD that can delay up to `max_ms`, with the usual ~8 kHz bandwidth.
    pub fn new(max_ms: f32, sample_rate: f32) -> Self {
        let mut b = Self {
            line: DelayLine::with_seconds(max_ms * 0.001, sample_rate),
            pre: Default::default(),
            post: Default::default(),
            sr: sample_rate,
        };
        b.set_bandwidth(8_000.0);
        b
    }

    /// Cutoff of the pre and post low-passes: lower is darker and murkier.
    pub fn set_bandwidth(&mut self, hz: f32) {
        for f in self.pre.iter_mut().chain(self.post.iter_mut()) {
            f.set(hz, self.sr);
        }
    }

    pub fn clear(&mut self) {
        self.line.clear();
        for f in self.pre.iter_mut().chain(self.post.iter_mut()) {
            f.reset();
        }
    }

    /// Delay in samples that `ms` milliseconds corresponds to at this sample rate.
    pub fn ms_to_samples(&self, ms: f32) -> f32 {
        ms * 0.001 * self.sr
    }

    /// Feeds `x` and returns the wet signal `delay` samples (fractional) back.
    #[inline]
    pub fn process(&mut self, x: f32, delay: f32) -> f32 {
        let v = self.pre[0].lowpass(x);
        let v = self.pre[1].lowpass(v);
        let y = self.line.read_cubic(delay);
        // The bucket chain compresses gently before it clips.
        self.line.write(soft_clip(v));
        let y = self.post[0].lowpass(y);
        self.post[1].lowpass(y)
    }
}

#[inline]
fn soft_clip(x: f32) -> f32 {
    let x = x.clamp(-3.0, 3.0);
    x * (27.0 + x * x) / (27.0 + 9.0 * x * x)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JunoChorusMode {
    Off,
    /// Slow, wide: triangle at 0.51 Hz.
    I,
    /// Faster, the classic thick Juno pad: 0.86 Hz.
    II,
    /// Both buttons: a fast, shallow vibrato-like shimmer.
    Both,
}

/// The Juno chorus: one triangle LFO sweeping two BBDs in anti-phase, each mixed with the dry
/// signal for the left and right outputs.
#[derive(Debug, Clone)]
pub struct JunoChorus {
    left: Bbd,
    right: Bbd,
    lfo: Lfo,
    mode: JunoChorusMode,
    centre: f32,
    depth: f32,
    sr: f32,
}

impl JunoChorus {
    pub fn new(sample_rate: f32) -> Self {
        let mut c = Self {
            left: Bbd::new(10.0, sample_rate),
            right: Bbd::new(10.0, sample_rate),
            lfo: Lfo::new(LfoShape::Triangle),
            mode: JunoChorusMode::Off,
            centre: 0.0,
            depth: 0.0,
            sr: sample_rate,
        };
        c.set_mode(JunoChorusMode::I);
        c
    }

    pub fn mode(&self) -> JunoChorusMode {
        self.mode
    }

    pub fn set_mode(&mut self, mode: JunoChorusMode) {
        if mode == self.mode {
            return;
        }
        // Rate (Hz) and the delay sweep (min, max ms) of each mode, from the Juno-60 circuit.
        let (rate, min_ms, max_ms) = match mode {
            JunoChorusMode::Off | JunoChorusMode::I => (0.513, 1.66, 5.35),
            JunoChorusMode::II => (0.863, 1.66, 5.35),
            JunoChorusMode::Both => (9.75, 3.3, 3.7),
        };
        self.mode = mode;
        self.lfo.set_rate(rate, self.sr);
        let ms = self.sr * 0.001;
        self.centre = 0.5 * (min_ms + max_ms) * ms;
        self.depth = 0.5 * (max_ms - min_ms) * ms;
    }

    pub fn clear(&mut self) {
        self.left.clear();
        self.right.clear();
    }

    /// Mono in, stereo out. Off passes the input through on both sides.
    #[inline]
    pub fn process(&mut self, x: f32) -> (f32, f32) {
        if self.mode == JunoChorusMode::Off {
            return (x, x);
        }
        let m = self.lfo.next();
        let l = self.left.process(x, self.centre + self.depth * m);
        let r = self.right.process(x, self.centre - self.depth * m);
        ((x + l) * 0.6, (x + r) * 0.6)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chorus_is_stereo_finite_and_off_is_dry() {
        let sr = 48_000.0;
        let mut c = JunoChorus::new(sr);
        c.set_mode(JunoChorusMode::II);
        let mut diff = 0.0f32;
        for i in 0..24_000 {
            let x = (i as f32 * 440.0 / sr * crate::TAU).sin() * 0.5;
            let (l, r) = c.process(x);
            assert!(l.is_finite() && r.is_finite() && l.abs() < 1.5 && r.abs() < 1.5);
            diff = diff.max((l - r).abs());
        }
        assert!(diff > 0.01, "L and R should differ, max diff {diff}");
        c.set_mode(JunoChorusMode::Off);
        assert_eq!(c.process(0.25), (0.25, 0.25));
    }
}
