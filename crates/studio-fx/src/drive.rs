//! Drive: overdrive, distortion, fuzz, tube and wavefold in one box, oversampled so the
//! grit stays clean of aliasing. A pre high-pass tightens the low end before the shaper,
//! a post low-pass tames the fizz, and the output is roughly level-matched across drive.

use studio_device::{db_to_gain, DeviceInfo, DeviceRole, Effect, ParamInfo, Preset, Unit};
use studio_dsp::oversample::Oversampler;
use studio_dsp::saturate::{foldback, fuzz, hard_clip, soft_clip, tanh_fast, tube};
use studio_dsp::{OnePole, Smoother, Svf};

const MODES: &[&str] = &["Overdrive", "Distortion", "Fuzz", "Tube", "Fold"];
const OVERSAMPLING: &[&str] = &["1x", "2x", "4x"];
/// Longest oversampler latency (4x) plus room: the dry path's delay buffer.
const DRY_LEN: usize = 32;

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "fx.drive",
    name: "Drive",
    role: DeviceRole::Effect,
    category: "Distortion",
    description: "Overdrive, distortion, fuzz, tube and wavefold saturation with tighten and tone, oversampled to keep aliasing down.",
    params: &[
        ParamInfo::choice("mode", "Mode", MODES, 0).group("Drive"),
        ParamInfo::new("drive", "Drive", 0.0, 48.0, 12.0, Unit::Db).group("Drive"),
        ParamInfo::new("bias", "Bias", 0.0, 1.0, 0.0, Unit::Normal).group("Drive"),
        ParamInfo::new("tighten", "Tighten", 20.0, 800.0, 20.0, Unit::Hz).group("Tone"),
        ParamInfo::new("tone", "Tone", 500.0, 20_000.0, 12_000.0, Unit::Hz).group("Tone"),
        ParamInfo::new("output", "Output", -24.0, 12.0, 0.0, Unit::Db).group("Output"),
        ParamInfo::new("mix", "Mix", 0.0, 1.0, 1.0, Unit::Normal).group("Output"),
        ParamInfo::choice("oversampling", "Oversampling", OVERSAMPLING, 1).group("Output"),
    ],
};

static PRESETS: &[Preset] = &[
    Preset {
        name: "Warm Overdrive",
        tags: &["guitar", "warm", "overdrive"],
        params: &[
            ("mode", 0.0),
            ("drive", 14.0),
            ("tighten", 120.0),
            ("tone", 6000.0),
        ],
    },
    Preset {
        name: "Crunch",
        tags: &["guitar", "crunch", "drums"],
        params: &[
            ("mode", 1.0),
            ("drive", 20.0),
            ("tighten", 150.0),
            ("tone", 7000.0),
            ("bias", 0.2),
        ],
    },
    Preset {
        name: "Screaming Lead",
        tags: &["guitar", "screaming", "lead", "synth"],
        params: &[
            ("mode", 1.0),
            ("drive", 36.0),
            ("tighten", 200.0),
            ("tone", 5000.0),
            ("oversampling", 2.0),
        ],
    },
    Preset {
        name: "Fuzz Face",
        tags: &["fuzz", "guitar", "60s", "vintage"],
        params: &[
            ("mode", 2.0),
            ("drive", 30.0),
            ("bias", 0.4),
            ("tone", 4500.0),
        ],
    },
    Preset {
        name: "Bass Grit",
        tags: &["bass", "crunch", "parallel"],
        params: &[
            ("mode", 1.0),
            ("drive", 24.0),
            ("tighten", 250.0),
            ("tone", 4000.0),
            ("mix", 0.5),
        ],
    },
    Preset {
        name: "808 Saturation",
        tags: &["808", "bass", "warm", "hip hop"],
        params: &[
            ("mode", 3.0),
            ("drive", 10.0),
            ("bias", 0.3),
            ("tone", 6000.0),
        ],
    },
    Preset {
        name: "Tube Warmth",
        tags: &["warm", "subtle", "bus", "tube"],
        params: &[("mode", 3.0), ("drive", 6.0), ("bias", 0.2), ("mix", 0.7)],
    },
    Preset {
        name: "Wavefold Synth",
        tags: &["synth", "fold", "aggressive", "west coast"],
        params: &[
            ("mode", 4.0),
            ("drive", 18.0),
            ("bias", 0.1),
            ("tone", 10_000.0),
            ("oversampling", 2.0),
        ],
    },
    Preset {
        name: "Drum Smash",
        tags: &["drums", "crunch", "parallel", "aggressive"],
        params: &[
            ("mode", 0.0),
            ("drive", 28.0),
            ("tone", 9000.0),
            ("mix", 0.4),
        ],
    },
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Overdrive,
    Distortion,
    Fuzz,
    Tube,
    Fold,
}

#[inline]
fn shape(mode: Mode, bias: f32, x: f32) -> f32 {
    match mode {
        Mode::Overdrive => {
            let b = 0.3 * bias;
            tanh_fast(x + b) - tanh_fast(b)
        }
        Mode::Distortion => {
            let y = x + 0.5 * bias;
            0.6 * hard_clip(y) + 0.4 * soft_clip(y)
        }
        Mode::Fuzz => fuzz(x, bias),
        Mode::Tube => tube(x, 0.1 + 0.5 * bias),
        Mode::Fold => foldback(0.7 * x + bias),
    }
}

/// Antiderivative of [`tanh_fast`] (its rational part, then the flat ±1 past |x| = 3).
#[inline]
fn tanh_fast_prim(x: f64) -> f64 {
    let a = x.abs();
    if a <= 3.0 {
        // x(27 + x²)/(27 + 9x²) = x/9 + (8/3)·x/(x² + 3)
        x * x / 18.0 + 4.0 / 3.0 * (x * x + 3.0).ln()
    } else {
        // Continuous at 3: 9/18 + (4/3)·ln 12.
        0.5 + 4.0 / 3.0 * 12f64.ln() + (a - 3.0)
    }
}

#[inline]
fn hard_clip_prim(x: f64) -> f64 {
    let a = x.abs();
    if a <= 1.0 {
        0.5 * x * x
    } else {
        a - 0.5
    }
}

#[inline]
fn soft_clip_prim(x: f64) -> f64 {
    let a = x.abs();
    if a <= 1.0 {
        0.75 * x * x - 0.125 * x * x * x * x
    } else {
        a - 0.375
    }
}

/// Antiderivative of [`foldback`]: the triangle's integral is periodic over its period of 4.
#[inline]
fn foldback_prim(x: f64) -> f64 {
    let p = (x + 1.0).rem_euclid(4.0);
    if p <= 2.0 {
        0.5 * p * p - p
    } else {
        3.0 * (p - 2.0) - 0.5 * (p * p - 4.0)
    }
}

/// Antiderivative of [`shape`] in `x`, for first-order antiderivative antialiasing; `None`
/// for Fuzz, whose gate has no closed form (its clipper alone is averaged, [`fuzz_adaa`]).
#[inline]
fn shape_prim(mode: Mode, bias: f32, x: f64) -> Option<f64> {
    let bias = bias as f64;
    Some(match mode {
        Mode::Overdrive => {
            let b = 0.3 * bias;
            tanh_fast_prim(x + b) - tanh_fast(b as f32) as f64 * x
        }
        Mode::Distortion => {
            let y = x + 0.5 * bias;
            0.6 * hard_clip_prim(y) + 0.4 * soft_clip_prim(y)
        }
        Mode::Fuzz => return None,
        Mode::Tube => {
            let tb = 0.1 + 0.5 * bias;
            let b = tanh_fast(tb as f32) as f64;
            (tanh_fast_prim(x + tb) - b * x) / (1.0 + b.abs())
        }
        Mode::Fold => foldback_prim(0.7 * x + bias) / 0.7,
    })
}

/// The clipping stage of [`fuzz`] after its gate: a hard clip of `2u` above zero, a softer
/// `-0.8 tanh(-1.2u)` below.
#[inline]
fn fuzz_clip(u: f64) -> f64 {
    if u >= 0.0 {
        (2.0 * u).clamp(-1.0, 1.0)
    } else {
        -0.8 * tanh_fast((-1.2 * u) as f32) as f64
    }
}

/// Antiderivative of [`fuzz_clip`], zero at zero.
#[inline]
fn fuzz_clip_prim(u: f64) -> f64 {
    if u >= 0.0 {
        0.5 * hard_clip_prim(2.0 * u)
    } else {
        0.8 / 1.2 * (tanh_fast_prim(-1.2 * u) - tanh_fast_prim(0.0))
    }
}

/// Fuzz with ADAA on its clipper: the gate ahead of it is smooth, so the gated signal `u` is
/// computed plainly and the clip is averaged over the segment from the previous `u` (kept in
/// `prev`; the gate is recomputed with the current setting from it).
#[inline]
fn fuzz_adaa(x: f32, gate: f32, prev: &mut Option<f64>) -> f32 {
    let g = 0.02 + 0.2 * gate.clamp(0.0, 1.0) as f64;
    let gated = |x: f64| x * x.abs() / (x.abs() + g);
    let xd = x as f64;
    let u = gated(xd);
    let Some(x1) = prev.replace(xd) else {
        return fuzz_clip(u) as f32;
    };
    let u1 = gated(x1);
    let du = u - u1;
    if du.abs() < 1e-4 {
        fuzz_clip(0.5 * (u + u1)) as f32
    } else {
        ((fuzz_clip_prim(u) - fuzz_clip_prim(u1)) / du) as f32
    }
}

/// First-order ADAA: the mean of the shaper over the segment from the previous input to this
/// one, `(F(x) - F(x1)) / (x - x1)`. A hard edge then comes out band-limited to first order,
/// which on top of the oversampler takes heavy drive's fold-back down by tens of dB. Near
/// equal inputs it falls back to the shaper at the midpoint.
#[inline]
fn shape_adaa(mode: Mode, bias: f32, x: f32, prev: &mut Option<f64>) -> f32 {
    if mode == Mode::Fuzz {
        return fuzz_adaa(x, bias, prev);
    }
    let xd = x as f64;
    let (Some(f), Some(x1)) = (shape_prim(mode, bias, xd), *prev) else {
        // Fuzz, or the first sample after a reset: nothing to average over.
        *prev = Some(xd);
        return shape(mode, bias, x);
    };
    *prev = Some(xd);
    let dx = xd - x1;
    if dx.abs() < 1e-4 {
        shape(mode, bias, (0.5 * (xd + x1)) as f32)
    } else {
        // F at the previous input is taken with today's bias, so a bias move between samples
        // does not read as a jump in the antiderivative.
        let f1 = shape_prim(mode, bias, x1).unwrap_or(0.0);
        ((f - f1) / dx) as f32
    }
}

struct Channel {
    /// The shaper's previous input (ADAA state); `None` after a reset.
    adaa: Option<f64>,
    os: Oversampler,
    tighten: Svf,
    tone: Svf,
    dc: OnePole,
    dry: [f32; DRY_LEN],
    pos: usize,
}

impl Channel {
    fn new(sr: f32) -> Self {
        Self {
            adaa: None,
            os: Oversampler::new(2),
            tighten: Svf::default(),
            tone: Svf::default(),
            dc: OnePole::new(10.0, sr),
            dry: [0.0; DRY_LEN],
            pos: 0,
        }
    }

    fn reset(&mut self) {
        self.adaa = None;
        self.os.reset();
        self.tighten.reset();
        self.tone.reset();
        self.dc.reset();
        self.dry = [0.0; DRY_LEN];
    }
}

pub struct Drive {
    sr: f32,
    mode: Mode,
    drive: f32,
    bias: f32,
    tighten: f32,
    tone: f32,
    /// Linear output gain, smoothed per sample so automating it does not step per block.
    output: Smoother,
    mix: f32,
    /// Gain into the shaper and the output compensation for it.
    gain: f32,
    comp: f32,
    ch: [Channel; 2],
}

impl Drive {
    pub fn new(sample_rate: f32) -> Self {
        let mut d = Self {
            sr: sample_rate,
            mode: Mode::Overdrive,
            drive: 12.0,
            bias: 0.0,
            tighten: 20.0,
            tone: 12_000.0,
            output: Smoother::new(1.0, 10.0, sample_rate),
            mix: 1.0,
            gain: 1.0,
            comp: 1.0,
            ch: [Channel::new(sample_rate), Channel::new(sample_rate)],
        };
        d.update();
        d.output.snap();
        d
    }

    fn update(&mut self) {
        self.gain = db_to_gain(self.drive);
        // Level-match for a typical -12 dBFS input: what the shaper's saturation would
        // otherwise add as the drive rises.
        let typical = 0.25;
        self.comp = typical / tanh_fast(typical * self.gain).max(1e-3);
        for c in &mut self.ch {
            c.tighten.set(self.tighten, 0.0, self.sr);
            c.tone.set(self.tone, 0.0, self.sr);
        }
    }
}

impl Effect for Drive {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_param(&mut self, id: &str, value: f32) {
        match id {
            "mode" => {
                self.mode = match value.round() as i32 {
                    1 => Mode::Distortion,
                    2 => Mode::Fuzz,
                    3 => Mode::Tube,
                    4 => Mode::Fold,
                    _ => Mode::Overdrive,
                }
            }
            "drive" => self.drive = value.clamp(0.0, 48.0),
            "bias" => self.bias = value.clamp(0.0, 1.0),
            "tighten" => self.tighten = value.clamp(20.0, 800.0),
            "tone" => self.tone = value.clamp(500.0, 20_000.0),
            "output" => self.output.target = db_to_gain(value.clamp(-24.0, 12.0)),
            "mix" => self.mix = value.clamp(0.0, 1.0),
            "oversampling" => {
                let f = 1 << (value.round().clamp(0.0, 2.0) as usize);
                for c in &mut self.ch {
                    c.os.set_factor(f);
                }
                return;
            }
            _ => return,
        }
        self.update();
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let (mode, bias, gain) = (self.mode, self.bias, self.gain);
        // The shaper's output at rest: removed up front, so silence stays silent instead of
        // leaving a static offset for the DC blocker to settle on (a thump after every reset).
        let rest = shape(mode, bias, 0.0);
        let comp = self.comp;
        // Each channel runs through the block on its own, along the same gain glide.
        let start = self.output.clone();
        let (mix, tight) = (self.mix, self.tighten > 20.5);
        let lat = self.ch[0].os.latency();
        for (c, buf) in self.ch.iter_mut().zip([&mut *left, &mut *right]) {
            let mut output = start.clone();
            for s in buf.iter_mut() {
                let dry = *s;
                c.dry[c.pos] = dry;
                let delayed = c.dry[(c.pos + DRY_LEN - lat) % DRY_LEN];
                c.pos = (c.pos + 1) % DRY_LEN;
                let mut x = dry;
                if tight {
                    x = c.tighten.process(x).high;
                }
                let adaa = &mut c.adaa;
                let y =
                    c.os.process(x * gain, |v| shape_adaa(mode, bias, v, adaa) - rest);
                let y = c.tone.process(c.dc.highpass(y)).low * comp * output.next();
                *s = delayed + (y - delayed) * mix;
            }
            self.output = output;
        }
    }

    fn reset(&mut self) {
        self.ch.iter_mut().for_each(Channel::reset);
        self.output.snap();
    }

    fn latency(&self) -> usize {
        self.ch[0].os.latency()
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
    fn fuzz_clip_is_the_fuzz_after_its_gate_and_its_antiderivative_matches() {
        for gate in [0.0f32, 0.5, 1.0] {
            let g = 0.02 + 0.2 * gate as f64;
            let mut x = -6.0f64;
            while x < 6.0 {
                let u = x * x.abs() / (x.abs() + g);
                let want = fuzz(x as f32, gate) as f64;
                assert!((fuzz_clip(u) - want).abs() < 1e-5, "{x}");
                let h = 1e-4;
                let d = (fuzz_clip_prim(u + h) - fuzz_clip_prim(u - h)) / (2.0 * h);
                assert!((d - fuzz_clip(u)).abs() < 2e-3, "{u}: {d}");
                x += 0.0173;
            }
        }
    }

    #[test]
    fn antiderivatives_differentiate_back_to_the_shapes() {
        let modes = [Mode::Overdrive, Mode::Distortion, Mode::Tube, Mode::Fold];
        for mode in modes {
            for bias in [0.0, 0.4, 1.0] {
                let mut x = -12.0f64;
                while x < 12.0 {
                    let h = 1e-4;
                    let d = (shape_prim(mode, bias, x + h).unwrap()
                        - shape_prim(mode, bias, x - h).unwrap())
                        / (2.0 * h);
                    let want = shape(mode, bias, x as f32) as f64;
                    assert!((d - want).abs() < 2e-3, "{x}: {d} vs {want}");
                    x += 0.0137;
                }
            }
        }
    }

    fn sine(n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| 0.25 * (studio_dsp::TAU * 220.0 * i as f32 / SR).sin())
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

    fn run(d: &mut Drive, input: &[f32]) -> Vec<f32> {
        let (mut l, mut r) = (input.to_vec(), input.to_vec());
        d.reset();
        d.process(&mut l, &mut r);
        l
    }

    #[test]
    fn bounded_adds_harmonics_and_mix_zero_is_dry() {
        let x = sine(19_200);
        let mut d = Drive::new(SR);
        let mut third = Vec::new();
        for db in [0.0, 12.0, 24.0] {
            d.set_param("drive", db);
            let y = run(&mut d, &x);
            third.push(bin(&y, 660.0) / bin(&y, 220.0));
        }
        assert!(third[0] < third[1] && third[1] < third[2], "{third:?}");

        for mode in 0..5 {
            d.set_param("mode", mode as f32);
            d.set_param("drive", 48.0);
            d.set_param("bias", 1.0);
            d.set_param("oversampling", 2.0);
            let y = run(&mut d, &x);
            let peak = y.iter().fold(0f32, |m, v| m.max(v.abs()));
            assert!(peak.is_finite() && peak <= 2.0, "mode {mode}: {peak}");
        }

        d.set_param("mix", 0.0);
        let lat = d.latency();
        assert_eq!(lat, 20);
        let y = run(&mut d, &x);
        assert!((lat..x.len()).all(|i| (y[i] - x[i - lat]).abs() < 1e-6));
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
