//! Stereo Imager: three-band stereo width. The Side (L-R) is split by 24 dB/oct Linkwitz-Riley
//! crossovers and each band's Side is scaled (0% = mono, 100% = as is, 200% = twice as wide),
//! then a global width scales the whole Side. Only the Side is scaled, so the Mid (and so a
//! mono signal) is never touched by the width controls and mono compatibility is kept.
//!
//! The Mid runs through the same crossovers, summed, so both carry the same allpass phase: at
//! neutral the output is the input through one shared allpass, flat in magnitude and with the
//! stereo image unchanged. Widths are smoothed per sample, crossover moves at control rate.

use studio_device::{db_to_gain, DeviceInfo, DeviceRole, Effect, ParamInfo, Preset, Unit};
use studio_dsp::{Crossover3, Smoother};

const SMOOTH_MS: f32 = 20.0;
/// Samples between crossover coefficient updates while a split frequency glides.
const CONTROL: usize = 16;

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "fx.imager",
    name: "Stereo Imager",
    role: DeviceRole::Effect,
    category: "Utility",
    description: "Three-band stereo width (0-200% per band and overall) on Linkwitz-Riley \
                  crossovers; scales only the Side, so mono stays mono.",
    params: &[
        ParamInfo::new("low_freq", "Low / Mid", 40.0, 1000.0, 200.0, Unit::Hz).group("Crossover"),
        ParamInfo::new(
            "high_freq",
            "Mid / High",
            1000.0,
            16_000.0,
            3000.0,
            Unit::Hz,
        )
        .group("Crossover"),
        ParamInfo::new("low_width", "Low Width", 0.0, 2.0, 1.0, Unit::Normal).group("Bands"),
        ParamInfo::new("mid_width", "Mid Width", 0.0, 2.0, 1.0, Unit::Normal).group("Bands"),
        ParamInfo::new("high_width", "High Width", 0.0, 2.0, 1.0, Unit::Normal).group("Bands"),
        ParamInfo::new("width", "Width", 0.0, 2.0, 1.0, Unit::Normal).group("Output"),
        ParamInfo::new("output", "Output", -12.0, 12.0, 0.0, Unit::Db).group("Output"),
    ],
};

static PRESETS: &[Preset] = &[
    Preset {
        name: "Neutral",
        tags: &["neutral", "flat", "master"],
        params: &[],
    },
    Preset {
        name: "Wide Master",
        tags: &["master", "wide", "modern"],
        params: &[
            ("low_freq", 150.0),
            ("low_width", 0.6),
            ("mid_width", 1.15),
            ("high_width", 1.35),
        ],
    },
    Preset {
        name: "Mono Bass",
        tags: &["master", "mono", "bass", "club", "vinyl"],
        params: &[("low_freq", 150.0), ("low_width", 0.0)],
    },
    Preset {
        name: "Narrow",
        tags: &["narrow", "focus", "mix"],
        params: &[("width", 0.6)],
    },
    Preset {
        name: "Airy Top",
        tags: &["air", "wide", "bright", "pad"],
        params: &[("high_freq", 6000.0), ("high_width", 1.6)],
    },
    Preset {
        name: "Mono Check",
        tags: &["mono check", "reference", "mix"],
        params: &[("width", 0.0)],
    },
];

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

pub struct Imager {
    sr: f32,
    /// log2 of the split frequencies, so they glide evenly in pitch.
    low_freq: Smoother,
    high_freq: Smoother,
    /// Mid path: the crossovers' allpass, matching the Side's phase.
    mid_x: Crossover3,
    side_x: Crossover3,
    widths: [Smoother; 3],
    width: Smoother,
    output: Smoother,
    countdown: usize,
}

impl Imager {
    pub fn new(sample_rate: f32) -> Self {
        let cr = sample_rate / CONTROL as f32;
        let s = |v: f32| Smoother::new(v, SMOOTH_MS, sample_rate);
        let mut im = Self {
            sr: sample_rate,
            low_freq: Smoother::new(200f32.log2(), SMOOTH_MS, cr),
            high_freq: Smoother::new(3000f32.log2(), SMOOTH_MS, cr),
            mid_x: Crossover3::default(),
            side_x: Crossover3::default(),
            widths: [s(1.0), s(1.0), s(1.0)],
            width: s(1.0),
            output: s(1.0),
            countdown: 0,
        };
        for p in INFO.params {
            im.set_param(p.id, p.default);
        }
        im.reset();
        im
    }

    fn refresh(&mut self) {
        let (lo, hi) = (self.low_freq.value.exp2(), self.high_freq.value.exp2());
        self.mid_x.set(lo, hi, self.sr);
        self.side_x.set(lo, hi, self.sr);
    }

    fn control(&mut self) {
        let moved = glide(&mut self.low_freq, 1e-4) | glide(&mut self.high_freq, 1e-4);
        if moved {
            self.refresh();
        }
    }
}

impl Effect for Imager {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_param(&mut self, id: &str, value: f32) {
        match id {
            "low_freq" => self.low_freq.target = value.clamp(40.0, 1000.0).log2(),
            "high_freq" => self.high_freq.target = value.clamp(1000.0, 16_000.0).log2(),
            "low_width" => self.widths[0].target = value.clamp(0.0, 2.0),
            "mid_width" => self.widths[1].target = value.clamp(0.0, 2.0),
            "high_width" => self.widths[2].target = value.clamp(0.0, 2.0),
            "width" => self.width.target = value.clamp(0.0, 2.0),
            "output" => self.output.target = db_to_gain(value.clamp(-12.0, 12.0)),
            _ => {}
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            if self.countdown == 0 {
                self.control();
                self.countdown = CONTROL;
            }
            self.countdown -= 1;
            let [ml, mm, mh] = self.mid_x.process(0.5 * (*l + *r));
            let [sl, sm, sh] = self.side_x.process(0.5 * (*l - *r));
            let [wl, wm, wh] = &mut self.widths;
            let side = (wl.next() * sl + wm.next() * sm + wh.next() * sh) * self.width.next();
            let mid = ml + mm + mh;
            let g = self.output.next();
            *l = (mid + side) * g;
            *r = (mid - side) * g;
        }
    }

    fn reset(&mut self) {
        self.low_freq.snap();
        self.high_freq.snap();
        self.refresh();
        self.mid_x.reset();
        self.side_x.reset();
        self.widths.iter_mut().for_each(Smoother::snap);
        self.width.snap();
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

    fn sine(freq: f32, amp: f32, phase: f32) -> Vec<f32> {
        (0..N)
            .map(|i| amp * (studio_dsp::TAU * freq * i as f32 / SR + phase).sin())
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

    fn imager(params: &[(&str, f32)]) -> Imager {
        let mut fx = Imager::new(SR);
        for (id, v) in params {
            fx.set_param(id, *v);
        }
        fx.reset();
        fx
    }

    fn run(fx: &mut Imager, l: &[f32], r: &[f32]) -> (Vec<f32>, Vec<f32>) {
        let (mut l, mut r) = (l.to_vec(), r.to_vec());
        fx.process(&mut l, &mut r);
        assert!(l.iter().chain(&r).all(|x| x.is_finite()));
        (l, r)
    }

    fn neg(v: &[f32]) -> Vec<f32> {
        v.iter().map(|x| -x).collect()
    }

    #[test]
    fn neutral_keeps_the_level_and_image() {
        for freq in [40.0, 200.0, 900.0, 3000.0, 12_000.0] {
            // Partly correlated stereo: a level and phase difference between the channels.
            let (l, r) = (sine(freq, 0.5, 0.0), sine(freq, 0.3, 1.0));
            let mut fx = imager(&[]);
            let (ol, or) = run(&mut fx, &l, &r);
            assert!(db(&ol, &l).abs() < 0.1, "{freq} Hz left {} dB", db(&ol, &l));
            assert!(
                db(&or, &r).abs() < 0.1,
                "{freq} Hz right {} dB",
                db(&or, &r)
            );
            let d_in: Vec<f32> = l.iter().zip(&r).map(|(a, b)| a - b).collect();
            let d_out: Vec<f32> = ol.iter().zip(&or).map(|(a, b)| a - b).collect();
            assert!(db(&d_out, &d_in).abs() < 0.1, "{freq} Hz side");
        }
        let (l, r) = (noise(1), noise(2));
        let mut fx = imager(&[]);
        let (ol, or) = run(&mut fx, &l, &r);
        assert!(db(&ol, &l).abs() < 0.1 && db(&or, &r).abs() < 0.1);
    }

    #[test]
    fn zero_width_is_mono() {
        let (l, r) = (noise(3), noise(4));
        for params in [
            &[("width", 0.0)][..],
            &[("low_width", 0.0), ("mid_width", 0.0), ("high_width", 0.0)][..],
        ] {
            let mut fx = imager(params);
            let (ol, or) = run(&mut fx, &l, &r);
            assert!(ol.iter().zip(&or).all(|(a, b)| a == b));
        }
    }

    #[test]
    fn double_width_doubles_a_pure_side_signal() {
        let x = noise(5);
        let mut fx = imager(&[("width", 2.0)]);
        let (ol, or) = run(&mut fx, &x, &neg(&x));
        assert!((db(&ol, &x) - 6.02).abs() < 0.1, "{} dB", db(&ol, &x));
        assert!(ol.iter().zip(&or).all(|(a, b)| (a + b).abs() < 1e-6));
    }

    #[test]
    fn mono_stays_mono_at_any_width() {
        let x = noise(6);
        for w in [0.0, 0.5, 1.0, 1.5, 2.0] {
            let mut fx = imager(&[
                ("width", w),
                ("low_width", 2.0 - w),
                ("mid_width", w),
                ("high_width", 2.0),
            ]);
            let (ol, or) = run(&mut fx, &x, &x);
            assert!(ol.iter().zip(&or).all(|(a, b)| a == b));
            assert!(db(&ol, &x).abs() < 0.1, "the mid passes at width {w}");
        }
    }

    #[test]
    fn high_band_width_leaves_low_side_alone() {
        let params = [("high_width", 2.0), ("high_freq", 3000.0)];
        let low = sine(60.0, 0.4, 0.0);
        let mut fx = imager(&params);
        let (ol, _) = run(&mut fx, &low, &neg(&low));
        assert!(db(&ol, &low).abs() < 0.1, "60 Hz side {} dB", db(&ol, &low));
        let high = sine(12_000.0, 0.4, 0.0);
        let mut fx = imager(&params);
        let (ol, _) = run(&mut fx, &high, &neg(&high));
        assert!(
            (db(&ol, &high) - 6.02).abs() < 0.3,
            "12 kHz side {} dB",
            db(&ol, &high)
        );
    }

    #[test]
    fn width_changes_glide() {
        let x = sine(1000.0, 0.4, 0.0);
        let mut fx = imager(&[]);
        let (mut l, mut r) = (x.clone(), neg(&x));
        fx.process(&mut l[..1000], &mut r[..1000]);
        fx.set_param("width", 0.0);
        fx.process(&mut l[1000..], &mut r[1000..]);
        let peak = |v: &[f32]| v.iter().fold(0.0f32, |a, b| a.max(b.abs()));
        assert!(peak(&l[1000..1048]) > 0.3, "no jump right after the change");
        assert!(peak(&l[N / 2..]) < 1e-3, "and it gets there");
    }

    #[test]
    fn presets_use_real_params_in_range() {
        for name in ["Neutral", "Wide Master", "Mono Bass", "Narrow"] {
            assert!(PRESETS.iter().any(|p| p.name == name), "{name}");
        }
        for p in PRESETS {
            for (id, v) in p.params {
                let info = INFO.params.iter().find(|i| i.id == *id).expect(id);
                assert!((info.min..=info.max).contains(v), "{} {id}", p.name);
            }
        }
    }
}
