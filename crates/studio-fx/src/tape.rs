//! Tape machine: the mix-bus and master "glue". Drive into pre-emphasised, oversampled
//! saturation with a little hysteresis-like memory, de-emphasis, the speed-dependent head
//! bump and high-frequency loss, wow and flutter, and playback hiss.

use studio_device::{db_to_gain, DeviceInfo, DeviceRole, Effect, ParamInfo, Preset, Unit};
use studio_dsp::biquad::{Biquad, Shape};
use studio_dsp::oversample::Oversampler;
use studio_dsp::saturate::tube;
use studio_dsp::{DelayLine, Drift, Lfo, LfoShape, OnePole, PinkNoise, Smoother};

const SPEEDS: &[&str] = &["7.5 ips", "15 ips", "30 ips"];
/// Head bump centre, and the frequency the HF loss reaches at full amount, per speed.
const BUMP_HZ: [f32; 3] = [60.0, 85.0, 115.0];
const HF_HZ: [f32; 3] = [6000.0, 10_000.0, 15_000.0];
const EMPHASIS_HZ: f32 = 3000.0;
const EMPHASIS_DB: f32 = 6.0;
const WOW_MS: f32 = 2.0;
const FLUTTER_MS: f32 = 0.15;
/// The dry path's delay buffer: longer than the 2x oversampler's latency plus the longest mean
/// wow and flutter delay (about 105 samples at 48 kHz, 210 at 96 kHz).
const DRY_LEN: usize = 512;

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "fx.tape",
    name: "Tape",
    role: DeviceRole::Effect,
    category: "Saturation",
    description: "Tape machine colour: warm saturation, head bump, soft highs, wow, flutter and hiss. Glue for buses and masters.",
    params: &[
        ParamInfo::choice("speed", "Speed", SPEEDS, 1).group("Machine"),
        ParamInfo::new("drive", "Drive", 0.0, 24.0, 6.0, Unit::Db).group("Machine"),
        ParamInfo::new("bias", "Bias", 0.0, 1.0, 0.5, Unit::Normal).group("Machine"),
        ParamInfo::new("saturation", "Saturation", 0.0, 1.0, 0.7, Unit::Normal).group("Machine"),
        ParamInfo::new("bump", "Head Bump", 0.0, 1.0, 0.5, Unit::Normal).group("Tone"),
        ParamInfo::new("hf_loss", "HF Loss", 0.0, 1.0, 0.4, Unit::Normal).group("Tone"),
        ParamInfo::new("wow", "Wow", 0.0, 1.0, 0.1, Unit::Normal).group("Transport"),
        ParamInfo::new("flutter", "Flutter", 0.0, 1.0, 0.1, Unit::Normal).group("Transport"),
        ParamInfo::new("hiss", "Hiss", -90.0, -30.0, -75.0, Unit::Db).group("Transport"),
        ParamInfo::new("output", "Output", -12.0, 12.0, 0.0, Unit::Db).group("Output"),
        ParamInfo::new("mix", "Mix", 0.0, 1.0, 1.0, Unit::Normal).group("Output"),
    ],
};

static PRESETS: &[Preset] = &[
    Preset {
        name: "Master Glue",
        tags: &["master", "glue", "subtle"],
        params: &[
            ("speed", 2.0),
            ("drive", 4.0),
            ("bias", 0.6),
            ("saturation", 0.5),
            ("bump", 0.3),
            ("hf_loss", 0.2),
            ("wow", 0.03),
            ("flutter", 0.03),
            ("hiss", -90.0),
        ],
    },
    Preset {
        name: "Warm Bus",
        tags: &["bus", "warm", "glue"],
        params: &[
            ("speed", 1.0),
            ("drive", 8.0),
            ("saturation", 0.8),
            ("bump", 0.6),
            ("hf_loss", 0.4),
            ("wow", 0.05),
            ("flutter", 0.05),
        ],
    },
    Preset {
        name: "Drum Smash Tape",
        tags: &["drums", "bus", "warm", "saturation"],
        params: &[
            ("speed", 1.0),
            ("drive", 16.0),
            ("bias", 0.3),
            ("saturation", 1.0),
            ("bump", 0.7),
            ("hf_loss", 0.35),
            ("wow", 0.0),
            ("flutter", 0.05),
        ],
    },
    Preset {
        name: "Cassette Deck",
        tags: &["cassette", "lofi", "warm", "wobble"],
        params: &[
            ("speed", 0.0),
            ("drive", 10.0),
            ("bias", 0.35),
            ("bump", 0.5),
            ("hf_loss", 0.8),
            ("wow", 0.45),
            ("flutter", 0.4),
            ("hiss", -50.0),
        ],
    },
    Preset {
        name: "Worn Lo-Fi Tape",
        tags: &["lofi", "cassette", "wobble", "dusty"],
        params: &[
            ("speed", 0.0),
            ("drive", 14.0),
            ("bias", 0.2),
            ("bump", 0.4),
            ("hf_loss", 1.0),
            ("wow", 0.8),
            ("flutter", 0.7),
            ("hiss", -42.0),
        ],
    },
    Preset {
        name: "Subtle 30 ips",
        tags: &["subtle", "master", "transparent"],
        params: &[
            ("speed", 2.0),
            ("drive", 2.0),
            ("bias", 0.7),
            ("saturation", 0.4),
            ("bump", 0.2),
            ("hf_loss", 0.1),
            ("wow", 0.0),
            ("flutter", 0.02),
            ("hiss", -90.0),
        ],
    },
    Preset {
        name: "Hot 15 ips",
        tags: &["warm", "bus", "saturation", "vocal"],
        params: &[
            ("speed", 1.0),
            ("drive", 18.0),
            ("bias", 0.5),
            ("saturation", 0.9),
            ("bump", 0.5),
            ("hf_loss", 0.5),
            ("output", -3.0),
        ],
    },
    Preset {
        name: "Parallel Tape Crush",
        tags: &["drums", "parallel", "saturation"],
        params: &[
            ("speed", 0.0),
            ("drive", 24.0),
            ("bias", 0.1),
            ("saturation", 1.0),
            ("bump", 0.8),
            ("hf_loss", 0.6),
            ("mix", 0.4),
        ],
    },
];

struct Channel {
    os: Oversampler,
    pre: Biquad,
    de: Biquad,
    bump: Biquad,
    bump_cut: Biquad,
    hf: Biquad,
    dc: OnePole,
    line: DelayLine,
    hiss: PinkNoise,
    hiss_tone: OnePole,
    /// Last saturator output, the "memory" fed back into the next sample.
    mem: f32,
    dry: [f32; DRY_LEN],
    pos: usize,
}

impl Channel {
    fn reset(&mut self) {
        self.os.reset();
        for b in [
            &mut self.pre,
            &mut self.de,
            &mut self.bump,
            &mut self.bump_cut,
            &mut self.hf,
        ] {
            b.reset();
        }
        self.dc.reset();
        self.line.clear();
        self.hiss.reset();
        self.hiss_tone.reset();
        self.mem = 0.0;
        self.dry = [0.0; DRY_LEN];
    }
}

/// How long the noise takes to fade in or out when the transport starts or stops, in seconds.
const NOISE_FADE_SECONDS: f32 = 0.05;

pub struct Tape {
    sr: f32,
    speed: usize,
    drive: f32,
    bias: f32,
    saturation: f32,
    bump: f32,
    hf_loss: f32,
    wow: f32,
    flutter: f32,
    hiss: f32,
    /// Linear output gain, smoothed per sample so automating it does not step per block.
    output: Smoother,
    mix: f32,
    /// Scales the hiss source to unit RMS.
    hiss_norm: f32,
    /// The noise's level, 0..1, glided towards `noise_target` (see [`Effect::set_noise_gate`]).
    noise_gain: f32,
    noise_target: f32,
    ch: [Channel; 2],
    wow_lfo: Lfo,
    wow_drift: Drift,
    flutter_src: Drift,
}

impl Tape {
    pub fn new(sample_rate: f32) -> Self {
        let channel = |seed| Channel {
            os: Oversampler::new(2),
            pre: Biquad::new(),
            de: Biquad::new(),
            bump: Biquad::new(),
            bump_cut: Biquad::new(),
            hf: Biquad::new(),
            dc: OnePole::new(10.0, sample_rate),
            line: DelayLine::with_seconds((WOW_MS + FLUTTER_MS) * 2.2 * 0.001, sample_rate),
            hiss: PinkNoise::new(seed),
            hiss_tone: OnePole::new(12_000.0, sample_rate),
            mem: 0.0,
            dry: [0.0; DRY_LEN],
            pos: 0,
        };
        let mut t = Self {
            sr: sample_rate,
            speed: 1,
            drive: 1.0,
            bias: 0.5,
            saturation: 0.7,
            bump: 0.5,
            hf_loss: 0.4,
            wow: 0.0,
            flutter: 0.0,
            hiss: 0.0,
            output: Smoother::new(1.0, 10.0, sample_rate),
            mix: 1.0,
            hiss_norm: 1.0,
            noise_gain: 1.0,
            noise_target: 1.0,
            ch: [channel(101), channel(202)],
            wow_lfo: Lfo::new(LfoShape::Sine),
            wow_drift: Drift::new(303),
            flutter_src: Drift::new(404),
        };
        // Measure the hiss source once so the level param is its RMS in dBFS.
        let c = &mut t.ch[0];
        let n = 48_000;
        let e: f32 = (0..n)
            .map(|_| c.hiss_tone.lowpass(c.hiss.next()).powi(2))
            .sum();
        t.hiss_norm = 1.0 / (e / n as f32).sqrt().max(1e-6);
        t.flutter_src.set_rate(8.0, sample_rate);
        t.wow_drift.set_rate(0.7, sample_rate);
        for p in INFO.params {
            t.set_param(p.id, p.default);
        }
        t.reset();
        t
    }

    fn update(&mut self) {
        let sr = self.sr;
        let bump_hz = BUMP_HZ[self.speed];
        let hf_hz = 22_000f32.min(sr * 0.45);
        let hf_hz = hf_hz * (HF_HZ[self.speed] / hf_hz).powf(self.hf_loss);
        for c in &mut self.ch {
            c.pre
                .set(Shape::HighShelf, EMPHASIS_HZ, 0.7, EMPHASIS_DB, sr);
            c.de.set(Shape::HighShelf, EMPHASIS_HZ, 0.7, -EMPHASIS_DB, sr);
            c.bump.set(Shape::Peak, bump_hz, 1.0, self.bump * 5.0, sr);
            // The dip below the bump that real repro heads have.
            c.bump_cut.set(
                Shape::HighPass,
                bump_hz * 0.3,
                0.6 + 0.3 * self.bump,
                0.0,
                sr,
            );
            c.hf.set(Shape::LowPass, hf_hz, 0.7, 0.0, sr);
        }
    }

    /// Tape-ish saturation of one (oversampled) sample with a little memory.
    #[inline]
    /// The mean read delay wow and flutter add, in samples: 0 while both are off.
    fn wobble_mean(&self) -> f32 {
        let ms = 0.001 * self.sr;
        let (wow, flutter) = (self.wow * WOW_MS * ms, self.flutter * FLUTTER_MS * ms);
        if wow > 0.0 || flutter > 0.0 {
            1.0 + wow + flutter
        } else {
            0.0
        }
    }

    fn saturate(bias: f32, amount: f32, mem: &mut f32, x: f32) -> f32 {
        // Low bias: grittier, more asymmetric, more memory (a lazier magnetic response).
        let asym = 0.25 * (1.0 - bias);
        let lag = 0.12 * (1.0 - bias);
        let u = x * (1.2 - 0.4 * bias) + lag * *mem;
        let y = tube(u, asym) * 1.3;
        *mem = y;
        x + (y - x) * amount
    }
}

impl Effect for Tape {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_noise_gate(&mut self, on: bool) {
        self.noise_target = if on { 1.0 } else { 0.0 };
    }

    fn set_param(&mut self, id: &str, value: f32) {
        match id {
            "speed" => self.speed = (value.round().max(0.0) as usize).min(2),
            "drive" => self.drive = db_to_gain(value.clamp(0.0, 24.0)),
            "bias" => self.bias = value.clamp(0.0, 1.0),
            "saturation" => self.saturation = value.clamp(0.0, 1.0),
            "bump" => self.bump = value.clamp(0.0, 1.0),
            "hf_loss" => self.hf_loss = value.clamp(0.0, 1.0),
            "wow" => self.wow = value.clamp(0.0, 1.0),
            "flutter" => self.flutter = value.clamp(0.0, 1.0),
            "hiss" => {
                let db = value.clamp(-90.0, -30.0);
                self.hiss = if db <= -90.0 { 0.0 } else { db_to_gain(db) };
            }
            "output" => self.output.target = db_to_gain(value.clamp(-12.0, 12.0)),
            "mix" => self.mix = value.clamp(0.0, 1.0),
            _ => return,
        }
        // Wow speeds up a little with the transport.
        self.wow_lfo.set_rate([0.5, 0.8, 1.1][self.speed], self.sr);
        self.update();
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let k = 1.0 - (-(left.len() as f32) / (NOISE_FADE_SECONDS * self.sr)).exp();
        self.noise_gain += (self.noise_target - self.noise_gain) * k;
        let ms = 0.001 * self.sr;
        let wow_amp = self.wow * WOW_MS * ms;
        let flut_amp = self.flutter * FLUTTER_MS * ms;
        let wobble = wow_amp > 0.0 || flut_amp > 0.0;
        let (bias, amount) = (self.bias, self.saturation);
        // Drive into the tape, and take most of it back out after so the sweep stays usable.
        let (drive, take_back) = (self.drive, 1.0 / self.drive.sqrt());
        let hiss = self.hiss * self.hiss_norm * self.noise_gain;
        // The dry path lines up with the wet one, wow and flutter's mean delay included.
        let lat = self.latency().min(DRY_LEN - 1);
        let mix = self.mix;
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let delay = if wobble {
                // Wow is a slow, slightly irregular sine; flutter a faster random wobble.
                let w = 0.8 * self.wow_lfo.next() + 0.2 * self.wow_drift.next();
                1.0 + wow_amp * (1.0 + w) + flut_amp * (1.0 + self.flutter_src.next())
            } else {
                0.0
            };
            let makeup = self.output.next() * take_back;
            for (c, s) in self.ch.iter_mut().zip([&mut *l, &mut *r]) {
                let dry = *s;
                c.dry[c.pos] = dry;
                let delayed = c.dry[(c.pos + DRY_LEN - lat) % DRY_LEN];
                c.pos = (c.pos + 1) % DRY_LEN;

                let x = c.pre.process(dry * drive);
                let mem = &mut c.mem;
                let mut y = c.os.process(x, |v| Self::saturate(bias, amount, mem, v));
                y = c.dc.highpass(c.de.process(y));
                y = c.hf.process(c.bump.process(c.bump_cut.process(y)));
                c.line.write(y);
                if wobble {
                    y = c.line.read_cubic(delay);
                }
                y = y * makeup + c.hiss_tone.lowpass(c.hiss.next()) * hiss;
                *s = delayed + (y - delayed) * mix;
            }
        }
    }

    fn reset(&mut self) {
        self.ch.iter_mut().for_each(Channel::reset);
        self.wow_lfo.set_phase(0.0);
        self.wow_drift.reset();
        self.flutter_src.reset();
        self.output.snap();
    }

    fn latency(&self) -> usize {
        // Wow and flutter read the tape behind the write head: on average by the wobble's
        // centre, which delay compensation should make up for like the oversampler's delay.
        self.ch[0].os.latency() + self.wobble_mean().round() as usize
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

    /// The loudest of `secs` seconds of silence in, blocks of 256 frames, as the live path runs.
    fn silent_peak(t: &mut Tape, secs: f32) -> f32 {
        let mut peak = 0f32;
        for _ in 0..(secs * SR / 256.0) as usize {
            let (mut l, mut r) = (vec![0f32; 256], vec![0f32; 256]);
            t.process(&mut l, &mut r);
            peak = l.iter().fold(peak, |m, x| m.max(x.abs()));
        }
        peak
    }

    #[test]
    fn the_hiss_fades_out_while_gated_and_comes_back() {
        let mut t = Tape::new(SR);
        t.set_param("hiss", -40.0);
        assert!(silent_peak(&mut t, 0.5) > 1e-3, "the hiss is there");
        t.set_noise_gate(false);
        silent_peak(&mut t, 0.5);
        assert!(silent_peak(&mut t, 0.2) < 1e-4, "gated: silent");
        t.set_noise_gate(true);
        assert!(silent_peak(&mut t, 0.5) > 1e-3, "back when the gate opens");
    }

    fn sine(freq: f32, amp: f32, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| amp * (TAU * freq * i as f32 / SR).sin())
            .collect()
    }

    fn run(t: &mut Tape, x: &[f32]) -> Vec<f32> {
        let (mut l, mut r) = (x.to_vec(), x.to_vec());
        t.reset();
        t.process(&mut l, &mut r);
        assert!(l
            .iter()
            .chain(r.iter())
            .all(|v| v.is_finite() && v.abs() < 4.0));
        l
    }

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

    /// Spread of the periods between rising zero crossings, in samples.
    fn period_spread(v: &[f32]) -> f32 {
        let mut last = None;
        let (mut lo, mut hi) = (f32::MAX, 0f32);
        for i in 4800..v.len() {
            if v[i - 1] < 0.0 && v[i] >= 0.0 {
                // Sub-sample crossing position.
                let t = i as f32 - v[i] / (v[i] - v[i - 1]);
                if let Some(p) = last {
                    let d: f32 = t - p;
                    lo = lo.min(d);
                    hi = hi.max(d);
                }
                last = Some(t);
            }
        }
        hi - lo
    }

    #[test]
    fn saturates_wobbles_only_when_asked_and_hisses_at_level() {
        let mut t = Tape::new(SR);
        t.set_param("hiss", -90.0);
        t.set_param("wow", 0.0);
        t.set_param("flutter", 0.0);
        let x = sine(200.0, 0.3, 19_200);
        let mut third = Vec::new();
        for db in [0.0, 12.0, 24.0] {
            t.set_param("drive", db);
            let y = run(&mut t, &x);
            third.push(bin(&y, 600.0) / bin(&y, 200.0));
        }
        assert!(third[0] < third[1] && third[1] < third[2], "{third:?}");

        // Max everything: finite and bounded (checked in run).
        for p in INFO.params {
            t.set_param(p.id, p.max);
        }
        run(&mut t, &sine(100.0, 1.0, 9600));

        let mut t = Tape::new(SR);
        t.set_param("hiss", -90.0);
        t.set_param("wow", 0.0);
        t.set_param("flutter", 0.0);
        let x = sine(1000.0, 0.3, 24_000);
        let still = period_spread(&run(&mut t, &x));
        t.set_param("wow", 1.0);
        t.set_param("flutter", 1.0);
        let wobbly = period_spread(&run(&mut t, &x));
        assert!(still < 0.05, "{still}");
        assert!(wobbly > 10.0 * still.max(0.01), "{wobbly}");

        let mut t = Tape::new(SR);
        t.set_param("hiss", -40.0);
        let y = run(&mut t, &vec![0.0; 48_000]);
        let rms = (y.iter().map(|v| v * v).sum::<f32>() / y.len() as f32).sqrt();
        let db = 20.0 * rms.log10();
        assert!((db + 40.0).abs() < 2.0, "{db}");
        // The 2x oversampler, plus the default wow and flutter's mean read delay.
        assert_eq!(t.latency(), 16 + 11);
        t.set_param("wow", 0.0);
        t.set_param("flutter", 0.0);
        assert_eq!(t.latency(), 16);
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
