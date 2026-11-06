//! Four-band parametric EQ with low and high cuts: the everyday mixing EQ. Bands 1 and 4 can
//! be bells or shelves; the cuts are Butterworth at 12 or 24 dB/oct.

use studio_device::{db_to_gain, DeviceInfo, DeviceRole, Effect, ParamInfo, Preset, Unit};
use studio_dsp::biquad::{Biquad, Shape};
use studio_dsp::Smoother;

const SLOPES: &[&str] = &["12 dB/oct", "24 dB/oct"];
const BAND_SHAPES: &[&str] = &["Bell", "Shelf"];

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "fx.eq",
    name: "Parametric EQ",
    role: DeviceRole::Effect,
    category: "EQ",
    description:
        "Clean four-band parametric EQ with shelving end bands and 12/24 dB low and high cuts.",
    params: &[
        ParamInfo::new("lc_on", "Low Cut", 0.0, 1.0, 0.0, Unit::Toggle).group("Low Cut"),
        ParamInfo::new("lc_freq", "Freq", 20.0, 1000.0, 80.0, Unit::Hz).group("Low Cut"),
        ParamInfo::choice("lc_slope", "Slope", SLOPES, 0).group("Low Cut"),
        ParamInfo::choice("b1_shape", "Shape", BAND_SHAPES, 1).group("Band 1"),
        ParamInfo::new("b1_freq", "Freq", 20.0, 20_000.0, 100.0, Unit::Hz).group("Band 1"),
        ParamInfo::new("b1_gain", "Gain", -18.0, 18.0, 0.0, Unit::Db).group("Band 1"),
        ParamInfo::new("b1_q", "Q", 0.1, 10.0, 0.71, Unit::Generic).group("Band 1"),
        ParamInfo::new("b2_freq", "Freq", 20.0, 20_000.0, 400.0, Unit::Hz).group("Band 2"),
        ParamInfo::new("b2_gain", "Gain", -18.0, 18.0, 0.0, Unit::Db).group("Band 2"),
        ParamInfo::new("b2_q", "Q", 0.1, 10.0, 1.0, Unit::Generic).group("Band 2"),
        ParamInfo::new("b3_freq", "Freq", 20.0, 20_000.0, 2500.0, Unit::Hz).group("Band 3"),
        ParamInfo::new("b3_gain", "Gain", -18.0, 18.0, 0.0, Unit::Db).group("Band 3"),
        ParamInfo::new("b3_q", "Q", 0.1, 10.0, 1.0, Unit::Generic).group("Band 3"),
        ParamInfo::choice("b4_shape", "Shape", BAND_SHAPES, 1).group("Band 4"),
        ParamInfo::new("b4_freq", "Freq", 20.0, 20_000.0, 8000.0, Unit::Hz).group("Band 4"),
        ParamInfo::new("b4_gain", "Gain", -18.0, 18.0, 0.0, Unit::Db).group("Band 4"),
        ParamInfo::new("b4_q", "Q", 0.1, 10.0, 0.71, Unit::Generic).group("Band 4"),
        ParamInfo::new("hc_on", "High Cut", 0.0, 1.0, 0.0, Unit::Toggle).group("High Cut"),
        ParamInfo::new("hc_freq", "Freq", 1000.0, 20_000.0, 16_000.0, Unit::Hz).group("High Cut"),
        ParamInfo::choice("hc_slope", "Slope", SLOPES, 0).group("High Cut"),
        ParamInfo::new("output", "Output", -18.0, 18.0, 0.0, Unit::Db).group("Output"),
    ],
};

static PRESETS: &[Preset] = &[
    Preset {
        name: "Vocal Presence",
        tags: &["vocal", "presence", "clarity"],
        params: &[
            ("lc_on", 1.0),
            ("lc_freq", 90.0),
            ("b2_freq", 300.0),
            ("b2_gain", -2.5),
            ("b2_q", 1.2),
            ("b3_freq", 3500.0),
            ("b3_gain", 3.0),
            ("b3_q", 0.9),
            ("b4_shape", 1.0),
            ("b4_freq", 10_000.0),
            ("b4_gain", 2.5),
        ],
    },
    Preset {
        name: "Kick Punch",
        tags: &["kick", "drums", "punch"],
        params: &[
            ("lc_on", 1.0),
            ("lc_freq", 30.0),
            ("lc_slope", 1.0),
            ("b1_shape", 0.0),
            ("b1_freq", 60.0),
            ("b1_gain", 4.0),
            ("b1_q", 1.4),
            ("b2_freq", 350.0),
            ("b2_gain", -5.0),
            ("b2_q", 1.5),
            ("b3_freq", 4000.0),
            ("b3_gain", 3.0),
            ("b3_q", 1.2),
        ],
    },
    Preset {
        name: "Air",
        tags: &["air", "bright", "vocal", "master"],
        params: &[
            ("b4_shape", 1.0),
            ("b4_freq", 12_000.0),
            ("b4_gain", 4.0),
            ("b4_q", 0.6),
        ],
    },
    Preset {
        name: "Master Polish",
        tags: &["master", "subtle", "polish"],
        params: &[
            ("lc_on", 1.0),
            ("lc_freq", 25.0),
            ("lc_slope", 1.0),
            ("b1_freq", 80.0),
            ("b1_gain", 1.0),
            ("b2_freq", 250.0),
            ("b2_gain", -1.0),
            ("b2_q", 0.8),
            ("b4_freq", 12_000.0),
            ("b4_gain", 1.5),
        ],
    },
    Preset {
        name: "Warm Up",
        tags: &["warm", "bus", "dark"],
        params: &[
            ("b1_freq", 150.0),
            ("b1_gain", 2.5),
            ("b3_freq", 3000.0),
            ("b3_gain", -1.5),
            ("b3_q", 0.7),
            ("b4_freq", 9000.0),
            ("b4_gain", -2.5),
        ],
    },
    Preset {
        name: "Mud Cut",
        tags: &["mix", "clarity", "guitar", "keys"],
        params: &[
            ("lc_on", 1.0),
            ("lc_freq", 100.0),
            ("b2_freq", 280.0),
            ("b2_gain", -4.0),
            ("b2_q", 1.4),
        ],
    },
    Preset {
        name: "Bass Tight",
        tags: &["bass", "tight", "low end"],
        params: &[
            ("lc_on", 1.0),
            ("lc_freq", 35.0),
            ("lc_slope", 1.0),
            ("b1_shape", 0.0),
            ("b1_freq", 90.0),
            ("b1_gain", 2.5),
            ("b1_q", 1.0),
            ("b2_freq", 220.0),
            ("b2_gain", -3.0),
            ("b2_q", 1.2),
            ("b3_freq", 1200.0),
            ("b3_gain", 2.0),
            ("b3_q", 1.0),
            ("hc_on", 1.0),
            ("hc_freq", 8000.0),
        ],
    },
    Preset {
        name: "Hi-Hat Tame",
        tags: &["drums", "hats", "harsh"],
        params: &[
            ("lc_on", 1.0),
            ("lc_freq", 300.0),
            ("lc_slope", 1.0),
            ("b3_freq", 6500.0),
            ("b3_gain", -3.5),
            ("b3_q", 2.0),
        ],
    },
    Preset {
        name: "Telephone",
        tags: &["telephone", "lofi", "radio", "fx"],
        params: &[
            ("lc_on", 1.0),
            ("lc_freq", 400.0),
            ("lc_slope", 1.0),
            ("b3_freq", 1500.0),
            ("b3_gain", 6.0),
            ("b3_q", 1.0),
            ("hc_on", 1.0),
            ("hc_freq", 3200.0),
            ("hc_slope", 1.0),
        ],
    },
];

/// Butterworth Qs: one section for 12 dB/oct, two for 24 dB/oct.
const Q_12: f32 = std::f32::consts::FRAC_1_SQRT_2;
const Q_24: [f32; 2] = [0.541_196_1, 1.306_563];
/// Band gains glide and their coefficients are recomputed every this many samples.
const SUB: usize = 16;
/// Gain and band gain glide time, ms.
const GLIDE_MS: f32 = 10.0;

#[derive(Clone, Copy, Default)]
struct Band {
    shelf: bool,
    freq: f32,
    gain: f32,
    q: f32,
    /// The gain the filters are computed for (dB), gliding to `gain` at the SUB rate.
    glide: f32,
}

#[derive(Clone, Copy, Default)]
struct Chain {
    lc: [Biquad; 2],
    bands: [Biquad; 4],
    hc: [Biquad; 2],
}

pub struct Eq {
    sr: f32,
    lc_on: bool,
    lc_freq: f32,
    lc_steep: bool,
    hc_on: bool,
    hc_freq: f32,
    hc_steep: bool,
    bands: [Band; 4],
    /// Glide coefficient per SUB samples.
    glide_a: f32,
    /// Samples until the next band gain step, counted across blocks.
    countdown: usize,
    /// Linear output gain, smoothed per sample so automating it does not step per block.
    output: Smoother,
    chains: [Chain; 2],
}

impl Eq {
    pub fn new(sample_rate: f32) -> Self {
        let mut eq = Self {
            sr: sample_rate,
            lc_on: false,
            lc_freq: 80.0,
            lc_steep: false,
            hc_on: false,
            hc_freq: 16_000.0,
            hc_steep: false,
            bands: [Band::default(); 4],
            glide_a: (-(SUB as f32) / (GLIDE_MS * 0.001 * sample_rate)).exp(),
            countdown: 0,
            output: Smoother::new(1.0, GLIDE_MS, sample_rate),
            chains: [Chain::default(); 2],
        };
        for p in INFO.params {
            eq.set_param(p.id, p.default);
        }
        eq.snap();
        eq
    }

    fn update(&mut self) {
        let sr = self.sr;
        for ch in &mut self.chains {
            let (q0, q1) = if self.lc_steep {
                (Q_24[0], Q_24[1])
            } else {
                (Q_12, Q_12)
            };
            ch.lc[0].set_highpass(self.lc_freq, q0, sr);
            ch.lc[1].set_highpass(self.lc_freq, q1, sr);
            let (q0, q1) = if self.hc_steep {
                (Q_24[0], Q_24[1])
            } else {
                (Q_12, Q_12)
            };
            ch.hc[0].set_lowpass(self.hc_freq, q0, sr);
            ch.hc[1].set_lowpass(self.hc_freq, q1, sr);
        }
        for i in 0..4 {
            self.set_band(i);
        }
    }

    /// Band `i`'s coefficients at its gliding gain.
    fn set_band(&mut self, i: usize) {
        let b = self.bands[i];
        let shape = match (i, b.shelf) {
            (0, true) => Shape::LowShelf,
            (3, true) => Shape::HighShelf,
            _ => Shape::Peak,
        };
        for ch in &mut self.chains {
            ch.bands[i].set(shape, b.freq, b.q, b.glide, self.sr);
        }
    }

    /// Moves every gliding band gain one SUB step towards its knob.
    fn step_glides(&mut self) {
        for i in 0..4 {
            let b = &mut self.bands[i];
            if b.glide == b.gain {
                continue;
            }
            if b.glide == 0.0 {
                // Back in circuit: start from the clean state of a flat filter.
                self.chains.iter_mut().for_each(|c| c.bands[i].reset());
            }
            b.glide = b.gain + (b.glide - b.gain) * self.glide_a;
            if (b.glide - b.gain).abs() < 1e-3 {
                b.glide = b.gain;
            }
            self.set_band(i);
        }
    }

    /// Settles every glide on its target.
    fn snap(&mut self) {
        for b in &mut self.bands {
            b.glide = b.gain;
        }
        self.output.snap();
        self.update();
    }

    #[inline]
    fn run(&self, ch: &mut Chain, mut x: f32) -> f32 {
        if self.lc_on {
            x = ch.lc[0].process(x);
            if self.lc_steep {
                x = ch.lc[1].process(x);
            }
        }
        for (f, b) in ch.bands.iter_mut().zip(self.bands.iter()) {
            if b.glide != 0.0 {
                x = f.process(x);
            }
        }
        if self.hc_on {
            x = ch.hc[0].process(x);
            if self.hc_steep {
                x = ch.hc[1].process(x);
            }
        }
        x
    }
}

/// "b3_gain" -> (2, "gain").
fn band_param(id: &str) -> Option<(usize, &str)> {
    let (n, field) = id.strip_prefix('b')?.split_once('_')?;
    let n: usize = n.parse().ok()?;
    (1..=4).contains(&n).then_some((n - 1, field))
}

impl Effect for Eq {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_param(&mut self, id: &str, value: f32) {
        match id {
            "lc_on" => self.lc_on = value >= 0.5,
            "lc_freq" => self.lc_freq = value.clamp(20.0, 1000.0),
            "lc_slope" => self.lc_steep = value >= 0.5,
            "hc_on" => self.hc_on = value >= 0.5,
            "hc_freq" => self.hc_freq = value.clamp(1000.0, 20_000.0),
            "hc_slope" => self.hc_steep = value >= 0.5,
            "output" => {
                self.output.target = db_to_gain(value.clamp(-18.0, 18.0));
                return;
            }
            _ => match band_param(id) {
                Some((i, "shape")) => self.bands[i].shelf = value >= 0.5,
                Some((i, "freq")) => self.bands[i].freq = value.clamp(20.0, 20_000.0),
                Some((i, "gain")) => self.bands[i].gain = value.clamp(-18.0, 18.0),
                Some((i, "q")) => self.bands[i].q = value.clamp(0.1, 10.0),
                _ => return,
            },
        }
        self.update();
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let n = left.len().min(right.len());
        let mut start = 0;
        while start < n {
            if self.countdown == 0 {
                self.step_glides();
                self.countdown = SUB;
            }
            let end = (start + self.countdown).min(n);
            self.countdown -= end - start;
            let [mut cl, mut cr] = self.chains;
            for i in start..end {
                let g = self.output.next();
                left[i] = self.run(&mut cl, left[i]) * g;
                right[i] = self.run(&mut cr, right[i]) * g;
            }
            self.chains = [cl, cr];
            start = end;
        }
    }

    fn reset(&mut self) {
        for ch in &mut self.chains {
            ch.lc
                .iter_mut()
                .chain(ch.bands.iter_mut())
                .chain(ch.hc.iter_mut())
                .for_each(Biquad::reset);
        }
        self.countdown = 0;
        self.snap();
    }

    fn presets(&self) -> &'static [Preset] {
        PRESETS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    /// Gain in dB the effect applies to a sine at `freq` (left channel, after settling).
    fn gain_db(fx: &mut Eq, freq: f32) -> f32 {
        let n = 24_000;
        let mut l: Vec<f32> = (0..n)
            .map(|i| 0.5 * (studio_dsp::TAU * freq * i as f32 / SR).sin())
            .collect();
        let input = l.clone();
        let mut r = l.clone();
        fx.reset();
        fx.process(&mut l, &mut r);
        assert!(l.iter().all(|x| x.is_finite()));
        let e = |v: &[f32]| v[n / 2..].iter().map(|x| x * x).sum::<f32>();
        10.0 * (e(&l) / e(&input)).log10()
    }

    #[test]
    fn bell_boosts_and_low_cut_attenuates() {
        let mut fx = Eq::new(SR);
        assert!(gain_db(&mut fx, 1000.0).abs() < 0.1, "flat by default");
        fx.set_param("b2_freq", 1000.0);
        fx.set_param("b2_gain", 12.0);
        assert!((gain_db(&mut fx, 1000.0) - 12.0).abs() < 0.3);
        fx.set_param("lc_on", 1.0);
        fx.set_param("lc_freq", 200.0);
        fx.set_param("lc_slope", 1.0);
        assert!(gain_db(&mut fx, 30.0) < -40.0);
        fx.set_param("hc_on", 1.0);
        fx.set_param("hc_freq", 2000.0);
        assert!(gain_db(&mut fx, 12_000.0) < -20.0);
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
