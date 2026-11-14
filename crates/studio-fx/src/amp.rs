//! Amp: a guitar and bass amplifier with a speaker cabinet. Input low cut and bright cap, two
//! or three cascaded asymmetric tube-ish preamp stages with coupling-cap and Miller-style
//! filtering between them, a bass/mid/treble tone stack, presence and resonance, a power amp
//! that saturates softly and sags under load, then a cabinet simulation. The nonlinear part
//! runs oversampled; the preamp and power amp are level-compensated so the gain knob changes
//! the character more than the loudness.

use studio_device::{db_to_gain, DeviceInfo, DeviceRole, Effect, ParamInfo, Preset, Unit};
use studio_dsp::biquad::Biquad;
use studio_dsp::cabinet::{CabModel, Cabinet};
use studio_dsp::follower::{Detect, EnvelopeFollower};
use studio_dsp::oversample::Oversampler;
use studio_dsp::saturate::{tanh_fast, tube};
use studio_dsp::{OnePole, Smoother};

const MODELS: &[&str] = &["Clean", "Crunch", "Lead", "Bass", "Bass Drive"];
const OVERSAMPLING: &[&str] = &["1x", "2x", "4x"];
/// Typical input level (-12 dBFS) the level compensation is computed for.
const TYPICAL: f32 = 0.25;
/// Butterworth Q for the shelves and the input low cut.
const Q: f32 = std::f32::consts::FRAC_1_SQRT_2;

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "fx.amp",
    name: "Amp",
    role: DeviceRole::Effect,
    category: "Distortion",
    description: "Guitar and bass amplifier: clean, crunch, high-gain lead and tube bass models with a tone stack, presence, power-amp sag and speaker cabinet simulation, oversampled.",
    params: &[
        ParamInfo::choice("model", "Model", MODELS, 1).group("Amp"),
        ParamInfo::new("gain", "Gain", 0.0, 10.0, 5.0, Unit::Generic).group("Amp"),
        ParamInfo::new("bass", "Bass", 0.0, 10.0, 5.0, Unit::Generic).group("Tone"),
        ParamInfo::new("mid", "Mid", 0.0, 10.0, 5.0, Unit::Generic).group("Tone"),
        ParamInfo::new("treble", "Treble", 0.0, 10.0, 5.0, Unit::Generic).group("Tone"),
        ParamInfo::new("presence", "Presence", 0.0, 10.0, 5.0, Unit::Generic).group("Power"),
        ParamInfo::new("resonance", "Resonance", 0.0, 10.0, 5.0, Unit::Generic).group("Power"),
        ParamInfo::new("master", "Master", 0.0, 10.0, 5.0, Unit::Generic).group("Power"),
        ParamInfo::new("sag", "Sag", 0.0, 1.0, 0.3, Unit::Normal).group("Power"),
        ParamInfo::choice("cab", "Cabinet", &CabModel::LABELS, 2).group("Cabinet"),
        ParamInfo::new("mic", "Mic Brightness", 0.0, 1.0, 0.5, Unit::Normal).group("Cabinet"),
        ParamInfo::new("output", "Output", -24.0, 12.0, 0.0, Unit::Db).group("Output"),
        ParamInfo::choice("oversampling", "Oversampling", OVERSAMPLING, 1).group("Output"),
    ],
};

static PRESETS: &[Preset] = &[
    Preset {
        name: "Clean Funk",
        tags: &["guitar", "clean", "funk", "bright"],
        params: &[
            ("model", 0.0),
            ("gain", 2.5),
            ("bass", 4.0),
            ("mid", 4.0),
            ("treble", 7.0),
            ("presence", 6.0),
            ("master", 3.0),
            ("sag", 0.1),
            ("cab", 1.0),
            ("mic", 0.7),
        ],
    },
    Preset {
        name: "Blues Crunch",
        tags: &["guitar", "crunch", "blues", "warm"],
        params: &[
            ("model", 1.0),
            ("gain", 4.5),
            ("bass", 5.0),
            ("mid", 6.5),
            ("treble", 5.0),
            ("master", 6.5),
            ("sag", 0.6),
            ("cab", 0.0),
            ("mic", 0.4),
        ],
    },
    Preset {
        name: "Classic Rock",
        tags: &["guitar", "crunch", "rock", "70s"],
        params: &[
            ("model", 1.0),
            ("gain", 7.0),
            ("bass", 5.0),
            ("mid", 7.0),
            ("treble", 6.0),
            ("presence", 6.0),
            ("master", 6.0),
            ("sag", 0.4),
            ("cab", 2.0),
        ],
    },
    Preset {
        name: "Metal Rhythm",
        tags: &["guitar", "metal", "high gain", "tight", "aggressive"],
        params: &[
            ("model", 2.0),
            ("gain", 7.5),
            ("bass", 6.0),
            ("mid", 3.0),
            ("treble", 6.5),
            ("presence", 6.5),
            ("resonance", 7.0),
            ("master", 4.0),
            ("sag", 0.1),
            ("cab", 2.0),
            ("mic", 0.55),
            ("oversampling", 2.0),
        ],
    },
    Preset {
        name: "Singing Lead",
        tags: &["guitar", "lead", "high gain", "sustain", "solo"],
        params: &[
            ("model", 2.0),
            ("gain", 9.0),
            ("bass", 4.5),
            ("mid", 7.0),
            ("treble", 5.0),
            ("presence", 4.5),
            ("master", 6.0),
            ("sag", 0.5),
            ("cab", 1.0),
            ("mic", 0.4),
            ("oversampling", 2.0),
        ],
    },
    Preset {
        name: "Bass DI Warmth",
        tags: &["bass", "warm", "clean", "di", "tube"],
        params: &[
            ("model", 3.0),
            ("gain", 3.0),
            ("bass", 6.0),
            ("mid", 5.0),
            ("treble", 4.0),
            ("master", 4.0),
            ("sag", 0.3),
            ("cab", 5.0),
        ],
    },
    Preset {
        name: "Bass Fridge",
        tags: &["bass", "rock", "punchy", "vintage"],
        params: &[
            ("model", 3.0),
            ("gain", 5.5),
            ("bass", 6.5),
            ("mid", 6.0),
            ("treble", 5.0),
            ("master", 7.0),
            ("sag", 0.5),
            ("cab", 4.0),
        ],
    },
    Preset {
        name: "Bass Growl",
        tags: &["bass", "growl", "distortion", "aggressive"],
        params: &[
            ("model", 4.0),
            ("gain", 6.5),
            ("bass", 6.0),
            ("mid", 7.0),
            ("treble", 6.0),
            ("presence", 6.0),
            ("master", 5.0),
            ("sag", 0.2),
            ("cab", 4.0),
            ("mic", 0.6),
        ],
    },
    Preset {
        name: "Lo-Fi Radio",
        tags: &["lo-fi", "radio", "telephone", "vocal", "creative"],
        params: &[
            ("model", 1.0),
            ("gain", 5.0),
            ("bass", 0.0),
            ("mid", 10.0),
            ("treble", 3.0),
            ("presence", 2.0),
            ("resonance", 0.0),
            ("master", 7.0),
            ("sag", 0.8),
            ("cab", 0.0),
            ("mic", 0.0),
        ],
    },
];

/// Fixed voicing of one amp model.
struct Voicing {
    /// Preamp stages actually used (2 or 3).
    stages: usize,
    /// Total preamp gain in dB at gain 0 and at gain 10.
    gain_db: (f32, f32),
    /// Share of the total gain each stage gets.
    split: [f32; 3],
    /// Tube bias per stage (asymmetry: even harmonics); alternates sign stage to stage
    /// like the inverting stages of a real preamp.
    bias: [f32; 3],
    /// Coupling-cap high-pass and Miller-cap low-pass after each stage, Hz.
    hp: [f32; 3],
    lp: [f32; 3],
    input_hp: f32,
    /// Bright cap: high shelf before the preamp (freq, dB at gain 0; fades with gain).
    bright: (f32, f32),
    /// Tone stack: bass shelf, mid peak (freq, Q, built-in dB), treble shelf.
    bass_f: f32,
    mid: (f32, f32, f32),
    treble_f: f32,
    /// Resonance (power-amp low bump) frequency.
    res_f: f32,
    /// Power-amp drive in dB at master 0 and 10.
    power_db: (f32, f32),
}

static VOICINGS: [Voicing; 5] = [
    // Clean: American clean, lots of headroom, scooped mids, sparkly bright cap.
    Voicing {
        stages: 2,
        gain_db: (0.0, 30.0),
        split: [0.5, 0.5, 0.0],
        bias: [0.05, 0.08, 0.0],
        hp: [60.0, 30.0, 20.0],
        lp: [12_000.0, 9_000.0, 9_000.0],
        input_hp: 40.0,
        bright: (2_500.0, 6.0),
        bass_f: 120.0,
        mid: (500.0, 0.8, -4.0),
        treble_f: 2_500.0,
        res_f: 100.0,
        power_db: (0.0, 15.0),
    },
    // Crunch: British, three stages, mid-forward.
    Voicing {
        stages: 3,
        gain_db: (6.0, 44.0),
        split: [0.3, 0.35, 0.35],
        bias: [0.1, 0.15, 0.2],
        hp: [120.0, 60.0, 40.0],
        lp: [10_000.0, 7_000.0, 6_000.0],
        input_hp: 60.0,
        bright: (1_500.0, 3.0),
        bass_f: 100.0,
        mid: (700.0, 0.7, -1.0),
        treble_f: 3_000.0,
        res_f: 95.0,
        power_db: (3.0, 20.0),
    },
    // Lead: high gain, tightened low end before the stages, darker interstage filtering.
    Voicing {
        stages: 3,
        gain_db: (18.0, 64.0),
        split: [0.3, 0.35, 0.35],
        bias: [0.2, 0.25, 0.3],
        hp: [300.0, 120.0, 60.0],
        lp: [8_000.0, 6_500.0, 5_500.0],
        input_hp: 80.0,
        bright: (2_000.0, 2.0),
        bass_f: 90.0,
        mid: (650.0, 0.9, -3.0),
        treble_f: 3_500.0,
        res_f: 85.0,
        power_db: (3.0, 18.0),
    },
    // Bass: tube bass head, full lows, big headroom.
    Voicing {
        stages: 2,
        gain_db: (0.0, 30.0),
        split: [0.5, 0.5, 0.0],
        bias: [0.08, 0.12, 0.0],
        hp: [25.0, 20.0, 20.0],
        lp: [9_000.0, 7_000.0, 7_000.0],
        input_hp: 25.0,
        bright: (3_000.0, 2.0),
        bass_f: 60.0,
        mid: (800.0, 0.7, 0.0),
        treble_f: 2_500.0,
        res_f: 60.0,
        power_db: (0.0, 15.0),
    },
    // Bass Drive: overdriven bass preamp, mid-pushed growl.
    Voicing {
        stages: 3,
        gain_db: (10.0, 46.0),
        split: [0.3, 0.35, 0.35],
        bias: [0.15, 0.2, 0.25],
        hp: [30.0, 80.0, 40.0],
        lp: [7_000.0, 5_000.0, 4_500.0],
        input_hp: 30.0,
        bright: (2_000.0, 2.0),
        bass_f: 70.0,
        mid: (600.0, 0.8, 1.0),
        treble_f: 2_500.0,
        res_f: 65.0,
        power_db: (3.0, 18.0),
    },
];

/// Everything that runs at the oversampled rate, so it can be borrowed by the shaper closure
/// apart from the oversampler itself.
struct Core {
    hp: [OnePole; 3],
    lp: [OnePole; 3],
    bass: Biquad,
    mid: Biquad,
    treble: Biquad,
    presence: Biquad,
    resonance: Biquad,
    sag: EnvelopeFollower,
}

impl Core {
    fn reset(&mut self) {
        self.hp.iter_mut().for_each(OnePole::reset);
        self.lp.iter_mut().for_each(OnePole::reset);
        for b in [
            &mut self.bass,
            &mut self.mid,
            &mut self.treble,
            &mut self.presence,
            &mut self.resonance,
        ] {
            b.reset();
        }
        self.sag.reset();
    }
}

/// Per-sample settings the oversampled chain reads.
#[derive(Clone, Copy)]
struct Run {
    stages: usize,
    g: [f32; 3],
    bias: [f32; 3],
    pre_comp: f32,
    power: f32,
    power_comp: f32,
    sag: f32,
}

#[inline]
fn chain(core: &mut Core, r: &Run, x: f32) -> f32 {
    let mut v = x;
    for i in 0..r.stages {
        v = tube(v * r.g[i], r.bias[i]);
        v = core.hp[i].highpass(v);
        v = core.lp[i].lowpass(v);
    }
    v *= r.pre_comp;
    v = core.treble.process(core.mid.process(core.bass.process(v)));
    v = core.resonance.process(core.presence.process(v));
    let drive = v * r.power;
    // Supply sag: a loud envelope pulls the power stage's gain down, then it recovers.
    let env = core.sag.process(drive);
    let sag_gain = 1.0 / (1.0 + 1.5 * r.sag * env);
    let d = drive * sag_gain;
    (tanh_fast(d + 0.05) - tanh_fast(0.05)) * r.power_comp
}

struct Channel {
    os: Oversampler,
    input_hp: Biquad,
    bright: Biquad,
    core: Core,
    cab: Cabinet,
    dc: OnePole,
}

impl Channel {
    fn new(sr: f32) -> Self {
        Self {
            os: Oversampler::new(2),
            input_hp: Biquad::new(),
            bright: Biquad::new(),
            core: Core {
                hp: Default::default(),
                lp: Default::default(),
                bass: Biquad::new(),
                mid: Biquad::new(),
                treble: Biquad::new(),
                presence: Biquad::new(),
                resonance: Biquad::new(),
                sag: EnvelopeFollower::new(5.0, 150.0, Detect::Peak, sr),
            },
            cab: Cabinet::new(CabModel::Closed4x12, sr),
            dc: OnePole::new(10.0, sr),
        }
    }

    fn reset(&mut self) {
        self.os.reset();
        self.input_hp.reset();
        self.bright.reset();
        self.core.reset();
        self.cab.reset();
        self.dc.reset();
    }
}

pub struct Amp {
    sr: f32,
    model: usize,
    gain: f32,
    bass: f32,
    mid: f32,
    treble: f32,
    presence: f32,
    resonance: f32,
    master: f32,
    sag: f32,
    cab: CabModel,
    mic: f32,
    /// Linear output gain, smoothed per sample so automating it does not step per block.
    output: Smoother,
    run: Run,
    ch: [Channel; 2],
}

impl Amp {
    pub fn new(sample_rate: f32) -> Self {
        let mut a = Self {
            sr: sample_rate,
            model: 1,
            gain: 5.0,
            bass: 5.0,
            mid: 5.0,
            treble: 5.0,
            presence: 5.0,
            resonance: 5.0,
            master: 5.0,
            sag: 0.3,
            cab: CabModel::Closed4x12,
            mic: 0.5,
            output: Smoother::new(1.0, 10.0, sample_rate),
            run: Run {
                stages: 2,
                g: [1.0; 3],
                bias: [0.0; 3],
                pre_comp: 1.0,
                power: 1.0,
                power_comp: 1.0,
                sag: 0.0,
            },
            ch: [Channel::new(sample_rate), Channel::new(sample_rate)],
        };
        a.update();
        a.output.snap();
        a
    }

    fn update(&mut self) {
        let v = &VOICINGS[self.model];
        let sr = self.sr;
        let osr = sr * self.ch[0].os.factor() as f32;
        let gain_n = self.gain / 10.0;
        let total_db = v.gain_db.0 + (v.gain_db.1 - v.gain_db.0) * gain_n;

        // Level compensation: follow a typical signal level through the stages.
        let mut level = TYPICAL;
        let mut run = self.run;
        run.stages = v.stages;
        for i in 0..3 {
            run.g[i] = db_to_gain(total_db * v.split[i]);
            run.bias[i] = if i % 2 == 0 { v.bias[i] } else { -v.bias[i] };
            if i < v.stages {
                level = tanh_fast(level * run.g[i]).abs();
            }
        }
        run.pre_comp = TYPICAL / level.max(1e-3);
        let power_db = v.power_db.0 + (v.power_db.1 - v.power_db.0) * self.master / 10.0;
        run.power = db_to_gain(power_db);
        run.power_comp = TYPICAL / tanh_fast(TYPICAL * run.power).max(1e-3);
        run.sag = self.sag;
        self.run = run;

        let knob_db = |k: f32, range: f32| (k - 5.0) / 5.0 * range;
        for c in &mut self.ch {
            c.input_hp.set_highpass(v.input_hp, Q, sr);
            // The bright cap matters most at low gain, as on the real circuit.
            c.bright
                .set_high_shelf(v.bright.0, Q, v.bright.1 * (1.0 - 0.7 * gain_n), sr);
            let k = &mut c.core;
            for i in 0..3 {
                k.hp[i].set(v.hp[i], osr);
                k.lp[i].set(v.lp[i], osr);
            }
            k.bass
                .set_low_shelf(v.bass_f, Q, knob_db(self.bass, 12.0), osr);
            k.mid
                .set_peak(v.mid.0, v.mid.1, v.mid.2 + knob_db(self.mid, 10.0), osr);
            k.treble
                .set_high_shelf(v.treble_f, Q, knob_db(self.treble, 12.0), osr);
            k.presence
                .set_high_shelf(4_000.0, Q, knob_db(self.presence, 8.0), osr);
            k.resonance
                .set_peak(v.res_f, 1.0, knob_db(self.resonance, 8.0), osr);
            k.sag.set_times(5.0, 150.0, osr);
            c.cab.set(self.cab, self.mic, sr);
        }
    }
}

impl Effect for Amp {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_oversampling_cap(&mut self, cap: Option<usize>) {
        let cap = cap.unwrap_or(4);
        for c in &mut self.ch {
            c.os.set_cap(cap);
        }
    }

    fn set_param(&mut self, id: &str, value: f32) {
        let knob = || value.clamp(0.0, 10.0);
        match id {
            "model" => self.model = (value.round().max(0.0) as usize).min(VOICINGS.len() - 1),
            "gain" => self.gain = knob(),
            "bass" => self.bass = knob(),
            "mid" => self.mid = knob(),
            "treble" => self.treble = knob(),
            "presence" => self.presence = knob(),
            "resonance" => self.resonance = knob(),
            "master" => self.master = knob(),
            "sag" => self.sag = value.clamp(0.0, 1.0),
            "cab" => self.cab = CabModel::from_index(value.round().max(0.0) as usize),
            "mic" => self.mic = value.clamp(0.0, 1.0),
            "output" => self.output.target = db_to_gain(value.clamp(-24.0, 12.0)),
            "oversampling" => {
                let f = 1 << (value.round().clamp(0.0, 2.0) as usize);
                for c in &mut self.ch {
                    c.os.set_factor(f);
                }
            }
            _ => return,
        }
        self.update();
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let run = self.run;
        // Each channel runs through the block on its own, along the same gain glide.
        let start = self.output.clone();
        for (c, buf) in self.ch.iter_mut().zip([&mut *left, &mut *right]) {
            let mut out = start.clone();
            let Channel {
                os,
                input_hp,
                bright,
                core,
                cab,
                dc,
            } = c;
            for s in buf.iter_mut() {
                let x = bright.process(input_hp.process(*s));
                let y = os.process(x, |v| chain(core, &run, v));
                *s = cab.process(dc.highpass(y)) * out.next();
            }
            self.output = out;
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

    fn sine(freq: f32, amp: f32, n: usize) -> Vec<f32> {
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

    fn rms(v: &[f32]) -> f32 {
        let h = &v[v.len() / 2..];
        (h.iter().map(|x| x * x).sum::<f32>() / h.len() as f32).sqrt()
    }

    fn run(a: &mut Amp, input: &[f32]) -> Vec<f32> {
        let (mut l, mut r) = (input.to_vec(), input.to_vec());
        a.reset();
        a.process(&mut l, &mut r);
        l
    }

    #[test]
    fn more_gain_adds_harmonics_at_a_steady_level() {
        let x = sine(220.0, 0.25, 19_200);
        let mut a = Amp::new(SR);
        a.set_param("cab", 5.0);
        for model in 0..5 {
            a.set_param("model", model as f32);
            let mut thd = Vec::new();
            let mut level = Vec::new();
            for g in [0.0, 5.0, 10.0] {
                a.set_param("gain", g);
                let y = run(&mut a, &x);
                let h: f32 = (2..=6).map(|k| bin(&y, 220.0 * k as f32)).sum();
                thd.push(h / bin(&y, 220.0));
                level.push(20.0 * rms(&y).log10());
            }
            assert!(thd[0] < thd[1] && thd[1] < thd[2], "model {model}: {thd:?}");
            let spread = level.iter().cloned().fold(f32::MIN, f32::max)
                - level.iter().cloned().fold(f32::MAX, f32::min);
            assert!(spread < 9.0, "model {model}: levels {level:?}");
        }
    }

    #[test]
    fn guitar_cabs_cut_the_fizz_and_off_is_flat() {
        let mut a = Amp::new(SR);
        for cab in 0..6 {
            a.set_param("cab", cab as f32);
            let c = &a.ch[0].cab;
            let drop = c.magnitude_db(1_000.0) - c.magnitude_db(10_000.0);
            if cab < 3 {
                assert!(drop > 20.0, "cab {cab}: {drop}");
            }
            if cab == 5 {
                assert!(drop.abs() < 0.1, "off: {drop}");
            }
        }
        // Rendered through the whole amp: clean, low gain, so the tone is near linear.
        a.set_param("model", 0.0);
        a.set_param("gain", 0.0);
        a.set_param("master", 0.0);
        let level = |a: &mut Amp, f: f32| bin(&run(a, &sine(f, 0.05, 9_600)), f);
        for (cab, min_drop) in [(2.0, 20.0), (5.0, -6.0)] {
            a.set_param("cab", cab);
            let drop = 20.0 * (level(&mut a, 1_000.0) / level(&mut a, 10_000.0)).log10();
            assert!(
                drop > min_drop && (cab < 5.0 || drop < 6.0),
                "cab {cab}: {drop}"
            );
        }
    }

    #[test]
    fn bounded_at_extremes_for_every_model_and_cab() {
        let x = sine(110.0, 1.0, 9_600);
        let mut a = Amp::new(SR);
        for id in [
            "gain",
            "bass",
            "mid",
            "treble",
            "presence",
            "resonance",
            "master",
        ] {
            a.set_param(id, 10.0);
        }
        a.set_param("sag", 1.0);
        a.set_param("mic", 1.0);
        for os in [0.0, 2.0] {
            a.set_param("oversampling", os);
            for model in 0..5 {
                a.set_param("model", model as f32);
                for cab in 0..6 {
                    a.set_param("cab", cab as f32);
                    let y = run(&mut a, &x);
                    let peak = y.iter().fold(0f32, |m, v| m.max(v.abs()));
                    assert!(peak.is_finite() && peak < 4.0, "m{model} c{cab}: {peak}");
                }
            }
        }
        assert_eq!(a.latency(), a.ch[0].os.latency());
        a.set_param("oversampling", 1.0);
        assert_eq!(a.latency(), 16);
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
