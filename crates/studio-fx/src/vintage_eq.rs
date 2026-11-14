//! Passive program EQ in the style of the Pultec EQP-1A: broad low boost and attenuation
//! (both at once gives the classic "dip under the boost"), a resonant high boost with a
//! bandwidth control, a high shelf cut, and a gentle tube output stage, oversampled so the
//! tube's harmonics do not fold back.

use studio_device::{db_to_gain, DeviceInfo, DeviceRole, Effect, ParamInfo, Preset, Unit};
use studio_dsp::biquad::{Biquad, Shape};
use studio_dsp::oversample::Oversampler;
use studio_dsp::{OnePole, Smoother};

const LOW_FREQS: &[&str] = &["20 Hz", "30 Hz", "60 Hz", "100 Hz"];
const LOW_HZ: [f32; 4] = [20.0, 30.0, 60.0, 100.0];
const HIGH_FREQS: &[&str] = &[
    "3 kHz", "4 kHz", "5 kHz", "8 kHz", "10 kHz", "12 kHz", "16 kHz",
];
const HIGH_HZ: [f32; 7] = [3000.0, 4000.0, 5000.0, 8000.0, 10_000.0, 12_000.0, 16_000.0];
const ATTEN_FREQS: &[&str] = &["5 kHz", "10 kHz", "20 kHz"];
const ATTEN_HZ: [f32; 3] = [5000.0, 10_000.0, 20_000.0];
const BANDWIDTHS: &[&str] = &["Sharp", "Broad"];
const OVERSAMPLING: &[&str] = &["1x", "2x", "4x"];

/// dB per step of the 0..10 knobs, roughly the hardware's maximums.
const LOW_BOOST_DB: f32 = 1.35;
const LOW_ATTEN_DB: f32 = 1.75;
const HIGH_BOOST_DB: f32 = 1.6;
const HIGH_ATTEN_DB: f32 = 1.6;

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "fx.vintage_eq",
    name: "Vintage EQ",
    role: DeviceRole::Effect,
    category: "EQ",
    description: "Pultec-style passive EQ: fat broad low boost with the dip-boost trick, silky high boost, tube warmth.",
    params: &[
        ParamInfo::choice("low_freq", "Low Freq", LOW_FREQS, 2).group("Low"),
        ParamInfo::new("low_boost", "Boost", 0.0, 10.0, 0.0, Unit::Generic).group("Low"),
        ParamInfo::new("low_atten", "Atten", 0.0, 10.0, 0.0, Unit::Generic).group("Low"),
        ParamInfo::choice("high_freq", "High Freq", HIGH_FREQS, 4).group("High Boost"),
        ParamInfo::choice("high_bw", "Bandwidth", BANDWIDTHS, 1).group("High Boost"),
        ParamInfo::new("high_boost", "Boost", 0.0, 10.0, 0.0, Unit::Generic).group("High Boost"),
        ParamInfo::choice("atten_freq", "Atten Freq", ATTEN_FREQS, 1).group("High Atten"),
        ParamInfo::new("high_atten", "Atten", 0.0, 10.0, 0.0, Unit::Generic).group("High Atten"),
        ParamInfo::new("drive", "Tube Drive", 0.0, 1.0, 0.2, Unit::Normal).group("Output"),
        ParamInfo::new("output", "Output", -18.0, 18.0, 0.0, Unit::Db).group("Output"),
        ParamInfo::choice("oversampling", "Oversampling", OVERSAMPLING, 1).group("Output"),
    ],
};

static PRESETS: &[Preset] = &[
    Preset {
        name: "Kick Dip-Boost",
        tags: &["kick", "drums", "low end", "classic"],
        params: &[
            ("low_freq", 2.0),
            ("low_boost", 5.0),
            ("low_atten", 4.0),
            ("drive", 0.3),
        ],
    },
    Preset {
        name: "Bass Weight",
        tags: &["bass", "warm", "low end"],
        params: &[
            ("low_freq", 1.0),
            ("low_boost", 6.0),
            ("high_atten", 2.0),
            ("atten_freq", 1.0),
        ],
    },
    Preset {
        name: "Vocal Air",
        tags: &["vocal", "air", "bright"],
        params: &[
            ("high_freq", 5.0),
            ("high_bw", 1.0),
            ("high_boost", 4.0),
            ("drive", 0.2),
        ],
    },
    Preset {
        name: "Master Sheen",
        tags: &["master", "subtle", "air", "glue"],
        params: &[
            ("low_freq", 1.0),
            ("low_boost", 2.0),
            ("low_atten", 1.0),
            ("high_freq", 6.0),
            ("high_bw", 1.0),
            ("high_boost", 2.0),
            ("drive", 0.15),
        ],
    },
    Preset {
        name: "Warm Tube",
        tags: &["warm", "bus", "tube", "dark"],
        params: &[
            ("low_freq", 3.0),
            ("low_boost", 3.0),
            ("high_atten", 4.0),
            ("atten_freq", 1.0),
            ("drive", 0.6),
        ],
    },
    Preset {
        name: "Snare Crack",
        tags: &["snare", "drums", "presence"],
        params: &[
            ("high_freq", 2.0),
            ("high_bw", 0.0),
            ("high_boost", 5.0),
            ("low_freq", 3.0),
            ("low_atten", 3.0),
        ],
    },
    Preset {
        name: "Acoustic Sparkle",
        tags: &["guitar", "acoustic", "bright"],
        params: &[
            ("high_freq", 4.0),
            ("high_bw", 1.0),
            ("high_boost", 3.5),
            ("low_freq", 3.0),
            ("low_atten", 2.5),
        ],
    },
    Preset {
        name: "Dark Vintage",
        tags: &["dark", "vintage", "lofi", "warm"],
        params: &[
            ("high_atten", 7.0),
            ("atten_freq", 0.0),
            ("low_boost", 2.0),
            ("drive", 0.7),
        ],
    },
];

#[derive(Clone, Copy, Default)]
struct Chain {
    low_boost: Biquad,
    low_atten: Biquad,
    high_boost: Biquad,
    high_atten: Biquad,
}

pub struct VintageEq {
    sr: f32,
    low_freq: usize,
    low_boost: f32,
    low_atten: f32,
    high_freq: usize,
    high_broad: bool,
    high_boost: f32,
    atten_freq: usize,
    high_atten: f32,
    drive: f32,
    /// Linear output gain, smoothed per sample so automating it does not step per block.
    output: Smoother,
    chains: [Chain; 2],
    dc_block: [OnePole; 2],
    os: [Oversampler; 2],
}

impl VintageEq {
    pub fn new(sample_rate: f32) -> Self {
        let mut eq = Self {
            sr: sample_rate,
            low_freq: 2,
            low_boost: 0.0,
            low_atten: 0.0,
            high_freq: 4,
            high_broad: true,
            high_boost: 0.0,
            atten_freq: 1,
            high_atten: 0.0,
            drive: 0.2,
            output: Smoother::new(1.0, 10.0, sample_rate),
            chains: [Chain::default(); 2],
            dc_block: [
                OnePole::new(8.0, sample_rate),
                OnePole::new(8.0, sample_rate),
            ],
            os: [Oversampler::new(2), Oversampler::new(2)],
        };
        eq.update();
        eq.output.snap();
        eq
    }

    fn update(&mut self) {
        let sr = self.sr;
        let f = LOW_HZ[self.low_freq];
        let hf = HIGH_HZ[self.high_freq];
        let q = if self.high_broad { 0.6 } else { 1.8 };
        for ch in &mut self.chains {
            // The boost is a gentle, slightly resonant shelf; the attenuation's corner sits
            // higher, so with both engaged the low end swells while the low mids dip.
            ch.low_boost
                .set(Shape::LowShelf, f, 0.9, self.low_boost * LOW_BOOST_DB, sr);
            ch.low_atten.set(
                Shape::LowShelf,
                f * 2.5,
                0.5,
                -self.low_atten * LOW_ATTEN_DB,
                sr,
            );
            ch.high_boost
                .set(Shape::Peak, hf, q, self.high_boost * HIGH_BOOST_DB, sr);
            ch.high_atten.set(
                Shape::HighShelf,
                ATTEN_HZ[self.atten_freq].min(sr * 0.4),
                0.6,
                -self.high_atten * HIGH_ATTEN_DB,
                sr,
            );
        }
    }

    /// Tube stage: asymmetric soft saturation that is transparent at drive 0.
    #[inline]
    fn tube(drive: f32, x: f32) -> f32 {
        if drive <= 0.0 {
            return x;
        }
        let g = 1.0 + drive * 3.0;
        let bias = 0.15 * drive;
        let y = ((x + bias) * g).tanh() - (bias * g).tanh();
        x + (y / g - x) * drive.sqrt()
    }
}

impl Effect for VintageEq {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_oversampling_cap(&mut self, cap: Option<usize>) {
        let cap = cap.unwrap_or(4);
        for o in &mut self.os {
            o.set_cap(cap);
        }
    }

    fn set_param(&mut self, id: &str, value: f32) {
        let idx = |n: usize| (value.round().max(0.0) as usize).min(n - 1);
        match id {
            "low_freq" => self.low_freq = idx(LOW_HZ.len()),
            "low_boost" => self.low_boost = value.clamp(0.0, 10.0),
            "low_atten" => self.low_atten = value.clamp(0.0, 10.0),
            "high_freq" => self.high_freq = idx(HIGH_HZ.len()),
            "high_bw" => self.high_broad = value >= 0.5,
            "high_boost" => self.high_boost = value.clamp(0.0, 10.0),
            "atten_freq" => self.atten_freq = idx(ATTEN_HZ.len()),
            "high_atten" => self.high_atten = value.clamp(0.0, 10.0),
            "drive" => self.drive = value.clamp(0.0, 1.0),
            "output" => self.output.target = db_to_gain(value.clamp(-18.0, 18.0)),
            "oversampling" => {
                let f = 1 << (value.round().clamp(0.0, 2.0) as usize);
                self.os.iter_mut().for_each(|o| o.set_factor(f));
                return;
            }
            _ => return,
        }
        self.update();
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let drive = self.drive;
        // Each channel runs through the block on its own, along the same gain glide.
        let start = self.output.clone();
        for (c, buf) in [&mut *left, &mut *right].into_iter().enumerate() {
            let mut out = start.clone();
            let ch = &mut self.chains[c];
            let dc = &mut self.dc_block[c];
            let os = &mut self.os[c];
            for s in buf.iter_mut() {
                let mut x = ch.low_boost.process(*s);
                x = ch.low_atten.process(x);
                x = ch.high_boost.process(x);
                x = ch.high_atten.process(x);
                // Through the oversampler even when clean, so the latency never changes.
                x = os.process(x, |v| Self::tube(drive, v));
                if drive > 0.0 {
                    x = dc.highpass(x);
                }
                *s = x * out.next();
            }
            self.output = out;
        }
    }

    fn reset(&mut self) {
        for ch in &mut self.chains {
            ch.low_boost.reset();
            ch.low_atten.reset();
            ch.high_boost.reset();
            ch.high_atten.reset();
        }
        self.dc_block.iter_mut().for_each(OnePole::reset);
        self.os.iter_mut().for_each(Oversampler::reset);
        self.output.snap();
    }

    fn latency(&self) -> usize {
        self.os[0].latency()
    }

    fn presets(&self) -> &'static [Preset] {
        PRESETS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    fn gain_db(fx: &mut VintageEq, freq: f32) -> f32 {
        let n = 24_000;
        let input: Vec<f32> = (0..n)
            .map(|i| 0.25 * (studio_dsp::TAU * freq * i as f32 / SR).sin())
            .collect();
        let (mut l, mut r) = (input.clone(), input.clone());
        fx.reset();
        fx.process(&mut l, &mut r);
        assert!(l.iter().all(|x| x.is_finite() && x.abs() < 4.0));
        let e = |v: &[f32]| v[n / 2..].iter().map(|x| x * x).sum::<f32>();
        10.0 * (e(&l) / e(&input)).log10()
    }

    #[test]
    fn boosts_cuts_and_dip_boost() {
        let mut fx = VintageEq::new(SR);
        fx.set_param("drive", 0.0);
        assert!(gain_db(&mut fx, 1000.0).abs() < 0.1, "flat at rest");
        fx.set_param("low_boost", 8.0);
        let boost_only_200 = gain_db(&mut fx, 200.0);
        assert!(gain_db(&mut fx, 30.0) > 7.0);
        fx.set_param("low_atten", 6.0);
        // The dip: with both engaged the low mids sit below where the boost alone left them.
        assert!(gain_db(&mut fx, 200.0) < boost_only_200 - 3.0);
        fx.set_param("high_boost", 10.0);
        assert!(gain_db(&mut fx, 10_000.0) > 10.0);
        fx.set_param("high_boost", 0.0);
        fx.set_param("high_atten", 10.0);
        assert!(gain_db(&mut fx, 15_000.0) < -6.0);
        // Driven hard it stays bounded (checked in gain_db).
        fx.set_param("drive", 1.0);
        fx.set_param("output", 18.0);
        gain_db(&mut fx, 60.0);
    }

    /// Amplitude at `freq` over the second half (single-bin DFT).
    fn bin(v: &[f32], freq: f32) -> f32 {
        let half = &v[v.len() / 2..];
        let (mut re, mut im) = (0.0f32, 0.0f32);
        for (i, x) in half.iter().enumerate() {
            let p = studio_dsp::TAU * freq * i as f32 / SR;
            re += x * p.cos();
            im += x * p.sin();
        }
        2.0 * (re * re + im * im).sqrt() / half.len() as f32
    }

    #[test]
    fn oversampling_keeps_tube_harmonics_from_aliasing() {
        // A hot 15 kHz tone: its 2nd and 3rd harmonics fold to 18 kHz and 3 kHz at 1x.
        let x: Vec<f32> = (0..24_000)
            .map(|i| 0.8 * (studio_dsp::TAU * 15_000.0 * i as f32 / SR).sin())
            .collect();
        let mut fx = VintageEq::new(SR);
        fx.set_param("drive", 1.0);
        let mut alias = Vec::new();
        for os in 0..3 {
            fx.set_param("oversampling", os as f32);
            let (mut l, mut r) = (x.clone(), x.clone());
            fx.reset();
            fx.process(&mut l, &mut r);
            alias.push(bin(&l, 18_000.0) + bin(&l, 3000.0));
        }
        assert!(alias[0] > 1e-3 && alias[1] < alias[0] * 0.1, "{alias:?}");
        assert!(alias[2] <= alias[1] * 1.5, "{alias:?}");
        assert_eq!(fx.latency(), 20);
        fx.set_param("oversampling", 0.0);
        assert_eq!(fx.latency(), 0);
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
