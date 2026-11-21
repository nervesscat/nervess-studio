//! Lo-fi: the dusty-record and worn-tape box. Vinyl crackle, hiss and mains hum, a
//! band-limit for radio and telephone tone, wow and flutter, warm saturation and an aged,
//! narrowed stereo image. Bit and sample-rate reduction live in `fx.bitcrush`.

use studio_device::{db_to_gain, DeviceInfo, DeviceRole, Effect, ParamInfo, Preset, Unit};
use studio_dsp::{Crackle, DelayLine, Drift, Lfo, LfoShape, PinkNoise, Svf, TAU};

const HUM: &[&str] = &["Off", "50 Hz", "60 Hz"];
/// Peak wow and flutter excursions of the delay, in ms.
const WOW_MS: f32 = 3.0;
const FLUTTER_MS: f32 = 0.25;
/// About Butterworth for the SVF (k = sqrt 2).
const BUTTER: f32 = 0.296;

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "fx.lofi",
    name: "Lo-Fi",
    role: DeviceRole::Effect,
    category: "Lo-fi",
    description: "Vinyl crackle, hiss and hum, radio band-limit, wow and flutter, warm saturation: instant old-record and dusty-sampler character.",
    params: &[
        ParamInfo::new("crackle", "Crackle", 0.0, 1.0, 0.3, Unit::Normal).group("Vinyl"),
        ParamInfo::new("density", "Density", 0.5, 100.0, 8.0, Unit::Generic).group("Vinyl"),
        ParamInfo::new("hiss", "Hiss", -90.0, -20.0, -60.0, Unit::Db).group("Noise"),
        ParamInfo::choice("hum", "Hum", HUM, 0).group("Noise"),
        ParamInfo::new("hum_level", "Hum Level", -80.0, -20.0, -50.0, Unit::Db).group("Noise"),
        ParamInfo::new("low_cut", "Low Cut", 20.0, 1000.0, 60.0, Unit::Hz).group("Bandwidth"),
        ParamInfo::new("high_cut", "High Cut", 1000.0, 20_000.0, 9000.0, Unit::Hz)
            .group("Bandwidth"),
        ParamInfo::new("wow", "Wow", 0.0, 1.0, 0.2, Unit::Normal).group("Wobble"),
        ParamInfo::new("wow_rate", "Wow Rate", 0.1, 4.0, 0.6, Unit::Hz).group("Wobble"),
        ParamInfo::new("flutter", "Flutter", 0.0, 1.0, 0.1, Unit::Normal).group("Wobble"),
        ParamInfo::new("drive", "Saturation", 0.0, 1.0, 0.2, Unit::Normal).group("Character"),
        ParamInfo::new("age", "Age", 0.0, 1.0, 0.3, Unit::Normal).group("Character"),
        ParamInfo::new("mix", "Mix", 0.0, 1.0, 1.0, Unit::Normal).group("Output"),
    ],
};

static PRESETS: &[Preset] = &[
    Preset {
        name: "Vinyl Classic",
        tags: &["vinyl", "old record", "warm"],
        params: &[
            ("crackle", 0.4),
            ("density", 10.0),
            ("hiss", -58.0),
            ("high_cut", 12_000.0),
            ("wow", 0.15),
            ("flutter", 0.05),
            ("age", 0.2),
        ],
    },
    Preset {
        name: "Lo-Fi Hip Hop",
        tags: &["lofi hip hop", "dusty", "chill", "vinyl"],
        params: &[
            ("crackle", 0.5),
            ("density", 6.0),
            ("hiss", -55.0),
            ("low_cut", 90.0),
            ("high_cut", 7000.0),
            ("wow", 0.35),
            ("wow_rate", 0.5),
            ("flutter", 0.15),
            ("drive", 0.35),
            ("age", 0.4),
        ],
    },
    Preset {
        name: "AM Radio",
        tags: &["radio", "mono", "band-limited"],
        params: &[
            ("crackle", 0.0),
            ("hiss", -45.0),
            ("low_cut", 250.0),
            ("high_cut", 4500.0),
            ("wow", 0.0),
            ("flutter", 0.0),
            ("drive", 0.5),
            ("age", 1.0),
        ],
    },
    Preset {
        name: "Telephone",
        tags: &["telephone", "mono", "band-limited", "vocal"],
        params: &[
            ("crackle", 0.0),
            ("hiss", -70.0),
            ("low_cut", 400.0),
            ("high_cut", 3200.0),
            ("wow", 0.0),
            ("flutter", 0.0),
            ("drive", 0.6),
            ("age", 1.0),
        ],
    },
    Preset {
        name: "Worn Cassette",
        tags: &["cassette", "tape", "wobble", "warm"],
        params: &[
            ("crackle", 0.0),
            ("hiss", -48.0),
            ("low_cut", 50.0),
            ("high_cut", 8000.0),
            ("wow", 0.5),
            ("wow_rate", 0.8),
            ("flutter", 0.4),
            ("drive", 0.4),
            ("age", 0.3),
        ],
    },
    Preset {
        name: "Old Record 78",
        tags: &["old record", "vinyl", "1930s", "mono"],
        params: &[
            ("crackle", 0.8),
            ("density", 25.0),
            ("hiss", -40.0),
            ("hum", 2.0),
            ("hum_level", -52.0),
            ("low_cut", 200.0),
            ("high_cut", 5000.0),
            ("wow", 0.25),
            ("drive", 0.3),
            ("age", 1.0),
        ],
    },
    Preset {
        name: "Dusty Sampler",
        tags: &["dusty", "sampler", "lofi hip hop", "drums"],
        params: &[
            ("crackle", 0.25),
            ("density", 4.0),
            ("hiss", -62.0),
            ("high_cut", 10_000.0),
            ("wow", 0.05),
            ("flutter", 0.0),
            ("drive", 0.5),
            ("age", 0.2),
        ],
    },
    Preset {
        name: "Subtle Dust",
        tags: &["subtle", "vinyl", "master", "dusty"],
        params: &[
            ("crackle", 0.15),
            ("density", 3.0),
            ("hiss", -70.0),
            ("low_cut", 20.0),
            ("high_cut", 16_000.0),
            ("wow", 0.05),
            ("flutter", 0.0),
            ("drive", 0.1),
            ("age", 0.1),
            ("mix", 0.6),
        ],
    },
    Preset {
        name: "Haunted Ballroom",
        tags: &["old record", "wobble", "eerie", "vinyl"],
        params: &[
            ("crackle", 0.6),
            ("density", 15.0),
            ("hiss", -50.0),
            ("hum", 1.0),
            ("hum_level", -58.0),
            ("low_cut", 150.0),
            ("high_cut", 4000.0),
            ("wow", 0.8),
            ("wow_rate", 0.3),
            ("flutter", 0.3),
            ("age", 0.9),
        ],
    },
];

struct Channel {
    line: DelayLine,
    hp: [Svf; 2],
    lp: [Svf; 2],
    hiss: PinkNoise,
}

/// How long the noise takes to fade in or out when the transport starts or stops, in seconds.
const NOISE_FADE_SECONDS: f32 = 0.05;

pub struct LoFi {
    sr: f32,
    /// The noise's level, 0..1, glided towards `noise_target` (see [`Effect::set_noise_gate`]).
    noise_gain: f32,
    noise_target: f32,
    crackle_amt: f32,
    density: f32,
    hiss: f32,
    hum_hz: f32,
    hum_level: f32,
    low_cut: f32,
    high_cut: f32,
    wow: f32,
    flutter: f32,
    drive: f32,
    age: f32,
    mix: f32,
    ch: [Channel; 2],
    crackle: Crackle,
    wow_lfo: Lfo,
    flutter_src: Drift,
    hum_phase: f32,
}

impl LoFi {
    pub fn new(sample_rate: f32) -> Self {
        let max = (WOW_MS + FLUTTER_MS) * 2.0 * 0.001 + 0.001;
        let channel = |seed| Channel {
            line: DelayLine::with_seconds(max, sample_rate),
            hp: [Svf::default(), Svf::default()],
            lp: [Svf::default(), Svf::default()],
            hiss: PinkNoise::new(seed),
        };
        let mut f = Self {
            sr: sample_rate,
            noise_gain: 1.0,
            noise_target: 1.0,
            crackle_amt: 0.0,
            density: 8.0,
            hiss: 0.0,
            hum_hz: 0.0,
            hum_level: 0.0,
            low_cut: 60.0,
            high_cut: 9000.0,
            wow: 0.0,
            flutter: 0.0,
            drive: 0.0,
            age: 0.0,
            mix: 1.0,
            ch: [channel(11), channel(23)],
            crackle: Crackle::new(37, sample_rate),
            wow_lfo: Lfo::new(LfoShape::Sine),
            flutter_src: Drift::new(51),
            hum_phase: 0.0,
        };
        f.flutter_src.set_rate(9.0, sample_rate);
        for p in INFO.params {
            f.set_param(p.id, p.default);
        }
        f
    }

    fn update_filters(&mut self) {
        for c in &mut self.ch {
            c.hp.iter_mut()
                .for_each(|f| f.set(self.low_cut, BUTTER, self.sr));
            c.lp.iter_mut()
                .for_each(|f| f.set(self.high_cut, BUTTER, self.sr));
        }
    }
}

impl Effect for LoFi {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_noise_gate(&mut self, on: bool) {
        self.noise_target = if on { 1.0 } else { 0.0 };
    }

    fn set_param(&mut self, id: &str, value: f32) {
        let level = |db: f32, min: f32| if db <= min { 0.0 } else { db_to_gain(db) };
        match id {
            "crackle" => self.crackle_amt = value.clamp(0.0, 1.0),
            "density" => self.density = value.clamp(0.5, 100.0),
            "hiss" => self.hiss = level(value.clamp(-90.0, -20.0), -90.0),
            "hum" => self.hum_hz = [0.0, 50.0, 60.0][(value.round().clamp(0.0, 2.0)) as usize],
            "hum_level" => self.hum_level = level(value.clamp(-80.0, -20.0), -80.0),
            "low_cut" => self.low_cut = value.clamp(20.0, 1000.0),
            "high_cut" => self.high_cut = value.clamp(1000.0, 20_000.0),
            "wow" => self.wow = value.clamp(0.0, 1.0),
            "wow_rate" => self.wow_lfo.set_rate(value.clamp(0.1, 4.0), self.sr),
            "flutter" => self.flutter = value.clamp(0.0, 1.0),
            "drive" => self.drive = value.clamp(0.0, 1.0),
            "age" => self.age = value.clamp(0.0, 1.0),
            "mix" => self.mix = value.clamp(0.0, 1.0),
            _ => return,
        }
        self.crackle.set(self.density, 0.3 + 0.7 * self.crackle_amt);
        self.update_filters();
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let k = 1.0 - (-(left.len() as f32) / (NOISE_FADE_SECONDS * self.sr)).exp();
        self.noise_gain += (self.noise_target - self.noise_gain) * k;
        let ms = 0.001 * self.sr;
        let (wow_amp, flut_amp) = (self.wow * WOW_MS * ms, self.flutter * FLUTTER_MS * ms);
        let wobble = wow_amp > 0.0 || flut_amp > 0.0;
        let band = self.low_cut > 20.5 || self.high_cut < 19_999.0;
        let g = 1.0 + 4.0 * self.drive;
        let width = 1.0 - self.age;
        let hum_inc = self.hum_hz / self.sr;
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let dry = [*l, *r];
            // Both channels share one transport, so one wobble.
            let delay = 1.0
                + wow_amp * (1.0 + self.wow_lfo.next())
                + flut_amp * (1.0 + self.flutter_src.next());
            let mut wet = [0.0; 2];
            for (i, c) in self.ch.iter_mut().enumerate() {
                c.line.write(dry[i]);
                let mut x = if wobble {
                    c.line.read_cubic(delay)
                } else {
                    dry[i]
                };
                if band {
                    for (hp, lp) in c.hp.iter_mut().zip(c.lp.iter_mut()) {
                        x = lp.process(hp.process(x).high).low;
                    }
                }
                if self.drive > 0.0 {
                    x = (g * x).tanh() / g * (1.0 + self.drive);
                }
                wet[i] = x + c.hiss.next() * self.hiss * self.noise_gain;
            }
            let mid = 0.5 * (wet[0] + wet[1]);
            let side = 0.5 * (wet[0] - wet[1]) * width;
            let mut noise = self.crackle.next() * self.crackle_amt * self.noise_gain;
            if hum_inc > 0.0 {
                self.hum_phase = (self.hum_phase + hum_inc).fract();
                let p = self.hum_phase * TAU;
                noise += self.hum_level * (0.8 * p.sin() + 0.2 * (3.0 * p).sin());
            }
            *l = dry[0] + (mid + side + noise - dry[0]) * self.mix;
            *r = dry[1] + (mid - side + noise - dry[1]) * self.mix;
        }
    }

    fn reset(&mut self) {
        for c in &mut self.ch {
            c.line.clear();
            c.hp.iter_mut().chain(c.lp.iter_mut()).for_each(Svf::reset);
            c.hiss.reset();
        }
        self.crackle.reset();
        self.flutter_src.reset();
        self.wow_lfo.set_phase(0.0);
        self.hum_phase = 0.0;
    }

    fn presets(&self) -> &'static [Preset] {
        PRESETS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    fn rms_db(fx: &mut LoFi, freq: f32) -> f32 {
        let n = 24_000;
        let x: Vec<f32> = (0..n)
            .map(|i| 0.5 * (TAU * freq * i as f32 / SR).sin())
            .collect();
        let (mut l, mut r) = (x.clone(), x.clone());
        fx.reset();
        fx.process(&mut l, &mut r);
        assert!(l
            .iter()
            .chain(r.iter())
            .all(|v| v.is_finite() && v.abs() < 2.0));
        let e = |v: &[f32]| v[n / 2..].iter().map(|s| s * s).sum::<f32>();
        10.0 * (e(&l) / e(&x)).log10()
    }

    #[test]
    fn band_limits_stays_bounded_and_mix_zero_is_dry() {
        let mut fx = LoFi::new(SR);
        for (id, v) in [
            ("crackle", 0.0),
            ("hiss", -90.0),
            ("wow", 0.0),
            ("flutter", 0.0),
        ] {
            fx.set_param(id, v);
        }
        fx.set_param("drive", 0.0);
        fx.set_param("age", 0.0);
        fx.set_param("low_cut", 400.0);
        fx.set_param("high_cut", 3000.0);
        assert!(rms_db(&mut fx, 1200.0).abs() < 1.5);
        assert!(rms_db(&mut fx, 12_000.0) < -30.0);
        assert!(rms_db(&mut fx, 50.0) < -30.0);

        // Everything up: bounded and finite (checked inside rms_db).
        for p in INFO.params {
            fx.set_param(p.id, p.max);
        }
        rms_db(&mut fx, 440.0);

        fx.set_param("mix", 0.0);
        let x: Vec<f32> = (0..4800).map(|i| (i as f32 * 0.01).sin()).collect();
        let (mut l, mut r) = (x.clone(), x.clone());
        fx.process(&mut l, &mut r);
        assert_eq!(l, x);
        assert_eq!(r, x);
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
