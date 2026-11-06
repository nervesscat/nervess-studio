//! M/S EQ: a mastering equalizer that works on the Mid (L+R) and Side (L-R) of a stereo mix.
//! Each of Mid and Side gets a low shelf, two bells and a high shelf; a 24 dB/oct high-pass on
//! the Side ("Mono Bass") folds the lows to mono. In Left/Right mode the Mid section EQs the
//! left channel and the Side section the right; in Stereo mode the Mid section EQs both.
//!
//! Frequency, gain and Q glide (coefficients are recomputed every [`CONTROL`] samples while a
//! band moves), and the output gain is smoothed per sample, so automation does not zipper.

use studio_device::{db_to_gain, DeviceInfo, DeviceRole, Effect, ParamInfo, Preset, Unit};
use studio_dsp::biquad::{Biquad, Coeffs, Shape};
use studio_dsp::Smoother;

const MODES: &[&str] = &["Mid/Side", "Left/Right", "Stereo"];
const SMOOTH_MS: f32 = 20.0;
/// Samples between coefficient updates while a band glides.
const CONTROL: usize = 16;
/// "Mono Bass" below this is off.
const MONO_BASS_OFF: f32 = 20.0;
/// Butterworth Qs of the two sections of the 24 dB/oct side high-pass.
const HPF_Q: [f32; 2] = [0.541_196_1, 1.306_563];

macro_rules! sections {
    ($($p:literal $g:literal),*) => {
        &[
            ParamInfo::choice("mode", "Mode", MODES, 0).group("Global"),
            $(
                ParamInfo::new(concat!($p, "_ls_freq"), "Freq", 20.0, 1000.0, 80.0, Unit::Hz)
                    .group(concat!($g, " Low Shelf")),
                ParamInfo::new(concat!($p, "_ls_gain"), "Gain", -12.0, 12.0, 0.0, Unit::Db)
                    .group(concat!($g, " Low Shelf")),
                ParamInfo::new(concat!($p, "_ls_q"), "Q", 0.3, 2.0, 0.71, Unit::Generic)
                    .group(concat!($g, " Low Shelf")),
                ParamInfo::new(concat!($p, "_b1_freq"), "Freq", 20.0, 20_000.0, 250.0, Unit::Hz)
                    .group(concat!($g, " Bell 1")),
                ParamInfo::new(concat!($p, "_b1_gain"), "Gain", -12.0, 12.0, 0.0, Unit::Db)
                    .group(concat!($g, " Bell 1")),
                ParamInfo::new(concat!($p, "_b1_q"), "Q", 0.1, 10.0, 1.0, Unit::Generic)
                    .group(concat!($g, " Bell 1")),
                ParamInfo::new(concat!($p, "_b2_freq"), "Freq", 20.0, 20_000.0, 2500.0, Unit::Hz)
                    .group(concat!($g, " Bell 2")),
                ParamInfo::new(concat!($p, "_b2_gain"), "Gain", -12.0, 12.0, 0.0, Unit::Db)
                    .group(concat!($g, " Bell 2")),
                ParamInfo::new(concat!($p, "_b2_q"), "Q", 0.1, 10.0, 1.0, Unit::Generic)
                    .group(concat!($g, " Bell 2")),
                ParamInfo::new(concat!($p, "_hs_freq"), "Freq", 1000.0, 20_000.0, 10_000.0, Unit::Hz)
                    .group(concat!($g, " High Shelf")),
                ParamInfo::new(concat!($p, "_hs_gain"), "Gain", -12.0, 12.0, 0.0, Unit::Db)
                    .group(concat!($g, " High Shelf")),
                ParamInfo::new(concat!($p, "_hs_q"), "Q", 0.3, 2.0, 0.71, Unit::Generic)
                    .group(concat!($g, " High Shelf")),
            )*
            ParamInfo::new("mono_bass", "Mono Bass", 0.0, 500.0, 0.0, Unit::Hz).group("Global"),
            ParamInfo::new("output", "Output", -12.0, 12.0, 0.0, Unit::Db).group("Global"),
        ]
    };
}

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "fx.ms_eq",
    name: "M/S EQ",
    role: DeviceRole::Effect,
    category: "EQ",
    description: "Mastering EQ in Mid/Side (or Left/Right): shelves and two bells on each of Mid \
                  and Side, a Side high-pass to mono the bass, smooth gliding controls.",
    params: sections!("m" "Mid", "s" "Side"),
};

static PRESETS: &[Preset] = &[
    Preset {
        name: "Flat",
        tags: &["master", "flat", "neutral"],
        params: &[],
    },
    Preset {
        name: "Mono Lows 120 Hz",
        tags: &["master", "mono", "bass", "club", "vinyl"],
        params: &[("mono_bass", 120.0)],
    },
    Preset {
        name: "Air on the Sides",
        tags: &["master", "air", "wide", "bright"],
        params: &[("s_hs_freq", 10_000.0), ("s_hs_gain", 3.0), ("s_hs_q", 0.6)],
    },
    Preset {
        name: "Tame Mid Mud",
        tags: &["master", "mud", "clarity", "low mids"],
        params: &[("m_b1_freq", 300.0), ("m_b1_gain", -2.0), ("m_b1_q", 1.2)],
    },
    Preset {
        name: "Focused Center",
        tags: &["master", "vocal", "presence", "center"],
        params: &[
            ("m_b2_freq", 2800.0),
            ("m_b2_gain", 1.5),
            ("m_b2_q", 0.8),
            ("s_b2_freq", 2800.0),
            ("s_b2_gain", -1.0),
            ("s_b2_q", 0.8),
        ],
    },
    Preset {
        name: "Wide and Clean",
        tags: &["master", "wide", "clean", "modern"],
        params: &[
            ("mono_bass", 100.0),
            ("s_b1_freq", 350.0),
            ("s_b1_gain", -1.5),
            ("s_b1_q", 0.9),
            ("s_hs_freq", 8000.0),
            ("s_hs_gain", 2.0),
        ],
    },
    Preset {
        name: "Mastering Polish",
        tags: &["master", "subtle", "polish", "warm"],
        params: &[
            ("mono_bass", 60.0),
            ("m_ls_freq", 70.0),
            ("m_ls_gain", 1.0),
            ("m_b1_freq", 250.0),
            ("m_b1_gain", -1.0),
            ("m_b1_q", 0.8),
            ("m_hs_freq", 12_000.0),
            ("m_hs_gain", 1.0),
            ("s_hs_freq", 12_000.0),
            ("s_hs_gain", 1.5),
        ],
    },
    Preset {
        name: "Dark Sides",
        tags: &["master", "harsh", "cymbals", "smooth"],
        params: &[("s_hs_freq", 6000.0), ("s_hs_gain", -3.0)],
    },
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    MidSide,
    LeftRight,
    Stereo,
}

/// Snaps a gliding control onto its target once within `eps`. True while it moved.
#[inline]
fn glide(s: &mut Smoother, eps: f32) -> bool {
    if s.value == s.target {
        return false;
    }
    s.next();
    if (s.value - s.target).abs() < eps {
        s.snap();
    }
    true
}

/// One EQ band, with filter state for up to two channels (two in Stereo mode).
#[derive(Clone)]
struct Band {
    shape: Shape,
    /// log2 of the frequency in Hz, so sweeps glide evenly in pitch.
    log_freq: Smoother,
    gain: Smoother,
    q: Smoother,
    /// Off (skipped) while the gain sits at exactly 0 dB.
    active: bool,
    filters: [Biquad; 2],
}

impl Band {
    fn new(shape: Shape, control_rate: f32) -> Self {
        Self {
            shape,
            log_freq: Smoother::new(10.0, SMOOTH_MS, control_rate),
            gain: Smoother::new(0.0, SMOOTH_MS, control_rate),
            q: Smoother::new(0.71, SMOOTH_MS, control_rate),
            active: false,
            filters: [Biquad::default(); 2],
        }
    }

    /// Advances the glide by one control tick and refreshes the coefficients if it moved.
    fn tick(&mut self, sr: f32) {
        let moved = glide(&mut self.log_freq, 1e-4)
            | glide(&mut self.gain, 1e-4)
            | glide(&mut self.q, 1e-4);
        if moved {
            self.refresh(sr);
        }
    }

    fn refresh(&mut self, sr: f32) {
        let active = self.gain.value != 0.0 || self.gain.target != 0.0;
        if active && !self.active {
            // Waking at (nearly) 0 dB from a clean state is seamless: the filter is an identity.
            self.filters.iter_mut().for_each(Biquad::reset);
        }
        self.active = active;
        let c = Coeffs::new(
            self.shape,
            self.log_freq.value.exp2(),
            self.q.value,
            self.gain.value,
            sr,
        );
        self.filters.iter_mut().for_each(|f| f.set_coeffs(c));
    }

    fn snap(&mut self, sr: f32) {
        self.log_freq.snap();
        self.gain.snap();
        self.q.snap();
        self.refresh(sr);
    }
}

/// Runs channel `ch` of a section's four bands over one sample.
#[inline]
fn run(bands: &mut [Band; 4], ch: usize, mut x: f32) -> f32 {
    for b in bands.iter_mut() {
        if b.active {
            x = b.filters[ch].process(x);
        }
    }
    x
}

pub struct MsEq {
    sr: f32,
    mode: Mode,
    /// `[mid, side]` (or `[left, right]`).
    sections: [[Band; 4]; 2],
    hpf_on: bool,
    hpf_freq: Smoother,
    hpf: [Biquad; 2],
    output: Smoother,
    countdown: usize,
}

impl MsEq {
    pub fn new(sample_rate: f32) -> Self {
        let cr = sample_rate / CONTROL as f32;
        let section = || {
            [
                Band::new(Shape::LowShelf, cr),
                Band::new(Shape::Peak, cr),
                Band::new(Shape::Peak, cr),
                Band::new(Shape::HighShelf, cr),
            ]
        };
        let mut eq = Self {
            sr: sample_rate,
            mode: Mode::MidSide,
            sections: [section(), section()],
            hpf_on: false,
            hpf_freq: Smoother::new(MONO_BASS_OFF.log2(), SMOOTH_MS, cr),
            hpf: [Biquad::default(); 2],
            output: Smoother::new(1.0, SMOOTH_MS, sample_rate),
            countdown: 0,
        };
        for p in INFO.params {
            eq.set_param(p.id, p.default);
        }
        eq.reset();
        eq
    }

    fn refresh_hpf(&mut self) {
        let f = self.hpf_freq.value.exp2();
        for (s, q) in self.hpf.iter_mut().zip(HPF_Q) {
            s.set_highpass(f, q, self.sr);
        }
    }

    fn control(&mut self) {
        let sr = self.sr;
        for b in self.sections.iter_mut().flatten() {
            b.tick(sr);
        }
        if self.hpf_on && glide(&mut self.hpf_freq, 1e-4) {
            self.refresh_hpf();
        }
    }
}

/// "s_b1_gain" -> (1, 1, "gain").
fn band_param(id: &str) -> Option<(usize, usize, &str)> {
    let (sec, rest) = id.split_once('_')?;
    let sec = match sec {
        "m" => 0,
        "s" => 1,
        _ => return None,
    };
    let (band, field) = rest.split_once('_')?;
    let band = match band {
        "ls" => 0,
        "b1" => 1,
        "b2" => 2,
        "hs" => 3,
        _ => return None,
    };
    Some((sec, band, field))
}

impl Effect for MsEq {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_param(&mut self, id: &str, value: f32) {
        match id {
            "mode" => {
                let mode = match value.round() as i32 {
                    1 => Mode::LeftRight,
                    2 => Mode::Stereo,
                    _ => Mode::MidSide,
                };
                if mode != self.mode {
                    self.mode = mode;
                    for b in self.sections.iter_mut().flatten() {
                        b.filters.iter_mut().for_each(Biquad::reset);
                    }
                }
            }
            "mono_bass" => {
                let v = value.clamp(0.0, 500.0);
                if v < MONO_BASS_OFF {
                    self.hpf_on = false;
                } else {
                    if !self.hpf_on {
                        // Switch on at the bottom of the range and glide up from there.
                        self.hpf_on = true;
                        self.hpf_freq.value = MONO_BASS_OFF.log2();
                        self.hpf.iter_mut().for_each(Biquad::reset);
                        self.refresh_hpf();
                    }
                    self.hpf_freq.target = v.log2();
                }
            }
            "output" => self.output.target = db_to_gain(value.clamp(-12.0, 12.0)),
            _ => {
                let Some((sec, band, field)) = band_param(id) else {
                    return;
                };
                let (lo, hi) = match band {
                    0 => (20.0, 1000.0),
                    3 => (1000.0, 20_000.0),
                    _ => (20.0, 20_000.0),
                };
                let q_range = if band == 1 || band == 2 {
                    (0.1, 10.0)
                } else {
                    (0.3, 2.0)
                };
                let b = &mut self.sections[sec][band];
                match field {
                    "freq" => b.log_freq.target = value.clamp(lo, hi).log2(),
                    "gain" => {
                        b.gain.target = value.clamp(-12.0, 12.0);
                        if b.gain.target != 0.0 && !b.active {
                            b.refresh(self.sr);
                        }
                    }
                    "q" => b.q.target = value.clamp(q_range.0, q_range.1),
                    _ => {}
                }
            }
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            if self.countdown == 0 {
                self.control();
                self.countdown = CONTROL;
            }
            self.countdown -= 1;
            let m = 0.5 * (*l + *r);
            let mut s = 0.5 * (*l - *r);
            if self.hpf_on {
                let a = self.hpf[0].process(s);
                s = self.hpf[1].process(a);
            }
            let [mid, side] = &mut self.sections;
            let (ol, or) = match self.mode {
                Mode::MidSide => {
                    let m = run(mid, 0, m);
                    let s = run(side, 0, s);
                    (m + s, m - s)
                }
                Mode::LeftRight => (run(mid, 0, m + s), run(side, 0, m - s)),
                Mode::Stereo => (run(mid, 0, m + s), run(mid, 1, m - s)),
            };
            let g = self.output.next();
            *l = ol * g;
            *r = or * g;
        }
    }

    fn reset(&mut self) {
        let sr = self.sr;
        for b in self.sections.iter_mut().flatten() {
            b.snap(sr);
            b.filters.iter_mut().for_each(Biquad::reset);
        }
        self.hpf_freq.snap();
        self.refresh_hpf();
        self.hpf.iter_mut().for_each(Biquad::reset);
        self.output.snap();
        self.countdown = 0;
    }

    fn presets(&self) -> &'static [Preset] {
        PRESETS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;
    const N: usize = 24_000;

    fn sine(freq: f32, amp: f32) -> Vec<f32> {
        (0..N)
            .map(|i| amp * (studio_dsp::TAU * freq * i as f32 / SR).sin())
            .collect()
    }

    fn noise(seed: u32) -> Vec<f32> {
        let mut s = seed;
        (0..N)
            .map(|_| {
                s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (s >> 8) as f32 / (1u32 << 24) as f32 - 0.5
            })
            .collect()
    }

    /// Energy of the second half, in dB, relative to `reference`.
    fn db(out: &[f32], reference: &[f32]) -> f32 {
        let e = |v: &[f32]| v[N / 2..].iter().map(|x| x * x).sum::<f32>();
        10.0 * (e(out) / e(reference)).log10()
    }

    fn run_fx(fx: &mut MsEq, l: &[f32], r: &[f32]) -> (Vec<f32>, Vec<f32>) {
        let (mut l, mut r) = (l.to_vec(), r.to_vec());
        fx.process(&mut l, &mut r);
        assert!(l.iter().chain(&r).all(|x| x.is_finite()));
        (l, r)
    }

    /// A ready-settled EQ with `params`.
    fn eq(params: &[(&str, f32)]) -> MsEq {
        let mut fx = MsEq::new(SR);
        for (id, v) in params {
            fx.set_param(id, *v);
        }
        fx.reset();
        fx
    }

    #[test]
    fn flat_is_transparent_in_every_mode() {
        let (l, r) = (noise(1), noise(2));
        for mode in 0..3 {
            let mut fx = eq(&[("mode", mode as f32)]);
            let (ol, or) = run_fx(&mut fx, &l, &r);
            let err = ol
                .iter()
                .zip(&l)
                .chain(or.iter().zip(&r))
                .map(|(a, b)| (a - b).abs())
                .fold(0.0, f32::max);
            assert!(err < 1e-5, "mode {mode}: off by {err}");
        }
    }

    #[test]
    fn mono_stays_mono_whatever_the_side_does() {
        let mut fx = eq(&[
            ("s_ls_gain", 12.0),
            ("s_b1_gain", -12.0),
            ("s_b2_freq", 1000.0),
            ("s_b2_gain", 12.0),
            ("s_hs_gain", 12.0),
            ("mono_bass", 300.0),
            ("m_b1_gain", 4.0),
        ]);
        let x = noise(3);
        let (ol, or) = run_fx(&mut fx, &x, &x);
        assert!(ol.iter().zip(&or).all(|(a, b)| a == b));
        assert!(db(&ol, &x).abs() < 6.0, "the mid still passes");
    }

    #[test]
    fn mono_bass_removes_side_lows_and_keeps_side_highs() {
        let mut fx = eq(&[("mono_bass", 150.0)]);
        let low = sine(50.0, 0.5);
        let neg: Vec<f32> = low.iter().map(|x| -x).collect();
        let (ol, _) = run_fx(&mut fx, &low, &neg);
        assert!(db(&ol, &low) < -30.0, "50 Hz side at {} dB", db(&ol, &low));

        let mut fx = eq(&[("mono_bass", 150.0)]);
        let high = sine(1000.0, 0.5);
        let neg: Vec<f32> = high.iter().map(|x| -x).collect();
        let (ol, or) = run_fx(&mut fx, &high, &neg);
        assert!(db(&ol, &high).abs() < 0.1);
        assert!(db(&or, &neg).abs() < 0.1);
        // Mid lows are untouched.
        let mut fx = eq(&[("mono_bass", 150.0)]);
        let (ol, _) = run_fx(&mut fx, &low, &low);
        assert!(db(&ol, &low).abs() < 0.01);
    }

    #[test]
    fn mid_bell_boosts_mono_and_leaves_side() {
        let params = [("m_b1_freq", 1000.0), ("m_b1_gain", 6.0)];
        let x = sine(1000.0, 0.3);
        let mut fx = eq(&params);
        let (ol, or) = run_fx(&mut fx, &x, &x);
        assert!((db(&ol, &x) - 6.0).abs() < 0.2, "{} dB", db(&ol, &x));
        assert!((db(&or, &x) - 6.0).abs() < 0.2);
        let neg: Vec<f32> = x.iter().map(|v| -v).collect();
        let mut fx = eq(&params);
        let (ol, _) = run_fx(&mut fx, &x, &neg);
        assert!(db(&ol, &x).abs() < 0.01, "side untouched");
    }

    #[test]
    fn left_right_mode_eqs_each_side_on_its_own() {
        let x = sine(1000.0, 0.3);
        let mut fx = eq(&[("mode", 1.0), ("s_b1_freq", 1000.0), ("s_b1_gain", -6.0)]);
        let (ol, or) = run_fx(&mut fx, &x, &x);
        assert!(db(&ol, &x).abs() < 0.01);
        assert!((db(&or, &x) + 6.0).abs() < 0.2);
    }

    #[test]
    fn gain_changes_glide_instead_of_jumping() {
        let x = sine(1000.0, 0.3);
        let mut fx = eq(&[("m_b1_freq", 1000.0)]);
        let (mut l, mut r) = (x.clone(), x.clone());
        fx.process(&mut l[..1000], &mut r[..1000]);
        fx.set_param("m_b1_gain", 12.0);
        fx.process(&mut l[1000..], &mut r[1000..]);
        let peak = |v: &[f32]| v.iter().fold(0.0f32, |a, b| a.max(b.abs()));
        assert!(
            peak(&l[1000..1048]) < 0.33,
            "no jump right after the change"
        );
        assert!(peak(&l[N / 2..]) > 0.3 * 3.8, "and it gets there");
        let steps = l
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0, f32::max);
        assert!(steps < 0.3 * 4.0 * studio_dsp::TAU * 1000.0 / SR * 1.1);
    }

    #[test]
    fn presets_use_real_params_in_range() {
        assert!((4..=12).contains(&PRESETS.len()));
        for p in PRESETS {
            for (id, v) in p.params {
                let info = INFO.params.iter().find(|i| i.id == *id).expect(id);
                assert!((info.min..=info.max).contains(v), "{} {id}", p.name);
            }
        }
        let mut ids: Vec<&str> = INFO.params.iter().map(|p| p.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), INFO.params.len());
    }
}
