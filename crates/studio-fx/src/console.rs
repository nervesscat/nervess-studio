//! Analog console: the summing-bus and channel colour of a mixing desk, for every channel and
//! bus. Drive into a transformer stage that saturates the lows on their own (thicker bottom
//! end), then an oversampled amplifier stage with an even/odd harmonic balance, the model's
//! gentle high-frequency roll-off, a little stereo crosstalk and an optional noise floor.
//! Auto-gain takes the drive back out so the colour can be judged at the same level.

use studio_device::{db_to_gain, DeviceInfo, DeviceRole, Effect, ParamInfo, Preset, Unit};
use studio_dsp::biquad::{Biquad, Shape};
use studio_dsp::oversample::Oversampler;
use studio_dsp::saturate::tanh_fast;
use studio_dsp::{OnePole, Smoother};

const MODELS: &[&str] = &["British E", "British A", "American", "Tube"];
/// The oversampling factor of the nonlinear stages.
const OS: usize = 2;
/// The dry path's delay buffer: longer than the 2x oversampler's latency.
const DRY_LEN: usize = 32;
/// Crosstalk at full amount: -30 dB of the other side.
const CROSSTALK_MAX: f32 = 0.0316;
/// The noise param at or below this is off.
const NOISE_OFF_DB: f32 = -120.0;

/// What sets one console apart from another.
struct Model {
    /// Amplifier stage pre-gain: how early it starts to bend (headroom, inverted).
    heat: f32,
    /// The stage's own asymmetry (even harmonics), added to the `even` param.
    asym: f32,
    /// Transformer: the band it saturates (below this), and how hard at full iron.
    iron_hz: f32,
    iron_gain: f32,
    /// The low shelf the iron adds at full amount, in dB.
    iron_shelf_db: f32,
    /// High-frequency roll-off of the output stage.
    hf_hz: f32,
    /// Knee hardness of the amplifier stage: 0 is a smooth tanh, 1 a firmer op-amp edge.
    knee: f32,
}

const MODEL: [Model; 4] = [
    // British E: clean-ish, fast, a touch of iron.
    Model {
        heat: 0.55,
        asym: 0.04,
        iron_hz: 90.0,
        iron_gain: 1.2,
        iron_shelf_db: 0.4,
        hf_hz: 30_000.0,
        knee: 0.2,
    },
    // British A: transformer-heavy, big iron, softer top.
    Model {
        heat: 0.8,
        asym: 0.12,
        iron_hz: 160.0,
        iron_gain: 3.0,
        iron_shelf_db: 1.5,
        hf_hz: 19_000.0,
        knee: 0.0,
    },
    // American: punchy op-amp, firm knee, mostly odd.
    Model {
        heat: 0.9,
        asym: 0.02,
        iron_hz: 100.0,
        iron_gain: 1.6,
        iron_shelf_db: 0.8,
        hf_hz: 24_000.0,
        knee: 0.7,
    },
    // Tube: lopsided and warm, the darkest top.
    Model {
        heat: 0.7,
        asym: 0.35,
        iron_hz: 130.0,
        iron_gain: 2.0,
        iron_shelf_db: 1.0,
        hf_hz: 15_000.0,
        knee: 0.0,
    },
];

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "fx.console",
    name: "Console",
    role: DeviceRole::Effect,
    category: "Saturation",
    description: "Analog console emulation for channels and buses: transformer iron that thickens the lows, even/odd harmonic colour, soft highs, crosstalk and an optional noise floor. Four desk models.",
    params: &[
        ParamInfo::choice("model", "Model", MODELS, 0).group("Console"),
        ParamInfo::new("drive", "Drive", 0.0, 24.0, 6.0, Unit::Db).group("Console"),
        ParamInfo::new("iron", "Iron", 0.0, 1.0, 0.5, Unit::Normal).group("Transformer"),
        ParamInfo::new("even", "Even Harmonics", 0.0, 1.0, 0.3, Unit::Normal).group("Harmonics"),
        ParamInfo::new("crosstalk", "Crosstalk", 0.0, 1.0, 0.3, Unit::Normal).group("Bus"),
        ParamInfo::new("noise", "Noise Floor", NOISE_OFF_DB, -60.0, NOISE_OFF_DB, Unit::Db)
            .group("Bus"),
        ParamInfo::new("auto_gain", "Auto Gain", 0.0, 1.0, 1.0, Unit::Toggle).group("Output"),
        ParamInfo::new("output", "Output", -12.0, 12.0, 0.0, Unit::Db).group("Output"),
        ParamInfo::new("mix", "Mix", 0.0, 1.0, 1.0, Unit::Normal).group("Output"),
    ],
};

static PRESETS: &[Preset] = &[
    Preset {
        name: "Clean Channel",
        tags: &["channel", "subtle", "transparent"],
        params: &[
            ("model", 0.0),
            ("drive", 2.0),
            ("iron", 0.2),
            ("even", 0.1),
            ("crosstalk", 0.2),
        ],
    },
    Preset {
        name: "British Bus Glue",
        tags: &["bus", "glue", "warm"],
        params: &[
            ("model", 0.0),
            ("drive", 8.0),
            ("iron", 0.5),
            ("even", 0.3),
            ("crosstalk", 0.4),
        ],
    },
    Preset {
        name: "Iron Drums",
        tags: &["drums", "bus", "saturation", "warm"],
        params: &[
            ("model", 1.0),
            ("drive", 14.0),
            ("iron", 0.9),
            ("even", 0.4),
            ("crosstalk", 0.3),
        ],
    },
    Preset {
        name: "American Punch",
        tags: &["drums", "punchy", "bus"],
        params: &[
            ("model", 2.0),
            ("drive", 12.0),
            ("iron", 0.4),
            ("even", 0.1),
            ("crosstalk", 0.2),
        ],
    },
    Preset {
        name: "Tube Vocal",
        tags: &["vocal", "warm", "channel"],
        params: &[
            ("model", 3.0),
            ("drive", 9.0),
            ("iron", 0.4),
            ("even", 0.6),
            ("crosstalk", 0.1),
        ],
    },
    Preset {
        name: "Thick Bass",
        tags: &["bass", "warm", "saturation"],
        params: &[
            ("model", 1.0),
            ("drive", 10.0),
            ("iron", 1.0),
            ("even", 0.5),
            ("crosstalk", 0.0),
        ],
    },
    Preset {
        name: "Summing Master",
        tags: &["master", "glue", "subtle"],
        params: &[
            ("model", 0.0),
            ("drive", 4.0),
            ("iron", 0.3),
            ("even", 0.2),
            ("crosstalk", 0.5),
            ("output", -0.5),
        ],
    },
    Preset {
        name: "Parallel Desk Crush",
        tags: &["drums", "parallel", "saturation"],
        params: &[
            ("model", 2.0),
            ("drive", 24.0),
            ("iron", 0.8),
            ("even", 0.3),
            ("mix", 0.35),
        ],
    },
];

/// The amplifier stage's settings, derived from the model and params in `update`.
#[derive(Clone, Copy)]
struct Stage {
    heat: f32,
    asym: f32,
    /// `tanh_fast(asym)`, removed again so the stage is centred at rest.
    offset: f32,
    /// Divides out the small-signal slope so a quiet signal passes at unity.
    norm: f32,
    knee: f32,
    iron: f32,
    iron_gain: f32,
}

impl Stage {
    #[inline]
    fn curve(&self, u: f32) -> f32 {
        // Blend a smooth tanh with a firmer cubic edge for the op-amp models.
        let smooth = tanh_fast(u);
        let firm = {
            let c = (u * 0.8).clamp(-1.0, 1.0);
            1.25 * (1.5 * c - 0.5 * c * c * c) / 1.5
        };
        smooth + (firm - smooth) * self.knee
    }

    /// One oversampled sample through the transformer and amplifier stages.
    #[inline]
    fn run(&self, iron_lp: &mut OnePole, x: f32) -> f32 {
        // Transformer: the lows saturate on their own, adding odd harmonics down low.
        let lo = iron_lp.lowpass(x);
        let g = self.iron_gain;
        let lo_sat = tanh_fast(lo * g) / g;
        let v = x + (lo_sat - lo) * self.iron;
        // Amplifier: asymmetric about its operating point for the even harmonics.
        let u = v * self.heat;
        (self.curve(u + self.asym) - self.offset) * self.norm
    }
}

struct Channel {
    os: Oversampler,
    iron_lp: OnePole,
    shelf: Biquad,
    hf: Biquad,
    dc: OnePole,
    rng: u32,
    seed: u32,
    dry: [f32; DRY_LEN],
    pos: usize,
}

impl Channel {
    fn new(seed: u32, sr: f32) -> Self {
        Self {
            os: Oversampler::new(OS),
            iron_lp: OnePole::new(100.0, sr * OS as f32),
            shelf: Biquad::new(),
            hf: Biquad::new(),
            dc: OnePole::new(8.0, sr),
            rng: seed,
            seed,
            dry: [0.0; DRY_LEN],
            pos: 0,
        }
    }

    fn reset(&mut self) {
        self.os.reset();
        self.iron_lp.reset();
        self.shelf.reset();
        self.hf.reset();
        self.dc.reset();
        self.rng = self.seed;
        self.dry = [0.0; DRY_LEN];
        self.pos = 0;
    }

    /// White noise at unit RMS from a xorshift generator.
    #[inline]
    fn noise(&mut self) -> f32 {
        let mut s = self.rng;
        s ^= s << 13;
        s ^= s >> 17;
        s ^= s << 5;
        self.rng = s;
        // Uniform -1..1 has an RMS of 1/sqrt(3).
        ((s as f32 / u32::MAX as f32) * 2.0 - 1.0) * 1.732_050_8
    }
}

pub struct Console {
    sr: f32,
    model: usize,
    drive: f32,
    iron: f32,
    even: f32,
    crosstalk: f32,
    noise: f32,
    auto_gain: bool,
    /// Linear output gain, smoothed per sample so automating it does not step per block.
    output: Smoother,
    mix: f32,
    stage: Stage,
    ch: [Channel; 2],
}

impl Console {
    pub fn new(sample_rate: f32) -> Self {
        let mut c = Self {
            sr: sample_rate,
            model: 0,
            drive: 1.0,
            iron: 0.5,
            even: 0.3,
            crosstalk: 0.0,
            noise: 0.0,
            auto_gain: true,
            output: Smoother::new(1.0, 10.0, sample_rate),
            mix: 1.0,
            stage: Stage {
                heat: 1.0,
                asym: 0.0,
                offset: 0.0,
                norm: 1.0,
                knee: 0.0,
                iron: 0.0,
                iron_gain: 1.0,
            },
            ch: [
                Channel::new(0x1234_5679, sample_rate),
                Channel::new(0x0BAD_F00D, sample_rate),
            ],
        };
        for p in INFO.params {
            c.set_param(p.id, p.default);
        }
        c.output.snap();
        c.reset();
        c
    }

    fn update(&mut self) {
        let m = &MODEL[self.model];
        let sr = self.sr;
        let asym = m.asym + 0.4 * self.even;
        let mut stage = Stage {
            heat: m.heat,
            asym,
            offset: 0.0,
            norm: 1.0,
            knee: m.knee,
            iron: self.iron,
            iron_gain: m.iron_gain,
        };
        stage.offset = stage.curve(asym);
        // The slope at the operating point, measured, so quiet signals pass at unity.
        let h = 1e-3;
        let slope = (stage.curve(asym + h) - stage.curve(asym - h)) / (2.0 * h);
        stage.norm = 1.0 / (slope * m.heat).max(1e-3);
        self.stage = stage;
        let hf_hz = m.hf_hz.min(sr * 0.45);
        for c in &mut self.ch {
            c.iron_lp.set(m.iron_hz, sr * OS as f32);
            c.shelf.set(
                Shape::LowShelf,
                m.iron_hz * 0.6,
                0.7,
                m.iron_shelf_db * self.iron,
                sr,
            );
            c.hf.set(Shape::LowPass, hf_hz, 0.6, 0.0, sr);
        }
    }
}

impl Effect for Console {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_param(&mut self, id: &str, value: f32) {
        match id {
            "model" => self.model = (value.round().max(0.0) as usize).min(MODELS.len() - 1),
            "drive" => self.drive = db_to_gain(value.clamp(0.0, 24.0)),
            "iron" => self.iron = value.clamp(0.0, 1.0),
            "even" => self.even = value.clamp(0.0, 1.0),
            "crosstalk" => self.crosstalk = value.clamp(0.0, 1.0) * CROSSTALK_MAX,
            "noise" => {
                let db = value.clamp(NOISE_OFF_DB, -60.0);
                self.noise = if db <= NOISE_OFF_DB {
                    0.0
                } else {
                    db_to_gain(db)
                };
            }
            "auto_gain" => self.auto_gain = value >= 0.5,
            "output" => self.output.target = db_to_gain(value.clamp(-12.0, 12.0)),
            "mix" => self.mix = value.clamp(0.0, 1.0),
            _ => return,
        }
        self.update();
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let stage = self.stage;
        let drive = self.drive;
        let take_back = if self.auto_gain { 1.0 / drive } else { 1.0 };
        let (ct, noise, mix) = (self.crosstalk, self.noise, self.mix);
        let lat = self.ch[0].os.latency();
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let makeup = self.output.next() * take_back;
            let (dl, dr) = (*l, *r);
            // A little of each side leaks into the other through the summing network.
            let inputs = [dl + ct * dr, dr + ct * dl];
            for ((c, s), (dry, x)) in self
                .ch
                .iter_mut()
                .zip([&mut *l, &mut *r])
                .zip([dl, dr].into_iter().zip(inputs))
            {
                c.dry[c.pos] = dry;
                let delayed = c.dry[(c.pos + DRY_LEN - lat) % DRY_LEN];
                c.pos = (c.pos + 1) % DRY_LEN;

                let iron_lp = &mut c.iron_lp;
                let mut y = c.os.process(x * drive, |v| stage.run(iron_lp, v));
                y = c.hf.process(c.shelf.process(c.dc.highpass(y)));
                y *= makeup;
                if noise > 0.0 {
                    y += c.noise() * noise;
                }
                *s = delayed + (y - delayed) * mix;
            }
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
    use studio_dsp::TAU;

    const SR: f32 = 48_000.0;

    fn sine(freq: f32, amp: f32, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| amp * (TAU * freq * i as f32 / SR).sin())
            .collect()
    }

    fn run(c: &mut Console, x: &[f32], limit: f32) -> Vec<f32> {
        let (mut l, mut r) = (x.to_vec(), x.to_vec());
        c.reset();
        c.process(&mut l, &mut r);
        assert!(l
            .iter()
            .chain(r.iter())
            .all(|v| v.is_finite() && v.abs() < limit));
        l
    }

    /// Magnitude at `freq` over the second half of `v` (a whole number of cycles).
    fn bin(v: &[f32], freq: f32) -> f32 {
        let half = &v[v.len() / 2..];
        let (mut re, mut im) = (0.0f32, 0.0f32);
        for (i, x) in half.iter().enumerate() {
            let p = TAU * freq * i as f32 / SR;
            re += x * p.cos();
            im += x * p.sin();
        }
        (re * re + im * im).sqrt()
    }

    fn thd(v: &[f32], f0: f32) -> f32 {
        let h: f32 = (2..=5).map(|k| bin(v, f0 * k as f32).powi(2)).sum();
        h.sqrt() / bin(v, f0)
    }

    #[test]
    fn adds_harmonics_when_driven() {
        let x = sine(200.0, 0.3, 19_200);
        for model in 0..MODELS.len() {
            let mut c = Console::new(SR);
            c.set_param("model", model as f32);
            c.set_param("even", 0.5);
            let mut d = Vec::new();
            for db in [0.0, 12.0, 24.0] {
                c.set_param("drive", db);
                d.push(thd(&run(&mut c, &x, 4.0), 200.0));
            }
            assert!(d[0] < d[1] && d[1] < d[2], "model {model}: {d:?}");
            assert!(d[2] > 0.05, "model {model}: {d:?}");
            // Even harmonics show up with the asymmetry.
            let y = run(&mut c, &x, 4.0);
            assert!(bin(&y, 400.0) > 0.01 * bin(&y, 200.0), "model {model}");
        }
    }

    #[test]
    fn near_transparent_at_low_drive() {
        let mut c = Console::new(SR);
        c.set_param("drive", 0.0);
        c.set_param("iron", 0.0);
        c.set_param("even", 0.0);
        c.set_param("crosstalk", 0.0);
        let x = sine(1000.0, 0.1, 19_200);
        let y = run(&mut c, &x, 1.0);
        assert!(thd(&y, 1000.0) < 0.005, "{}", thd(&y, 1000.0));
        let gain_db = 20.0 * (bin(&y, 1000.0) / bin(&x, 1000.0)).log10();
        assert!(gain_db.abs() < 0.5, "{gain_db}");
    }

    #[test]
    fn stays_finite_and_bounded_at_max_drive() {
        let x = sine(60.0, 1.0, 9600);
        for model in 0..MODELS.len() {
            let mut c = Console::new(SR);
            for p in INFO.params {
                c.set_param(p.id, p.max);
            }
            c.set_param("model", model as f32);
            run(&mut c, &x, 4.0);
            // Without the auto-gain the stage still saturates to a sane level.
            c.set_param("auto_gain", 0.0);
            c.set_param("output", 0.0);
            run(&mut c, &x, 4.0);
        }
        assert_eq!(Console::new(SR).latency(), 16);
    }

    #[test]
    fn noise_floor_is_off_by_default_and_at_level_when_on() {
        let mut c = Console::new(SR);
        let silence = vec![0.0; 24_000];
        assert!(run(&mut c, &silence, 1e-9).iter().all(|v| *v == 0.0));
        c.set_param("noise", -60.0);
        let a = run(&mut c, &silence, 1.0);
        let rms = (a.iter().map(|v| v * v).sum::<f32>() / a.len() as f32).sqrt();
        let db = 20.0 * rms.log10();
        assert!((db + 60.0).abs() < 3.0, "{db}");
        // Deterministic after a reset.
        assert_eq!(a, run(&mut c, &silence, 1.0));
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
