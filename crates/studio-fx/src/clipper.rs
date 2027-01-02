//! Clipper: a mastering and drum-bus soft clipper. Drive the input into a ceiling and the
//! peaks are shaved off instantly (no attack, no release, no pumping), trading a little
//! harmonic grit for loudness. Five curves from brick-hard to analog-asymmetric; the
//! softness control sets where below the ceiling the curve starts to bend, so material
//! under that knee passes untouched.
//!
//! Oversampled (default 4x) to keep the harmonics a clip makes from folding back as
//! aliasing. Band-limiting a clipped wave lets its peaks rise again between and on samples
//! (a clipped 15 kHz sine comes back as a ~1.27x sine), so the oversampled path ends in a
//! short look-ahead peak guard: a brickwall gain that is smooth (no new harmonics on steady
//! tones) and still guarantees the ceiling on sample peaks. "Delta" plays what the clipper
//! takes away, for auditioning how hard it works.

use studio_device::{db_to_gain, DeviceInfo, DeviceRole, Effect, ParamInfo, Preset, Unit};
use studio_dsp::oversample::Oversampler;
use studio_dsp::saturate::tanh_fast;

const SHAPES: &[&str] = &["Hard", "Soft", "Tanh", "Sine", "Analog"];
const OVERSAMPLING: &[&str] = &["1x", "2x", "4x"];
/// Look-ahead of the peak guard on the oversampled path, in samples.
const GUARD: usize = 32;
/// Dry delay buffer: the longest latency (4x oversampler + guard) plus room.
const DRY_LEN: usize = 64;

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "fx.clipper",
    name: "Clipper",
    role: DeviceRole::Effect,
    category: "Dynamics",
    description: "Mastering and drum soft clipper: drive into a ceiling with hard, cubic, tanh, sine or asymmetric analog curves, oversampled, with a delta listen.",
    params: &[
        ParamInfo::new("input", "Input", 0.0, 24.0, 0.0, Unit::Db).group("Clip"),
        ParamInfo::new("ceiling", "Ceiling", -12.0, 0.0, -0.3, Unit::Db).group("Clip"),
        ParamInfo::choice("shape", "Shape", SHAPES, 1).group("Clip"),
        ParamInfo::new("softness", "Softness", 0.0, 1.0, 0.5, Unit::Normal).group("Clip"),
        ParamInfo::choice("oversampling", "Oversampling", OVERSAMPLING, 2).group("Quality"),
        ParamInfo::new("output", "Output", -24.0, 0.0, 0.0, Unit::Db).group("Output"),
        ParamInfo::new("mix", "Mix", 0.0, 1.0, 1.0, Unit::Normal).group("Output"),
        ParamInfo::new("delta", "Delta", 0.0, 1.0, 0.0, Unit::Toggle).group("Output"),
    ],
};

static PRESETS: &[Preset] = &[
    Preset {
        name: "Drum Bus Clip",
        tags: &["drums", "bus", "punch", "loud"],
        params: &[
            ("input", 6.0),
            ("ceiling", -1.0),
            ("shape", 1.0),
            ("softness", 0.4),
        ],
    },
    Preset {
        name: "Master Loudness",
        tags: &["master", "mastering", "loud", "transparent"],
        params: &[
            ("input", 4.0),
            ("ceiling", -0.3),
            ("shape", 3.0),
            ("softness", 0.6),
        ],
    },
    Preset {
        name: "808 Clip",
        tags: &["808", "bass", "hip hop", "trap", "aggressive"],
        params: &[
            ("input", 12.0),
            ("ceiling", -1.0),
            ("shape", 0.0),
            ("softness", 0.0),
            ("output", -4.0),
        ],
    },
    Preset {
        name: "Gentle Analog",
        tags: &["warm", "analog", "subtle", "bus", "master"],
        params: &[
            ("input", 3.0),
            ("ceiling", -1.0),
            ("shape", 4.0),
            ("softness", 0.7),
        ],
    },
    Preset {
        name: "Snare Crack",
        tags: &["snare", "drums", "crack", "punch"],
        params: &[
            ("input", 9.0),
            ("ceiling", -3.0),
            ("shape", 0.0),
            ("softness", 0.15),
        ],
    },
    Preset {
        name: "Transparent Peak Catch",
        tags: &["master", "transparent", "subtle", "peak"],
        params: &[
            ("input", 1.5),
            ("ceiling", -0.5),
            ("shape", 1.0),
            ("softness", 0.2),
        ],
    },
    Preset {
        name: "Parallel Smash",
        tags: &["drums", "parallel", "aggressive", "crunch"],
        params: &[
            ("input", 18.0),
            ("ceiling", -6.0),
            ("shape", 2.0),
            ("softness", 0.8),
            ("mix", 0.4),
        ],
    },
    Preset {
        name: "Lo-fi Crunch",
        tags: &["lofi", "crunch", "aliasing", "drums"],
        params: &[
            ("input", 15.0),
            ("ceiling", -3.0),
            ("shape", 0.0),
            ("softness", 0.0),
            ("oversampling", 0.0),
            ("output", -6.0),
        ],
    },
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Shape {
    Hard,
    Soft,
    Tanh,
    Sine,
    Analog,
}

/// Saturating curves for the region above the knee: `g(0) = 0`, `g'(0) = 1`, `g <= 1`.
#[inline]
fn cubic(v: f32) -> f32 {
    // Reaches 1 with zero slope at v = 1.5.
    if v >= 1.5 {
        1.0
    } else {
        v - v * v * v * (4.0 / 27.0)
    }
}

#[inline]
fn sine(v: f32) -> f32 {
    if v >= std::f32::consts::FRAC_PI_2 {
        1.0
    } else {
        v.sin()
    }
}

/// Linear up to `knee`, then bends into 1 along `g` (all in units of the ceiling, `a >= 0`).
#[inline]
fn bend(a: f32, knee: f32, g: fn(f32) -> f32) -> f32 {
    if a <= knee {
        a
    } else if knee >= 0.999 {
        1.0
    } else {
        let room = 1.0 - knee;
        (knee + room * g((a - knee) / room)).min(1.0)
    }
}

/// The clip curve on `u` (input in units of the ceiling); `knee` is 1 - softness.
#[inline]
fn clip(shape: Shape, knee: f32, u: f32) -> f32 {
    let a = u.abs();
    let y = match shape {
        Shape::Hard => a.min(1.0),
        Shape::Soft => bend(a, knee, cubic),
        Shape::Tanh => bend(a, knee, tanh_fast),
        Shape::Sine => bend(a, knee, sine),
        // Positive half bends late and round, negative half earlier and firmer: the halves
        // clip unevenly, so even harmonics join the odd ones.
        Shape::Analog if u >= 0.0 => bend(a, knee, tanh_fast),
        Shape::Analog => bend(a, 0.75 * knee, cubic),
    };
    y.copysign(u)
}

/// Brickwall look-ahead gain: the minimum required gain over the next `GUARD` samples,
/// box-averaged over `GUARD` samples, so the gain is smooth yet never above what any sample
/// needs. The signal comes out `GUARD - 1` samples late.
struct PeakGuard {
    sig: [f32; GUARD],
    need: [f32; GUARD],
    held: [f32; GUARD],
    pos: usize,
}

impl PeakGuard {
    fn new() -> Self {
        Self {
            sig: [0.0; GUARD],
            need: [1.0; GUARD],
            held: [1.0; GUARD],
            pos: 0,
        }
    }

    fn reset(&mut self) {
        *self = Self::new();
    }

    const LATENCY: usize = GUARD - 1;

    #[inline]
    fn process(&mut self, x: f32, ceiling: f32) -> f32 {
        let a = x.abs();
        self.need[self.pos] = if a > ceiling { ceiling / a } else { 1.0 };
        self.sig[self.pos] = x;
        self.held[self.pos] = self.need.iter().fold(1.0f32, |m, &v| m.min(v));
        let gain = self.held.iter().sum::<f32>() * (1.0 / GUARD as f32);
        self.pos = (self.pos + 1) % GUARD;
        // After the increment, pos is the oldest slot: GUARD - 1 samples ago.
        let y = self.sig[self.pos] * gain.min(1.0);
        y.clamp(-ceiling, ceiling)
    }
}

struct Channel {
    os: Oversampler,
    guard: PeakGuard,
    dry: [f32; DRY_LEN],
    pos: usize,
}

impl Channel {
    fn new() -> Self {
        Self {
            os: Oversampler::new(4),
            guard: PeakGuard::new(),
            dry: [0.0; DRY_LEN],
            pos: 0,
        }
    }

    fn reset(&mut self) {
        self.os.reset();
        self.guard.reset();
        self.dry = [0.0; DRY_LEN];
    }
}

pub struct Clipper {
    input: f32,
    ceiling: f32,
    shape: Shape,
    knee: f32,
    output: f32,
    mix: f32,
    delta: bool,
    /// The loudest sample of the last block after the input gain, for the meter.
    peak: f32,
    ch: [Channel; 2],
}

impl Clipper {
    pub fn new(_sample_rate: f32) -> Self {
        Self {
            input: 1.0,
            ceiling: db_to_gain(-0.3),
            shape: Shape::Soft,
            knee: 0.5,
            output: 1.0,
            mix: 1.0,
            delta: false,
            peak: 0.0,
            ch: [Channel::new(), Channel::new()],
        }
    }
}

impl Effect for Clipper {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_oversampling_cap(&mut self, cap: Option<usize>) {
        let cap = cap.unwrap_or(4);
        for c in &mut self.ch {
            let before = c.os.factor();
            c.os.set_cap(cap);
            if c.os.factor() != before {
                c.guard.reset();
            }
        }
    }

    fn set_param(&mut self, id: &str, value: f32) {
        match id {
            "input" => self.input = db_to_gain(value.clamp(0.0, 24.0)),
            "ceiling" => self.ceiling = db_to_gain(value.clamp(-12.0, 0.0)),
            "shape" => {
                self.shape = match value.round() as i32 {
                    0 => Shape::Hard,
                    2 => Shape::Tanh,
                    3 => Shape::Sine,
                    4 => Shape::Analog,
                    _ => Shape::Soft,
                }
            }
            "softness" => self.knee = 1.0 - value.clamp(0.0, 1.0),
            "oversampling" => {
                let f = 1 << (value.round().clamp(0.0, 2.0) as usize);
                // The request is kept even when a live cap runs the oversampler lower, so
                // compare what runs before and after, not against the request.
                for c in &mut self.ch {
                    let before = c.os.factor();
                    c.os.set_factor(f);
                    if c.os.factor() != before {
                        c.guard.reset();
                    }
                }
            }
            "output" => self.output = db_to_gain(value.clamp(-24.0, 0.0)),
            "mix" => self.mix = value.clamp(0.0, 1.0),
            "delta" => self.delta = value >= 0.5,
            _ => {}
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let (shape, knee, ceil, gain) = (self.shape, self.knee, self.ceiling, self.input);
        let (out, mix, delta) = (self.output, self.mix, self.delta);
        let inv = 1.0 / ceil;
        let lat = self.latency();
        let mut peak = 0.0f32;
        for (c, buf) in self.ch.iter_mut().zip([&mut *left, &mut *right]) {
            let oversampled = c.os.factor() > 1;
            for s in buf.iter_mut() {
                let x = *s;
                peak = peak.max((x * gain).abs());
                c.dry[c.pos] = x;
                let dry = c.dry[(c.pos + DRY_LEN - lat) % DRY_LEN];
                c.pos = (c.pos + 1) % DRY_LEN;
                let mut wet =
                    c.os.process(x * gain, |v| ceil * clip(shape, knee, v * inv));
                if oversampled {
                    wet = c.guard.process(wet, ceil);
                }
                *s = if delta {
                    (dry * gain - wet) * out
                } else {
                    wet * out * mix + dry * (1.0 - mix)
                };
            }
        }
        self.peak = peak;
    }

    fn reset(&mut self) {
        self.peak = 0.0;
        self.ch.iter_mut().for_each(Channel::reset);
    }

    fn latency(&self) -> usize {
        let os = &self.ch[0].os;
        if os.factor() > 1 {
            os.latency() + PeakGuard::LATENCY
        } else {
            0
        }
    }

    fn gain_reduction_db(&self) -> f32 {
        // How far the loudest sample of the last block stood over the ceiling.
        let over = self.peak / self.ceiling;
        if over.is_finite() && over > 1.0 {
            20.0 * over.log10()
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

    #[test]
    fn an_edit_made_under_a_live_cap_still_applies_when_the_cap_lifts() {
        let mut c = Clipper::new(48_000.0);
        c.set_oversampling_cap(Some(2));
        // Asks for 2x, which the cap already gives: the request must still be stored.
        c.set_param("oversampling", 1.0);
        c.set_oversampling_cap(None);
        assert_eq!(c.ch[0].os.factor(), 2);
    }

    const SR: f32 = 48_000.0;

    fn sine_at(freq: f32, amp: f32, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| amp * (studio_dsp::TAU * freq * i as f32 / SR).sin())
            .collect()
    }

    /// Amplitude of the component at `freq` (single-bin DFT over the second half).
    fn bin(v: &[f32], freq: f32) -> f32 {
        let (mut re, mut im) = (0.0f32, 0.0f32);
        let half = &v[v.len() / 2..];
        for (i, x) in half.iter().enumerate() {
            let p = studio_dsp::TAU * freq * i as f32 / SR;
            re += x * p.cos();
            im += x * p.sin();
        }
        2.0 * (re * re + im * im).sqrt() / half.len() as f32
    }

    fn run(c: &mut Clipper, input: &[f32]) -> Vec<f32> {
        let (mut l, mut r) = (input.to_vec(), input.to_vec());
        c.reset();
        c.process(&mut l, &mut r);
        l
    }

    fn peak(v: &[f32]) -> f32 {
        v.iter().fold(0f32, |m, x| m.max(x.abs()))
    }

    fn noise(n: usize) -> Vec<f32> {
        let mut s = 0x1234_5678u32;
        (0..n)
            .map(|_| {
                s ^= s << 13;
                s ^= s >> 17;
                s ^= s << 5;
                s as f32 / u32::MAX as f32 * 2.0 - 1.0
            })
            .collect()
    }

    #[test]
    fn peaks_never_exceed_the_ceiling() {
        let signals = [
            sine_at(100.0, 0.9, 9600),
            sine_at(997.0, 0.9, 9600),
            sine_at(15_000.0, 0.9, 9600),
            noise(9600),
        ];
        let mut c = Clipper::new(SR);
        c.set_param("input", 24.0);
        let mut worst = 0f32;
        for ceiling_db in [0.0, -6.0, -12.0] {
            c.set_param("ceiling", ceiling_db);
            let ceil = db_to_gain(ceiling_db);
            for shape in 0..5 {
                c.set_param("shape", shape as f32);
                for soft in [0.0, 0.5, 1.0] {
                    c.set_param("softness", soft);
                    for os in 0..3 {
                        c.set_param("oversampling", os as f32);
                        for x in &signals {
                            let p = peak(&run(&mut c, x));
                            assert!(p.is_finite());
                            if os == 0 {
                                assert!(p <= ceil, "shape {shape} soft {soft}: {p} > {ceil}");
                            } else {
                                assert!(p <= ceil * db_to_gain(0.5), "os {os}: {p}");
                                worst = worst.max(20.0 * (p / ceil).log10());
                            }
                        }
                    }
                }
            }
        }
        // The look-ahead guard holds oversampled peaks to the ceiling, not just near it.
        assert!(worst < 0.01, "worst oversampled overshoot {worst} dB");
    }

    #[test]
    fn low_level_passes_unchanged() {
        // -12 dBFS against a 0 dB ceiling sits below the knee at softness 0.5.
        let x = sine_at(1000.0, 0.25, 9600);
        let mut c = Clipper::new(SR);
        c.set_param("ceiling", 0.0);
        for shape in 0..5 {
            c.set_param("shape", shape as f32);
            for os in 0..3 {
                c.set_param("oversampling", os as f32);
                let y = run(&mut c, &x);
                let db = 20.0 * (bin(&y, 1000.0) / 0.25).log10();
                assert!(db.abs() < 0.1, "shape {shape} os {os}: {db} dB");
                let lat = c.latency();
                let err = (200..x.len())
                    .map(|i| (y[i] - x[i - lat]).abs())
                    .fold(0f32, f32::max);
                assert!(err < 1e-3, "shape {shape} os {os}: error {err}");
            }
        }
    }

    #[test]
    fn oversampling_reduces_aliasing() {
        // A hot 15 kHz tone: its 3rd harmonic (45 kHz) folds to 3 kHz at 1x, and the
        // analog curve's 2nd (30 kHz) to 18 kHz. Measured at the 1 kHz-rate bins.
        let x = sine_at(15_000.0, 0.5, 19_200);
        let mut c = Clipper::new(SR);
        c.set_param("ceiling", 0.0);
        let mut alias = |shape: f32, input: f32, soft: f32, freq: f32| {
            c.set_param("shape", shape);
            c.set_param("input", input);
            c.set_param("softness", soft);
            let mut a = [0.0; 3];
            for (os, v) in a.iter_mut().enumerate() {
                c.set_param("oversampling", os as f32);
                *v = bin(&run(&mut c, &x), freq);
            }
            a
        };
        // +12 dB into a hard clip: 4x pushes the 3 kHz alias down by more than 26 dB.
        let [a1, _, a4] = alias(0.0, 12.0, 0.0, 3000.0);
        assert!(a4 < 0.05 * a1, "{a4} vs {a1}");
        // +24 dB makes a near-square whose 13th harmonic (195 kHz) folds even at 4x, yet
        // the alias is still well under the 1x one.
        let [a1, _, a4] = alias(0.0, 24.0, 0.0, 3000.0);
        assert!(a4 < 0.2 * a1, "{a4} vs {a1}");
        // Analog's even harmonics: the 2nd folds to 18 kHz at 1x only.
        let [a1, _, a4] = alias(4.0, 6.0, 1.0, 18_000.0);
        assert!(a4 < 0.05 * a1, "{a4} vs {a1}");
    }

    #[test]
    fn delta_is_dry_minus_wet_and_mix_zero_is_dry() {
        let x = sine_at(220.0, 0.9, 9600);
        let mut c = Clipper::new(SR);
        c.set_param("input", 12.0);
        c.set_param("shape", 0.0);
        for os in [0.0, 2.0] {
            c.set_param("oversampling", os);
            let lat = c.latency();
            c.set_param("delta", 0.0);
            let wet = run(&mut c, &x);
            c.set_param("delta", 1.0);
            let d = run(&mut c, &x);
            let g = db_to_gain(12.0);
            assert!((lat..x.len()).all(|i| (d[i] - (g * x[i - lat] - wet[i])).abs() < 1e-5));
            // It is really clipping: what was removed is substantial.
            assert!(peak(&d) > 0.5);
            c.set_param("delta", 0.0);
        }

        c.set_param("mix", 0.0);
        let lat = c.latency();
        assert_eq!(lat, 20 + GUARD - 1);
        let y = run(&mut c, &x);
        assert!((lat..x.len()).all(|i| y[i] == x[i - lat]));
    }

    #[test]
    fn presets_use_real_params_in_range() {
        assert!((6..=12).contains(&PRESETS.len()));
        for p in PRESETS {
            for (id, v) in p.params {
                let info = INFO.params.iter().find(|i| i.id == *id).expect(id);
                assert!((info.min..=info.max).contains(v), "{} {id}", p.name);
            }
        }
    }
}
