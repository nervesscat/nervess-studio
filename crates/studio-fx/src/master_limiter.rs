//! Mastering limiter with a true-peak ceiling. Peaks are detected on a 4x oversampled copy of
//! the input (the ITU-R BS.1770-4 Annex 2 interpolator), so the ceiling holds between samples
//! too: what a codec or a DAC reconstructs stays under it, not only the sample values. The gain
//! for each upcoming peak is held over a lookahead window and ramped in by a box filter of the
//! same length, then released in two stages: a fast release for transients and a slow one that
//! follows the programme, so sustained material is not pumped.

use studio_device::{db_to_gain, DeviceInfo, DeviceRole, Effect, ParamInfo, Preset, Unit};
use studio_dsp::Smoother;

const MAX_LOOKAHEAD_MS: f32 = 10.0;
/// Samples the true-peak interpolator delays its estimate by (half its 12-tap phases).
const TP_DELAY: usize = 6;
const DETECT: &[&str] = &["True Peak", "Sample Peak"];

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "fx.master_limiter",
    name: "Mastering Limiter",
    role: DeviceRole::Effect,
    category: "Mastering",
    description: "Final-stage mastering limiter: true-peak (4x oversampled) ceiling in dBTP, lookahead, two-stage programme release, stereo link and output trim for loudness targets.",
    params: &[
        ParamInfo::new("input", "Input", 0.0, 24.0, 0.0, Unit::Db).group("Limiter"),
        ParamInfo::new("ceiling", "Ceiling", -6.0, 0.0, -1.0, Unit::Db).group("Limiter"),
        ParamInfo::choice("detect", "Detect", DETECT, 0).group("Limiter"),
        ParamInfo::new("lookahead", "Lookahead", 1.0, MAX_LOOKAHEAD_MS, 3.0, Unit::Ms)
            .group("Limiter"),
        ParamInfo::new("release", "Release", 10.0, 1000.0, 80.0, Unit::Ms).group("Release"),
        ParamInfo::new("program", "Programme Release", 100.0, 5000.0, 1000.0, Unit::Ms)
            .group("Release"),
        ParamInfo::new("adaptive", "Adaptive", 0.0, 1.0, 0.5, Unit::Normal).group("Release"),
        ParamInfo::new("link", "Stereo Link", 0.0, 1.0, 1.0, Unit::Normal).group("Output"),
        ParamInfo::new("output", "Output", -12.0, 0.0, 0.0, Unit::Db).group("Output"),
    ],
};

static PRESETS: &[Preset] = &[
    Preset {
        name: "Streaming -1 dBTP",
        tags: &["master", "streaming", "transparent", "safe"],
        params: &[
            ("input", 4.0),
            ("ceiling", -1.0),
            ("release", 100.0),
            ("adaptive", 0.6),
        ],
    },
    Preset {
        name: "Transparent",
        tags: &["master", "transparent"],
        params: &[
            ("input", 2.0),
            ("ceiling", -1.0),
            ("lookahead", 5.0),
            ("release", 150.0),
            ("adaptive", 0.8),
        ],
    },
    Preset {
        name: "Loud Modern",
        tags: &["master", "loud", "modern", "edm"],
        params: &[
            ("input", 9.0),
            ("ceiling", -0.8),
            ("lookahead", 2.0),
            ("release", 50.0),
            ("adaptive", 0.4),
        ],
    },
    Preset {
        name: "Club -0.3 dBTP",
        tags: &["master", "club", "loud", "aggressive"],
        params: &[
            ("input", 12.0),
            ("ceiling", -0.3),
            ("lookahead", 1.5),
            ("release", 30.0),
            ("link", 0.7),
        ],
    },
    Preset {
        name: "Broadcast Safe",
        tags: &["master", "broadcast", "safe"],
        params: &[("input", 0.0), ("ceiling", -2.0), ("release", 300.0)],
    },
    Preset {
        name: "Acoustic Gentle",
        tags: &["master", "acoustic", "jazz", "classical", "transparent"],
        params: &[
            ("input", 1.5),
            ("ceiling", -1.0),
            ("lookahead", 8.0),
            ("release", 400.0),
            ("program", 3000.0),
            ("adaptive", 0.9),
        ],
    },
    Preset {
        name: "Warm Vintage Master",
        tags: &["master", "warm", "vintage"],
        params: &[
            ("input", 3.0),
            ("ceiling", -1.5),
            ("lookahead", 6.0),
            ("release", 250.0),
            ("program", 2500.0),
            ("adaptive", 0.7),
            ("output", -0.5),
        ],
    },
    Preset {
        name: "Punchy Drum Master",
        tags: &["master", "drums", "loud"],
        params: &[
            ("input", 7.0),
            ("ceiling", -1.0),
            ("lookahead", 1.0),
            ("release", 120.0),
            ("program", 800.0),
            ("adaptive", 0.3),
            ("link", 0.8),
        ],
    },
];

/// The BS.1770-4 Annex 2 4x interpolator: 48 taps as four 12-tap phases.
const TP_FIR: [[f32; 12]; 4] = [
    [
        0.001_708_984_4,
        0.010_986_328,
        -0.019_653_32,
        0.033_203_125,
        -0.059_448_242,
        0.137_329_1,
        0.972_167_97,
        -0.102_294_92,
        0.047_607_42,
        -0.026_611_328,
        0.014_892_578,
        -0.008_300_781,
    ],
    [
        -0.029_174_805,
        0.029_296_875,
        -0.051_757_812,
        0.089_111_33,
        -0.166_503_9,
        0.465_087_9,
        0.779_785_16,
        -0.200_317_38,
        0.101_562_5,
        -0.058_227_54,
        0.033_081_055,
        -0.018_920_898,
    ],
    [
        -0.018_920_898,
        0.033_081_055,
        -0.058_227_54,
        0.101_562_5,
        -0.200_317_38,
        0.779_785_16,
        0.465_087_9,
        -0.166_503_9,
        0.089_111_33,
        -0.051_757_812,
        0.029_296_875,
        -0.029_174_805,
    ],
    [
        -0.008_300_781,
        0.014_892_578,
        -0.026_611_328,
        0.047_607_42,
        -0.102_294_92,
        0.972_167_97,
        0.137_329_1,
        -0.059_448_242,
        0.033_203_125,
        -0.019_653_32,
        0.010_986_328,
        0.001_708_984_4,
    ],
];

/// Estimates the true (inter-sample) peak of a stream, [`TP_DELAY`] samples late.
#[derive(Clone, Default)]
pub(crate) struct TruePeak {
    hist: [f32; 24],
    pos: usize,
}

impl TruePeak {
    /// Feeds one sample; returns the largest magnitude among the sample [`TP_DELAY`] ago and
    /// the three interpolated points that follow it.
    #[inline]
    pub(crate) fn push(&mut self, x: f32) -> f32 {
        // Mirrored history: the 12 newest samples are always contiguous at `pos..pos + 12`.
        self.pos = if self.pos == 0 { 11 } else { self.pos - 1 };
        self.hist[self.pos] = x;
        self.hist[self.pos + 12] = x;
        let h = &self.hist[self.pos..self.pos + 12];
        let mut peak = 0f32;
        for phase in &TP_FIR {
            let y: f32 = phase.iter().zip(h).map(|(c, s)| c * s).sum();
            peak = peak.max(y.abs());
        }
        peak.max(h[TP_DELAY].abs())
    }
}

/// Sliding-window minimum over fixed arrays (monotonic deque).
struct SlidingMin {
    vals: Vec<f32>,
    idx: Vec<u64>,
    head: usize,
    len: usize,
    window: u64,
    n: u64,
}

impl SlidingMin {
    fn new(capacity: usize) -> Self {
        Self {
            vals: vec![0.0; capacity],
            idx: vec![0; capacity],
            head: 0,
            len: 0,
            window: 1,
            n: 0,
        }
    }

    fn clear(&mut self, window: usize) {
        self.head = 0;
        self.len = 0;
        self.n = 0;
        self.window = window.clamp(1, self.vals.len()) as u64;
    }

    #[inline]
    fn push(&mut self, x: f32) -> f32 {
        let cap = self.vals.len();
        while self.len > 0 {
            let back = (self.head + self.len - 1) % cap;
            if self.vals[back] >= x {
                self.len -= 1;
            } else {
                break;
            }
        }
        let slot = (self.head + self.len) % cap;
        self.vals[slot] = x;
        self.idx[slot] = self.n;
        self.len += 1;
        while self.idx[self.head] + self.window <= self.n {
            self.head = (self.head + 1) % cap;
            self.len -= 1;
        }
        self.n += 1;
        self.vals[self.head]
    }
}

/// Moving average over a fixed number of samples (f64 sum so it does not drift).
struct BoxFilter {
    buf: Vec<f32>,
    pos: usize,
    len: usize,
    sum: f64,
}

impl BoxFilter {
    fn new(capacity: usize) -> Self {
        Self {
            buf: vec![1.0; capacity],
            pos: 0,
            len: 1,
            sum: 1.0,
        }
    }

    fn clear(&mut self, len: usize) {
        self.len = len.clamp(1, self.buf.len());
        self.buf[..self.len].fill(1.0);
        self.pos = 0;
        self.sum = self.len as f64;
    }

    #[inline]
    fn push(&mut self, x: f32) -> f32 {
        self.sum += x as f64 - self.buf[self.pos] as f64;
        self.buf[self.pos] = x;
        self.pos = (self.pos + 1) % self.len;
        (self.sum / self.len as f64) as f32
    }
}

struct Channel {
    delay: Vec<f32>,
    pos: usize,
    tp: TruePeak,
}

pub struct MasterLimiter {
    sr: f32,
    /// Linear input gain, smoothed per sample so automating it does not step per block.
    input: Smoother,
    ceiling: f32,
    output: f32,
    true_peak: bool,
    lookahead_ms: f32,
    release_ms: f32,
    program_ms: f32,
    adaptive: f32,
    link: f32,
    lookahead: usize,
    release: f32,
    program: f32,
    ch: [Channel; 2],
    hold: [SlidingMin; 2],
    ramp: [BoxFilter; 2],
    /// Fast and slow release envelopes per channel (gain, 1 = no reduction).
    fast: [f32; 2],
    slow: [f32; 2],
}

impl MasterLimiter {
    pub fn new(sample_rate: f32) -> Self {
        let capacity = (MAX_LOOKAHEAD_MS * 0.001 * sample_rate).ceil() as usize + TP_DELAY + 4;
        let channel = || Channel {
            delay: vec![0.0; capacity],
            pos: 0,
            tp: TruePeak::default(),
        };
        let mut l = Self {
            sr: sample_rate,
            input: Smoother::new(1.0, 10.0, sample_rate),
            ceiling: db_to_gain(-1.0),
            output: 1.0,
            true_peak: true,
            lookahead_ms: 3.0,
            release_ms: 80.0,
            program_ms: 1000.0,
            adaptive: 0.5,
            link: 1.0,
            lookahead: 1,
            release: 0.0,
            program: 0.0,
            ch: [channel(), channel()],
            hold: [SlidingMin::new(capacity), SlidingMin::new(capacity)],
            ramp: [BoxFilter::new(capacity), BoxFilter::new(capacity)],
            fast: [1.0; 2],
            slow: [1.0; 2],
        };
        l.update_times();
        l.reset();
        l
    }

    fn update_times(&mut self) {
        let coef = |ms: f32| (-1.0 / (ms * 0.001 * self.sr)).exp();
        self.release = coef(self.release_ms);
        self.program = coef(self.program_ms);
        self.lookahead = ((self.lookahead_ms * 0.001 * self.sr).round() as usize)
            .clamp(1, self.ch[0].delay.len() - TP_DELAY - 2);
    }

    /// How far the audio is delayed: the lookahead plus the true-peak detector's own delay.
    fn audio_delay(&self) -> usize {
        self.lookahead + TP_DELAY
    }
}

impl Effect for MasterLimiter {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_param(&mut self, id: &str, value: f32) {
        match id {
            "input" => self.input.target = db_to_gain(value.clamp(0.0, 24.0)),
            "ceiling" => self.ceiling = db_to_gain(value.clamp(-6.0, 0.0)),
            "output" => self.output = db_to_gain(value.clamp(-12.0, 0.0)),
            "detect" => self.true_peak = value < 0.5,
            "release" => {
                self.release_ms = value.clamp(10.0, 1000.0);
                self.update_times();
            }
            "program" => {
                self.program_ms = value.clamp(100.0, 5000.0);
                self.update_times();
            }
            "adaptive" => self.adaptive = value.clamp(0.0, 1.0),
            "link" => self.link = value.clamp(0.0, 1.0),
            "lookahead" => {
                let before = self.lookahead;
                self.lookahead_ms = value.clamp(1.0, MAX_LOOKAHEAD_MS);
                self.update_times();
                if self.lookahead != before {
                    self.reset();
                }
            }
            _ => {}
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let c = self.ceiling;
        let delay = self.audio_delay();
        let (rel, prog, ad, link) = (self.release, self.program, self.adaptive, self.link);
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let g = self.input.next();
            let x = [*l * g, *r * g];
            // Detected level per channel, aligned with the sample TP_DELAY ago either way.
            let mut peak = [0f32; 2];
            for (i, ch) in self.ch.iter_mut().enumerate() {
                let tp = ch.tp.push(x[i]);
                let cap = ch.delay.len();
                ch.delay[ch.pos] = x[i];
                peak[i] = if self.true_peak {
                    tp
                } else {
                    ch.delay[(ch.pos + cap - TP_DELAY) % cap].abs()
                };
            }
            let both = peak[0].max(peak[1]) * link;
            let mut out = [0f32; 2];
            for i in 0..2 {
                let p = peak[i].max(both);
                let need = if p > c { c / p } else { 1.0 };
                let held = self.hold[i].push(need);
                // Two-stage release: the fast envelope recovers quickly from transients, the
                // slow one tracks sustained reduction; `adaptive` blends towards the slow one.
                let f = if held < self.fast[i] {
                    held
                } else {
                    held + (self.fast[i] - held) * rel
                };
                let s = if held < self.slow[i] {
                    held
                } else {
                    held + (self.slow[i] - held) * prog
                };
                self.fast[i] = f;
                self.slow[i] = s;
                let env = f.min(f + (s - f) * ad);
                let gain = self.ramp[i].push(env);
                let ch = &mut self.ch[i];
                let cap = ch.delay.len();
                let y = ch.delay[(ch.pos + cap - delay) % cap] * gain;
                ch.pos = (ch.pos + 1) % cap;
                // The clamp only catches rounding on sample values; the ramp did the work.
                out[i] = y.clamp(-c, c) * self.output;
            }
            *l = out[0];
            *r = out[1];
        }
    }

    fn reset(&mut self) {
        let la = self.lookahead;
        for ch in &mut self.ch {
            ch.delay.fill(0.0);
            ch.pos = 0;
            ch.tp = TruePeak::default();
        }
        self.hold.iter_mut().for_each(|h| h.clear(la + 1));
        self.ramp.iter_mut().for_each(|b| b.clear(la));
        self.fast = [1.0; 2];
        self.slow = [1.0; 2];
        self.input.snap();
    }

    fn latency(&self) -> usize {
        self.audio_delay()
    }

    fn gain_reduction_db(&self) -> f32 {
        let env = (0..2).fold(1.0f32, |m, i| {
            let (f, s) = (self.fast[i], self.slow[i]);
            m.min(f.min(f + (s - f) * self.adaptive))
        });
        if env.is_finite() && env > 0.0 {
            (-20.0 * env.log10()).max(0.0)
        } else {
            0.0
        }
    }

    fn presets(&self) -> &'static [Preset] {
        PRESETS
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::{FRAC_PI_4, PI};

    const SR: f32 = 48_000.0;

    /// A sine at fs/4 sampled 45 degrees off its crests: every sample is at 0.707 of the true
    /// peak, the worst case for a sample-peak limiter.
    fn quarter_rate_sine(amp: f32, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| amp * (PI / 2.0 * i as f32 + FRAC_PI_4).sin())
            .collect()
    }

    /// True peak by 16x windowed-sinc interpolation, independent of the limiter's own detector.
    fn reference_true_peak(x: &[f32]) -> f32 {
        let taps = 32i64;
        let mut peak = 0f32;
        for n in taps as usize..x.len() - taps as usize {
            for k in 0..16 {
                let t = n as f32 + k as f32 / 16.0;
                let mut y = 0f32;
                for m in n as i64 - taps..=n as i64 + taps {
                    let d = t - m as f32;
                    let sinc = if d.abs() < 1e-6 {
                        1.0
                    } else {
                        (PI * d).sin() / (PI * d)
                    };
                    let w = 0.5 + 0.5 * (PI * d / (taps as f32 + 1.0)).cos();
                    y += x[m as usize] * sinc * w;
                }
                peak = peak.max(y.abs());
            }
        }
        peak
    }

    #[test]
    fn detector_sees_peaks_between_samples() {
        let x = quarter_rate_sine(1.0, 256);
        let sample_peak = x.iter().fold(0f32, |m, s| m.max(s.abs()));
        assert!((sample_peak - FRAC_PI_4.sin()).abs() < 1e-3);
        let mut tp = TruePeak::default();
        let est = x.iter().map(|&s| tp.push(s)).fold(0f32, f32::max);
        // Within 0.2 dB of the real crest, where the sample peak reads 3 dB low.
        assert!(est > 0.977 && est < 1.03, "{est}");
    }

    #[test]
    fn holds_a_true_peak_ceiling_a_sample_limiter_misses() {
        let n = 24_000;
        let run = |detect: f32| {
            let mut lim = MasterLimiter::new(SR);
            lim.set_param("input", 3.0);
            lim.set_param("ceiling", -1.0);
            lim.set_param("detect", detect);
            let mut l = quarter_rate_sine(1.0, n);
            let mut r = l.clone();
            lim.process(&mut l, &mut r);
            reference_true_peak(&l[n / 2..n / 2 + 2_000])
        };
        let ceiling = db_to_gain(-1.0);
        let tp = run(0.0);
        assert!(tp <= ceiling * db_to_gain(0.1), "true peak mode: {tp}");
        // Sample-peak detection lets the inter-sample crest through, 3 dB over.
        let sp = run(1.0);
        assert!(sp > ceiling * db_to_gain(1.5), "sample peak mode: {sp}");
    }

    #[test]
    fn hot_noise_stays_under_the_ceiling_and_quiet_audio_passes_untouched() {
        let mut lim = MasterLimiter::new(SR);
        lim.set_param("input", 12.0);
        lim.set_param("ceiling", -1.0);
        let mut seed = 7u32;
        let mut noise = || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed as f32 / u32::MAX as f32 * 2.0 - 1.0
        };
        let mut l: Vec<f32> = (0..12_000).map(|_| 0.4 * noise()).collect();
        let mut r: Vec<f32> = (0..12_000).map(|_| 0.4 * noise()).collect();
        l[6_000] = 3.0;
        lim.process(&mut l, &mut r);
        let peak = l.iter().chain(&r).fold(0f32, |m, x| m.max(x.abs()));
        assert!(peak <= db_to_gain(-1.0) + 1e-6, "{peak}");
        assert!(l.iter().chain(&r).all(|x| x.is_finite()));

        // Below the ceiling it is a pure delay of its reported latency.
        let mut lim = MasterLimiter::new(SR);
        let lat = lim.latency();
        assert_eq!(lat, 144 + TP_DELAY);
        let mut l = vec![0.0; 512];
        let mut r = vec![0.0; 512];
        l[10] = 0.5;
        lim.process(&mut l, &mut r);
        assert_eq!(l[10 + lat], 0.5);
        assert_eq!(l.iter().filter(|x| **x != 0.0).count(), 1);
    }

    #[test]
    fn output_trim_and_presets_in_range() {
        let mut lim = MasterLimiter::new(SR);
        lim.set_param("output", -6.0);
        let mut l = vec![0.25; 2_000];
        let mut r = vec![0.25; 2_000];
        lim.process(&mut l, &mut r);
        assert!(
            (l[1_999] - 0.25 * db_to_gain(-6.0)).abs() < 1e-4,
            "{}",
            l[1_999]
        );
        for p in PRESETS {
            for (id, v) in p.params {
                let info = INFO.params.iter().find(|i| i.id == *id).expect(id);
                assert!((info.min..=info.max).contains(v), "{} {id}", p.name);
            }
        }
    }
}
