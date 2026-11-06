//! Lookahead brickwall limiter for the master bus. The signal is delayed by the lookahead
//! while the gain needed for each upcoming peak is held over the window and ramped in by a
//! box filter of the same length, so the gain is down before the peak arrives. A soft clip
//! mode trades transparency for loud, crunchy density. True peak mode also catches the peaks
//! between samples (a 4x windowed-sinc estimate, as in ITU-R BS.1770), so the ceiling holds
//! after a DAC or a lossy encoder's reconstruction, at a cost of 4 more samples of latency.

use studio_device::{db_to_gain, DeviceInfo, DeviceRole, Effect, ParamInfo, Preset, Unit};
use studio_dsp::Smoother;

const MODES: &[&str] = &["Limit", "Soft Clip"];
const MAX_LOOKAHEAD_MS: f32 = 5.0;
/// Samples the true-peak detector looks back over: the interpolator's taps.
const TP_TAPS: usize = 8;
/// How late the true-peak detector runs: it needs samples after the one it judges.
const TP_DELAY: usize = TP_TAPS / 2;
/// Inter-sample points estimated between two samples (4x oversampling).
const TP_PHASES: usize = 3;

/// Windowed-sinc weights estimating the signal at k/4 of the way from a sample to the next,
/// from the 4 samples before it and the 4 after (Hann window over the 8 taps).
fn tp_weights() -> [[f32; TP_TAPS]; TP_PHASES] {
    let mut w = [[0.0; TP_TAPS]; TP_PHASES];
    for (k, row) in w.iter_mut().enumerate() {
        let frac = (k + 1) as f64 / 4.0;
        let mut sum = 0.0;
        for (j, c) in row.iter_mut().enumerate() {
            // Tap j is the sample at offset j - 3 from the left one: t = frac - (j - 3).
            let t = frac - (j as f64 - 3.0);
            let sinc = (std::f64::consts::PI * t).sin() / (std::f64::consts::PI * t);
            let hann = 0.5 + 0.5 * (std::f64::consts::PI * t / 4.0).cos();
            *c = (sinc * hann) as f32;
            sum += sinc * hann;
        }
        // Unity gain at DC, so a steady level reads as itself.
        row.iter_mut().for_each(|c| *c = (*c as f64 / sum) as f32);
    }
    w
}

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "fx.limiter",
    name: "Limiter",
    role: DeviceRole::Effect,
    category: "Dynamics",
    description: "Transparent lookahead brickwall limiter for the master, with a soft clip mode for loud, dense mixes.",
    params: &[
        ParamInfo::new("input", "Input", 0.0, 24.0, 0.0, Unit::Db).group("Limiter"),
        ParamInfo::new("ceiling", "Ceiling", -12.0, 0.0, -0.3, Unit::Db).group("Limiter"),
        ParamInfo::new("release", "Release", 1.0, 1000.0, 100.0, Unit::Ms).group("Limiter"),
        ParamInfo::new("lookahead", "Lookahead", 0.5, MAX_LOOKAHEAD_MS, 1.5, Unit::Ms)
            .group("Limiter"),
        ParamInfo::new("link", "Stereo Link", 0.0, 1.0, 1.0, Unit::Normal).group("Limiter"),
        ParamInfo::choice("mode", "Mode", MODES, 0).group("Limiter"),
        ParamInfo::new("true_peak", "True Peak", 0.0, 1.0, 0.0, Unit::Toggle).group("Limiter"),
    ],
};

static PRESETS: &[Preset] = &[
    Preset {
        name: "Transparent Master",
        tags: &["master", "transparent", "safe"],
        params: &[
            ("input", 2.0),
            ("ceiling", -0.3),
            ("release", 150.0),
            ("lookahead", 2.0),
        ],
    },
    Preset {
        name: "Loud Master",
        tags: &["master", "loud", "modern"],
        params: &[
            ("input", 6.0),
            ("ceiling", -0.3),
            ("release", 60.0),
            ("lookahead", 1.5),
        ],
    },
    Preset {
        name: "Streaming -1 dB",
        tags: &["master", "streaming", "transparent"],
        params: &[
            ("input", 3.0),
            ("ceiling", -1.0),
            ("release", 120.0),
            ("lookahead", 2.5),
            ("true_peak", 1.0),
        ],
    },
    Preset {
        name: "Peak Catcher",
        tags: &["bus", "drums", "safe", "transparent"],
        params: &[
            ("input", 0.0),
            ("ceiling", -1.0),
            ("release", 20.0),
            ("lookahead", 0.5),
        ],
    },
    Preset {
        name: "Brickwall Safety",
        tags: &["master", "safe", "transparent"],
        params: &[("input", 0.0), ("ceiling", -0.1), ("release", 250.0)],
    },
    Preset {
        name: "Soft Clip Loud",
        tags: &["master", "loud", "clipper", "drums"],
        params: &[("mode", 1.0), ("input", 4.0), ("ceiling", -0.3)],
    },
    Preset {
        name: "Club Smash",
        tags: &["loud", "club", "edm", "aggressive"],
        params: &[
            ("input", 10.0),
            ("release", 30.0),
            ("link", 0.5),
            ("lookahead", 1.0),
        ],
    },
    Preset {
        name: "Vintage Soft Master",
        tags: &["master", "warm", "vintage"],
        params: &[
            ("mode", 1.0),
            ("input", 2.0),
            ("ceiling", -0.5),
            ("release", 200.0),
        ],
    },
    Preset {
        name: "Vocal Peak Control",
        tags: &["vocal", "transparent", "clean"],
        params: &[
            ("input", 3.0),
            ("ceiling", -6.0),
            ("release", 80.0),
            ("lookahead", 2.0),
        ],
    },
    Preset {
        name: "Wide Bus Limit",
        tags: &["bus", "wide", "loud"],
        params: &[
            ("input", 4.0),
            ("ceiling", -1.0),
            ("release", 50.0),
            ("lookahead", 1.0),
            ("link", 0.0),
        ],
    },
];

/// Sliding-window minimum (monotonic deque in fixed arrays).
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
        // Drop larger values from the back; they can never be the minimum again.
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
        // Drop the front once it leaves the window.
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
    /// The last `TP_TAPS` samples, for the true-peak estimate.
    recent: [f32; TP_TAPS],
    recent_pos: usize,
    hold: SlidingMin,
    ramp: BoxFilter,
    env: f32,
}

impl Channel {
    fn new(capacity: usize) -> Self {
        Self {
            delay: vec![0.0; capacity],
            pos: 0,
            recent: [0.0; TP_TAPS],
            recent_pos: 0,
            hold: SlidingMin::new(capacity),
            ramp: BoxFilter::new(capacity),
            env: 1.0,
        }
    }

    fn clear(&mut self, lookahead: usize) {
        self.delay.fill(0.0);
        self.pos = 0;
        self.recent = [0.0; TP_TAPS];
        self.recent_pos = 0;
        self.hold.clear(lookahead + 1);
        self.ramp.clear(lookahead);
        self.env = 1.0;
    }

    /// Remembers `x` and returns the true peak of the sample `TP_DELAY` back: its own level or
    /// the highest estimated level between it and the next sample.
    #[inline]
    fn true_peak(&mut self, x: f32, w: &[[f32; TP_TAPS]; TP_PHASES]) -> f32 {
        self.recent[self.recent_pos] = x;
        self.recent_pos = (self.recent_pos + 1) % TP_TAPS;
        // Oldest first: tap 3 is the judged sample, tap 4 the one after it.
        let at = |j: usize| self.recent[(self.recent_pos + j) % TP_TAPS];
        let mut peak = at(3).abs();
        for row in w {
            let y: f32 = row.iter().enumerate().map(|(j, c)| c * at(j)).sum();
            peak = peak.max(y.abs());
        }
        peak
    }

    /// Feeds `x` and the gain it needs (judged `late` samples behind `x`); returns the delayed
    /// sample with its gain applied.
    #[inline]
    fn tick(&mut self, x: f32, need: f32, lookahead: usize, late: usize, release: f32) -> f32 {
        let held = self.hold.push(need);
        self.env = if held < self.env {
            held
        } else {
            held + (self.env - held) * release
        };
        let gain = self.ramp.push(self.env);
        let cap = self.delay.len();
        self.delay[self.pos] = x;
        let out = self.delay[(self.pos + cap - lookahead - late) % cap];
        self.pos = (self.pos + 1) % cap;
        out * gain
    }
}

pub struct Limiter {
    sr: f32,
    /// Linear input gain, smoothed per sample so automating it does not step per block.
    input: Smoother,
    ceiling: f32,
    release_ms: f32,
    lookahead_ms: f32,
    link: f32,
    clip: bool,
    true_peak: bool,
    tp_weights: [[f32; TP_TAPS]; TP_PHASES],
    lookahead: usize,
    release: f32,
    ch: [Channel; 2],
}

impl Limiter {
    pub fn new(sample_rate: f32) -> Self {
        let capacity = (MAX_LOOKAHEAD_MS * 0.001 * sample_rate).ceil() as usize + 2 + TP_DELAY;
        let mut l = Self {
            sr: sample_rate,
            input: Smoother::new(1.0, 10.0, sample_rate),
            ceiling: db_to_gain(-0.3),
            release_ms: 100.0,
            lookahead_ms: 1.5,
            link: 1.0,
            clip: false,
            true_peak: false,
            tp_weights: tp_weights(),
            lookahead: 1,
            release: 0.0,
            ch: [Channel::new(capacity), Channel::new(capacity)],
        };
        l.update_times();
        l.reset();
        l
    }

    fn update_times(&mut self) {
        self.release = (-1.0 / (self.release_ms * 0.001 * self.sr)).exp();
        self.lookahead = ((self.lookahead_ms * 0.001 * self.sr).round() as usize)
            .clamp(1, self.ch[0].delay.len() - 2 - TP_DELAY);
    }
}

impl Effect for Limiter {
    fn gain_reduction_db(&self) -> f32 {
        let env = self.ch[0].env.min(self.ch[1].env);
        if env.is_finite() && env > 0.0 {
            (-20.0 * env.log10()).max(0.0)
        } else {
            0.0
        }
    }

    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_param(&mut self, id: &str, value: f32) {
        match id {
            "input" => self.input.target = db_to_gain(value.clamp(0.0, 24.0)),
            "ceiling" => self.ceiling = db_to_gain(value.clamp(-12.0, 0.0)),
            "release" => {
                self.release_ms = value.clamp(1.0, 1000.0);
                self.update_times();
            }
            "lookahead" => {
                let before = self.lookahead;
                self.lookahead_ms = value.clamp(0.5, MAX_LOOKAHEAD_MS);
                self.update_times();
                if self.lookahead != before {
                    self.reset();
                }
            }
            "link" => self.link = value.clamp(0.0, 1.0),
            "mode" => self.clip = value >= 0.5,
            "true_peak" => {
                let on = value >= 0.5;
                if on != self.true_peak {
                    self.true_peak = on;
                    // The latency changes: start clean rather than jump mid-signal.
                    self.reset();
                }
            }
            _ => {}
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let (c, la, rel, link) = (self.ceiling, self.lookahead, self.release, self.link);
        let (tp, w) = (self.true_peak, self.tp_weights);
        let late = if tp { TP_DELAY } else { 0 };
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let g = self.input.next();
            let (mut xl, mut xr) = (*l * g, *r * g);
            if self.clip {
                xl = c * (xl / c).tanh();
                xr = c * (xr / c).tanh();
            }
            let (pl, pr) = if tp {
                (self.ch[0].true_peak(xl, &w), self.ch[1].true_peak(xr, &w))
            } else {
                (xl.abs(), xr.abs())
            };
            let both = pl.max(pr) * link;
            let need = |p: f32| {
                let peak = p.max(both);
                if peak > c {
                    c / peak
                } else {
                    1.0
                }
            };
            let (nl, nr) = (need(pl), need(pr));
            // The final clamp only catches rounding; the gain ramp already did the work.
            *l = self.ch[0].tick(xl, nl, la, late, rel).clamp(-c, c);
            *r = self.ch[1].tick(xr, nr, la, late, rel).clamp(-c, c);
        }
    }

    fn reset(&mut self) {
        let la = self.lookahead;
        self.ch.iter_mut().for_each(|c| c.clear(la));
        self.input.snap();
    }

    fn latency(&self) -> usize {
        self.lookahead + if self.true_peak { TP_DELAY } else { 0 }
    }

    fn presets(&self) -> &'static [Preset] {
        PRESETS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    #[test]
    fn never_exceeds_ceiling_and_delays_by_latency() {
        let mut lim = Limiter::new(SR);
        lim.set_param("input", 12.0);
        lim.set_param("ceiling", -1.0);
        let c = db_to_gain(-1.0);
        // Hot noise with a sudden transient in the middle.
        let mut seed = 1u32;
        let mut noise = || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed as f32 / u32::MAX as f32 * 2.0 - 1.0
        };
        let mut l: Vec<f32> = (0..24_000).map(|_| 0.3 * noise()).collect();
        let mut r: Vec<f32> = (0..24_000).map(|_| 0.3 * noise()).collect();
        l[12_000] = 4.0;
        r[12_001] = -4.0;
        lim.process(&mut l, &mut r);
        let peak = l.iter().chain(r.iter()).fold(0f32, |m, x| m.max(x.abs()));
        assert!(peak <= c + 1e-6, "{peak}");
        // Without the final clamp the gain ramp alone must already hold the ceiling.
        let mut ch = Channel::new(300);
        ch.clear(72);
        let rel = (-1.0f32 / (0.02 * SR)).exp();
        for i in 0..24_000 {
            let x = if i % 5000 == 0 { 8.0 } else { 2.0 * noise() };
            let need = if x.abs() > c { c / x.abs() } else { 1.0 };
            let y = ch.tick(x, need, 72, 0, rel);
            assert!(y.abs() <= c * (1.0 + 1e-5), "{i}: {y}");
        }

        let mut lim = Limiter::new(SR);
        lim.set_param("lookahead", 2.0);
        assert_eq!(lim.latency(), 96);
        let mut l = vec![0.0; 256];
        let mut r = vec![0.0; 256];
        l[10] = 0.5;
        lim.process(&mut l, &mut r);
        assert_eq!(l[10 + 96], 0.5);
        assert_eq!(l.iter().filter(|x| **x != 0.0).count(), 1);
    }

    #[test]
    fn true_peak_holds_the_ceiling_between_samples() {
        // A sine at a quarter of the sample rate, 45 degrees off: every sample lands at 0.707
        // of its real peak, so sample peaks read 3 dB low.
        let c = db_to_gain(-1.0);
        let sine = |n: usize| {
            (0..n)
                .map(|i| {
                    1.2 * (std::f32::consts::FRAC_PI_2 * i as f32 + 0.25 * std::f32::consts::PI)
                        .sin()
                })
                .collect::<Vec<f32>>()
        };
        let peak_after = |tp: f32| {
            let mut lim = Limiter::new(SR);
            lim.set_param("ceiling", -1.0);
            lim.set_param("true_peak", tp);
            let (mut l, mut r) = (sine(9600), sine(9600));
            lim.process(&mut l, &mut r);
            l[4800..].iter().fold(0f32, |m, x| m.max(x.abs()))
        };
        // Sample peaks of 0.85 sit under the 0.89 ceiling: the sample detector lets it through,
        // though the wave between the samples reaches 1.2.
        let sample_mode = peak_after(0.0);
        assert!(
            (sample_mode - 1.2 * std::f32::consts::FRAC_1_SQRT_2).abs() < 0.01,
            "{sample_mode}"
        );
        // True peak mode turns it down until the real peak (sample peak x 1.414) is at the ceiling.
        let true_peak = peak_after(1.0) * std::f32::consts::SQRT_2;
        assert!(
            true_peak <= c * 1.02 && true_peak > c * 0.9,
            "{true_peak} vs {c}"
        );

        // And it costs 4 samples more latency, which the audio path really has.
        let mut lim = Limiter::new(SR);
        lim.set_param("true_peak", 1.0);
        assert_eq!(lim.latency(), 72 + TP_DELAY);
        let (mut l, mut r) = (vec![0.0; 256], vec![0.0; 256]);
        l[10] = 0.5;
        lim.process(&mut l, &mut r);
        assert_eq!(l[10 + 72 + TP_DELAY], 0.5);
        // A steady level reads as itself: unity-gain interpolation at DC.
        let w = tp_weights();
        for row in &w {
            assert!((row.iter().sum::<f32>() - 1.0).abs() < 1e-5);
        }
    }

    #[test]
    fn presets_use_real_params_in_range() {
        assert!((6..=32).contains(&PRESETS.len()));
        for p in PRESETS {
            for (id, v) in p.params {
                let info = INFO.params.iter().find(|i| i.id == *id).expect(id);
                assert!((info.min..=info.max).contains(v), "{} {id}", p.name);
            }
        }
    }
}
