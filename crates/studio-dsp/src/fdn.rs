//! Feedback delay network: eight modulated delay lines mixed by a Householder matrix, with
//! per-line two-band decay so the reverb time tracks a target RT60. The tank of a digital
//! hall (Lexicon / REV7 style).

use crate::delay::DelayLine;
use crate::lfo::{Drift, Lfo, LfoShape};
use crate::onepole::{OnePole, Smoother};

/// Number of delay lines in [`Fdn`].
pub const FDN_LINES: usize = 8;

/// Spread of the per-line LFO rates around the set rate, so the lines never move together.
const RATE_SPREAD: [f32; FDN_LINES] = [1.0, 0.83, 1.17, 0.91, 1.09, 0.77, 1.23, 0.97];

/// The modulation (at most a few Hz) is computed once every this many samples and ramped
/// linearly in between: eight sines and eight cosines per sample were most of the tank's cost.
const MOD_BLOCK: u32 = 16;

#[derive(Debug, Clone)]
struct Line {
    line: DelayLine,
    len: Smoother,
    xover: OnePole,
    damp: OnePole,
    g_low: f32,
    g_mid: f32,
    lfo: Lfo,
    drift: Drift,
    seed: u32,
    /// Current modulation offset (samples) and its per-sample ramp to the next control point.
    m: f32,
    m_inc: f32,
}

/// An 8-line FDN. Feed it eight inputs per sample with [`Fdn::process`]; it returns the eight
/// line outputs (after damping), which are uncorrelated enough to be summed with different
/// signs into left and right.
///
/// Stable by construction: the Householder matrix is lossless and every line's loop gain is
/// below one at all frequencies (unless frozen, where it is exactly one).
#[derive(Debug, Clone)]
pub struct Fdn {
    lines: [Line; FDN_LINES],
    sr: f32,
    rt60: f32,
    low_mult: f32,
    xover_hz: f32,
    damp_hz: f32,
    mod_rate: f32,
    mod_depth: f32,
    /// Scales the modulation: 1 normally, glides to 0 when frozen.
    mod_amount: Smoother,
    freeze: bool,
    /// Samples left before the next modulation control point.
    mod_countdown: u32,
}

impl Fdn {
    /// Lines that can hold up to `max_delay` samples (lengths plus modulation).
    pub fn new(max_delay: usize, sample_rate: f32) -> Self {
        let lines = std::array::from_fn(|i| {
            let seed = 0x9E37_79B9u32.wrapping_mul(i as u32 + 1);
            let mut lfo = Lfo::new(LfoShape::Sine);
            lfo.set_phase(i as f32 / FDN_LINES as f32);
            Line {
                line: DelayLine::new(max_delay + 4),
                len: Smoother::new((max_delay / 2) as f32, 60.0, sample_rate),
                xover: OnePole::new(250.0, sample_rate),
                damp: OnePole::new(8_000.0, sample_rate),
                g_low: 0.0,
                g_mid: 0.0,
                lfo,
                drift: Drift::new(seed),
                seed,
                m: 0.0,
                m_inc: 0.0,
            }
        });
        let mut f = Self {
            lines,
            sr: sample_rate,
            rt60: 2.0,
            low_mult: 1.0,
            xover_hz: 250.0,
            damp_hz: 8_000.0,
            mod_rate: 0.5,
            mod_depth: 0.0,
            mod_amount: Smoother::new(1.0, 50.0, sample_rate),
            freeze: false,
            mod_countdown: 0,
        };
        f.set_modulation(0.5, 0.0);
        f.update_gains();
        f
    }

    /// The longest delay (in samples) a line can be set to, modulation included.
    pub fn max_delay(&self) -> f32 {
        self.lines[0].line.max_delay() - 2.0
    }

    /// Line lengths in samples (glided to over about 60 ms, so size changes do not click).
    pub fn set_delays(&mut self, delays: [f32; FDN_LINES]) {
        let max = self.max_delay() - self.mod_depth;
        for (l, d) in self.lines.iter_mut().zip(delays) {
            l.len.target = d.clamp(1.0, max);
        }
        self.update_gains();
    }

    /// Mid-band reverb time in seconds, the low band's time as a multiple of it, the crossover
    /// between the two, and a lowpass in the loop for high-frequency damping.
    pub fn set_decay(&mut self, rt60: f32, low_mult: f32, xover_hz: f32, damp_hz: f32) {
        self.rt60 = rt60.max(0.01);
        self.low_mult = low_mult.max(0.01);
        self.xover_hz = xover_hz;
        self.damp_hz = damp_hz;
        self.update_gains();
    }

    /// Delay modulation: LFO rate (Hz, spread per line) and depth in samples. Half of the
    /// movement is a sine, half smoothed random wander.
    pub fn set_modulation(&mut self, rate_hz: f32, depth_samples: f32) {
        self.mod_rate = rate_hz;
        self.mod_depth = depth_samples.clamp(0.0, 64.0);
        // The sources step once per control block, so they run at the control rate.
        let control_sr = self.sr / MOD_BLOCK as f32;
        for (l, s) in self.lines.iter_mut().zip(RATE_SPREAD) {
            l.lfo.set_rate(rate_hz * s, control_sr);
            l.drift.set_rate(rate_hz * s * 0.7, control_sr);
        }
    }

    /// Infinite decay: loop gain exactly one, no damping. The modulation glides out over
    /// a few hundred ms and the lines are then read at whole samples, so nothing in the loop
    /// filters the tail (interpolated reads lose a little treble on every pass).
    pub fn set_freeze(&mut self, freeze: bool) {
        self.freeze = freeze;
        self.mod_amount.target = if freeze { 0.0 } else { 1.0 };
        self.update_gains();
    }

    fn update_gains(&mut self) {
        let sr = self.sr;
        for l in &mut self.lines {
            let n = l.len.target + self.mod_depth;
            // Loss per pass so that the level drops 60 dB in rt60 seconds.
            let gain = |rt: f32| 10f32.powf(-3.0 * n / (rt * sr)).min(0.9999);
            l.g_mid = gain(self.rt60);
            l.g_low = gain(self.rt60 * self.low_mult);
            l.xover.set(self.xover_hz, sr);
            l.damp.set(self.damp_hz, sr);
        }
    }

    pub fn clear(&mut self) {
        for (i, l) in self.lines.iter_mut().enumerate() {
            l.line.clear();
            l.len.snap();
            l.xover.reset();
            l.damp.reset();
            l.lfo.set_phase(i as f32 / FDN_LINES as f32);
            l.drift = Drift::new(l.seed);
        }
        self.mod_amount.snap();
        self.set_modulation(self.mod_rate, self.mod_depth);
        // Start on the sources' first value, so the first control block does not ramp from 0.
        let depth = self.mod_depth * self.mod_amount.value;
        for l in &mut self.lines {
            l.m = depth * (0.6 * l.lfo.next() + 0.4 * l.drift.next());
            l.m_inc = 0.0;
        }
        self.mod_countdown = 0;
    }

    /// One sample: `input` is added into each line; returns the damped line outputs.
    #[inline]
    pub fn process(&mut self, input: [f32; FDN_LINES]) -> [f32; FDN_LINES] {
        if self.mod_countdown == 0 {
            self.next_mod_point();
        }
        self.mod_countdown -= 1;
        let mut y = [0.0f32; FDN_LINES];
        let amount = self.mod_amount.next();
        // Frozen and still: whole-sample reads keep the loop exactly lossless.
        let exact = self.freeze && self.mod_depth * amount < 0.05;
        for (o, l) in y.iter_mut().zip(self.lines.iter_mut()) {
            let m = l.m;
            l.m += l.m_inc;
            let len = l.len.next();
            let d = if exact {
                l.line.tap((len.round() as usize).max(1) - 1)
            } else {
                l.line.read_cubic(len + m - 1.0)
            };
            *o = if self.freeze {
                d
            } else {
                let low = l.xover.lowpass(d);
                l.damp.lowpass(l.g_mid * d + (l.g_low - l.g_mid) * low)
            };
        }
        // Householder reflection: x - (2/N) * sum(x).
        let s = y.iter().sum::<f32>() * (2.0 / FDN_LINES as f32);
        for ((l, yi), xi) in self.lines.iter_mut().zip(y).zip(input) {
            l.line.write(guard(yi - s + xi));
        }
        y
    }
}

impl Fdn {
    /// Steps the modulation sources to the next control point and sets each line's ramp to it.
    #[inline]
    fn next_mod_point(&mut self) {
        self.mod_countdown = MOD_BLOCK;
        // The freeze glide is slow (50 ms), so its value at the control point is enough.
        let depth = self.mod_depth * self.mod_amount.value;
        let inv = 1.0 / MOD_BLOCK as f32;
        for l in &mut self.lines {
            let target = if depth > 0.0 {
                depth * (0.6 * l.lfo.next() + 0.4 * l.drift.next())
            } else {
                0.0
            };
            l.m_inc = (target - l.m) * inv;
        }
    }
}

/// Exactly linear up to ±2, then bends smoothly towards ±4: only ever touches a runaway loop.
#[inline]
fn guard(x: f32) -> f32 {
    let a = x.abs();
    if a <= 2.0 {
        x
    } else {
        let e = a - 2.0;
        (2.0 + e / (1.0 + 0.5 * e)).copysign(x)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decays_and_freezes() {
        let sr = 48_000.0;
        let mut f = Fdn::new(4_096, sr);
        let delays = [
            1_427.0, 1_781.0, 1_973.0, 2_099.0, 2_557.0, 2_879.0, 3_229.0, 3_511.0,
        ];
        f.set_delays(delays);
        f.set_decay(0.25, 1.0, 250.0, 20_000.0);
        f.set_modulation(0.7, 8.0);
        f.clear();
        let energy = |f: &mut Fdn, n: usize, kick: bool| {
            let mut e = 0.0;
            for i in 0..n {
                let x = if kick && i == 0 { 1.0 } else { 0.0 };
                e += f.process([x; FDN_LINES]).iter().map(|v| v * v).sum::<f32>();
            }
            e
        };
        let first = energy(&mut f, 4_800, true);
        energy(&mut f, 9_600, false);
        let late = energy(&mut f, 4_800, false);
        // 0.25 s RT60: 0.3 s later the level is down well over 60 dB.
        assert!(late < first * 1e-6, "first {first} late {late}");

        f.clear();
        f.set_freeze(true);
        let first = energy(&mut f, 9_600, true);
        let late = energy(&mut f, 9_600, false);
        // The first window still has the modulation gliding out; after that nothing is lost.
        assert!(late > first * 0.95 && late < first * 1.05, "{first} {late}");
    }

    #[test]
    fn modulated_freeze_holds_its_level() {
        let sr = 48_000.0;
        let mut f = Fdn::new(8_192, sr);
        f.set_delays([
            1_427.3, 1_781.6, 1_973.2, 2_099.7, 2_557.4, 2_879.9, 3_229.5, 3_511.1,
        ]);
        f.set_decay(2.0, 1.0, 250.0, 7_000.0);
        f.set_modulation(0.7, 30.0);
        f.clear();
        for i in 0..9_600 {
            let x = if i < 4_800 {
                ((i * 7919) % 200) as f32 / 1_000.0 - 0.1
            } else {
                0.0
            };
            f.process([x; FDN_LINES]);
        }
        f.set_freeze(true);
        let mut energy = |n: usize| -> f32 {
            (0..n)
                .map(|_| {
                    f.process([0.0; FDN_LINES])
                        .iter()
                        .map(|v| v * v)
                        .sum::<f32>()
                })
                .sum()
        };
        // Once the modulation has glided out the loop is exactly lossless.
        energy(24_000);
        let a = energy(4_800);
        energy(48_000);
        let b = energy(4_800);
        assert!((b / a - 1.0).abs() < 0.02, "frozen level moved {a} -> {b}");
    }

    #[test]
    fn control_rate_modulation_ramps_within_depth() {
        let mut f = Fdn::new(4_096, 48_000.0);
        f.set_modulation(5.0, 32.0);
        f.clear();
        let mut prev: [f32; FDN_LINES] = std::array::from_fn(|i| f.lines[i].m);
        let mut moved = false;
        for _ in 0..24_000 {
            f.process([0.0; FDN_LINES]);
            for (l, p) in f.lines.iter().zip(prev.iter_mut()) {
                assert!(l.m.abs() <= 32.0 + 1e-3, "offset {} beyond depth", l.m);
                // A ramp, not steps: at most a fraction of a sample per sample.
                assert!((l.m - *p).abs() < 0.1, "jump {} -> {}", p, l.m);
                moved |= l.m.abs() > 8.0;
                *p = l.m;
            }
        }
        assert!(moved, "the lines are modulated");
    }
}
