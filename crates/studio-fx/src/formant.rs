//! Formant filter: three resonant band-passes per side tuned to the formants of a sung
//! vowel, morphing smoothly through A, E, I, O and U. Swept by hand, by an LFO (the
//! "yah-yah" talking synth) or by the input's own envelope (a talk-box-ish auto-vowel that
//! opens as you play harder). Shift moves all the formants up or down for a smaller or
//! bigger "mouth" without changing the input's pitch.

use studio_device::{db_to_gain, DeviceInfo, DeviceRole, Effect, ParamInfo, Preset, Unit};
use studio_dsp::follower::Detect;
use studio_dsp::{EnvelopeFollower, Lfo, LfoShape, Smoother, Svf};

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "fx.formant",
    name: "Formant Filter",
    role: DeviceRole::Effect,
    category: "Filter",
    description: "Vowel formant filter morphing A-E-I-O-U by hand, LFO or the input's \
                  envelope: talking synths, talk-box-ish leads, vocal-like pads and basses.",
    params: &[
        ParamInfo::new("vowel", "Vowel", 0.0, 4.0, 0.0, Unit::Generic).group("Vowel"),
        ParamInfo::new("shift", "Shift", -12.0, 12.0, 0.0, Unit::Semitones).group("Vowel"),
        ParamInfo::new("resonance", "Resonance", 0.0, 1.0, 0.6, Unit::Normal).group("Vowel"),
        ParamInfo::new("lfo_rate", "LFO Rate", 0.05, 10.0, 1.0, Unit::Hz).group("LFO"),
        ParamInfo::new("lfo_depth", "LFO Depth", 0.0, 1.0, 0.0, Unit::Normal).group("LFO"),
        ParamInfo::new("lfo_sync", "LFO Sync", 0.0, 1.0, 0.0, Unit::Toggle).group("LFO"),
        ParamInfo::choice("lfo_division", "LFO Division", DIVISIONS, 4).group("LFO"),
        ParamInfo::new("env_amount", "Env Amount", -1.0, 1.0, 0.0, Unit::Normal).group("Envelope"),
        ParamInfo::new("env_release", "Env Release", 20.0, 1_000.0, 150.0, Unit::Ms)
            .group("Envelope"),
        ParamInfo::new("drive", "Drive", 0.0, 1.0, 0.0, Unit::Normal).group("Output"),
        ParamInfo::new("output", "Output", -12.0, 12.0, 0.0, Unit::Db).group("Output"),
        ParamInfo::new("mix", "Mix", 0.0, 1.0, 1.0, Unit::Normal).group("Output"),
    ],
};

const DIVISIONS: &[&str] = &[
    "4 bars", "2 bars", "1 bar", "1/2", "1/4", "1/4T", "1/8", "1/8T", "1/16", "1/16T", "1/32",
];
/// Beats (quarter notes) per LFO cycle for each division.
const DIVISION_BEATS: [f32; 11] = [
    16.0,
    8.0,
    4.0,
    2.0,
    1.0,
    2.0 / 3.0,
    0.5,
    1.0 / 3.0,
    0.25,
    1.0 / 6.0,
    0.125,
];

static PRESETS: &[Preset] = &[
    Preset {
        name: "Open Ah",
        tags: &["vowel", "vocal", "static", "pad"],
        params: &[("vowel", 0.0), ("resonance", 0.6)],
    },
    Preset {
        name: "Yah-Yah Synth",
        tags: &["talking", "lfo", "synth", "lead"],
        params: &[
            ("vowel", 2.0),
            ("lfo_rate", 2.0),
            ("lfo_depth", 1.0),
            ("resonance", 0.7),
        ],
    },
    Preset {
        name: "Talk Box Lead",
        tags: &["talk box", "envelope", "guitar", "lead", "funk"],
        params: &[
            ("vowel", 4.0),
            ("env_amount", -1.0),
            ("env_release", 200.0),
            ("resonance", 0.75),
            ("drive", 0.3),
        ],
    },
    Preset {
        name: "Wah-Wah Bass",
        tags: &["bass", "envelope", "funk", "auto-wah"],
        params: &[
            ("vowel", 3.0),
            ("env_amount", -0.8),
            ("env_release", 120.0),
            ("shift", -5.0),
            ("resonance", 0.7),
        ],
    },
    Preset {
        name: "Choir Pad",
        tags: &["choir", "pad", "vocal", "slow", "ambient"],
        params: &[
            ("vowel", 3.5),
            ("lfo_rate", 0.1),
            ("lfo_depth", 0.3),
            ("resonance", 0.5),
            ("mix", 0.8),
        ],
    },
    Preset {
        name: "Tiny Mouth",
        tags: &["high", "cartoon", "vocal", "lofi"],
        params: &[("vowel", 1.0), ("shift", 9.0), ("resonance", 0.65)],
    },
    Preset {
        name: "Giant Mouth",
        tags: &["low", "dark", "monster", "bass"],
        params: &[
            ("vowel", 4.0),
            ("shift", -10.0),
            ("resonance", 0.7),
            ("output", 3.0),
        ],
    },
    Preset {
        name: "Ee-Oo Wobble",
        tags: &["wobble", "lfo", "bass", "dubstep"],
        params: &[
            ("vowel", 2.0),
            ("lfo_rate", 4.0),
            ("lfo_depth", 0.75),
            ("drive", 0.5),
            ("resonance", 0.8),
        ],
    },
    Preset {
        name: "Synced Talker",
        tags: &["sync", "talking", "rhythmic", "synth"],
        params: &[
            ("vowel", 2.0),
            ("lfo_sync", 1.0),
            ("lfo_division", 6.0),
            ("lfo_depth", 1.0),
            ("resonance", 0.75),
        ],
    },
    Preset {
        name: "Gentle Vowel Colour",
        tags: &["subtle", "colour", "mix", "drums"],
        params: &[("vowel", 1.0), ("resonance", 0.3), ("mix", 0.4)],
    },
];

/// Formant frequencies (Hz) and levels (dB) of the five vowels, A E I O U.
const VOWELS: [([f32; 3], [f32; 3]); 5] = [
    ([800.0, 1_150.0, 2_900.0], [0.0, -4.0, -18.0]),
    ([400.0, 1_700.0, 2_600.0], [0.0, -9.0, -14.0]),
    ([280.0, 2_200.0, 2_950.0], [0.0, -12.0, -16.0]),
    ([450.0, 800.0, 2_830.0], [0.0, -6.0, -22.0]),
    ([325.0, 700.0, 2_530.0], [0.0, -10.0, -26.0]),
];
/// Samples between filter retunes.
const CONTROL: usize = 16;
/// Vowels the LFO and the envelope sweep at full depth.
const LFO_SPAN: f32 = 2.0;
const ENV_SPAN: f32 = 4.0;
/// Make-up for the energy the band-passes take away.
const MAKEUP: f32 = 2.0;

pub struct Formant {
    sr: f32,
    vowel: Smoother,
    shift: f32,
    resonance: f32,
    lfo_depth: f32,
    env_amount: f32,
    drive: f32,
    output: f32,
    mix: Smoother,
    lfo: Lfo,
    lfo_rate: f32,
    lfo_sync: bool,
    lfo_division: usize,
    bpm: f32,
    env: EnvelopeFollower,
    filters: [[Svf; 3]; 2],
    /// Band-pass peak normaliser (k of the SVF) and per-formant gains.
    k: f32,
    gains: [f32; 3],
    countdown: usize,
}

impl Formant {
    pub fn new(sample_rate: f32) -> Self {
        let mut lfo = Lfo::new(LfoShape::Sine);
        lfo.set_rate(1.0, sample_rate);
        let mut f = Self {
            sr: sample_rate,
            vowel: Smoother::new(0.0, 30.0, sample_rate),
            shift: 0.0,
            resonance: 0.6,
            lfo_depth: 0.0,
            env_amount: 0.0,
            drive: 0.0,
            output: 1.0,
            mix: Smoother::new(1.0, 20.0, sample_rate),
            lfo,
            lfo_rate: 1.0,
            lfo_sync: false,
            lfo_division: 4,
            bpm: 120.0,
            env: EnvelopeFollower::new(5.0, 150.0, Detect::Peak, sample_rate),
            filters: Default::default(),
            k: 1.0,
            gains: [1.0; 3],
            countdown: 0,
        };
        f.retune(0.0);
        f
    }

    fn update_lfo(&mut self) {
        let hz = if self.lfo_sync {
            self.bpm / 60.0 / DIVISION_BEATS[self.lfo_division]
        } else {
            self.lfo_rate
        };
        self.lfo.set_rate(hz, self.sr);
    }

    /// The SVF resonance (0..1) for the Resonance knob: Q from about 3 to 25.
    fn svf_res(&self) -> f32 {
        0.83 + 0.15 * self.resonance
    }

    /// Tunes the band-passes to vowel position `v` (0..4, clamped).
    fn retune(&mut self, v: f32) {
        let v = v.clamp(0.0, 4.0);
        let i = (v.floor() as usize).min(3);
        let t = v - i as f32;
        let (fa, ga) = VOWELS[i];
        let (fb, gb) = VOWELS[i + 1];
        let scale = (self.shift / 12.0).exp2();
        let res = self.svf_res();
        self.k = 2.0 - 1.98 * res;
        for n in 0..3 {
            // Frequencies glide in log, levels in dB.
            let hz = fa[n] * (fb[n] / fa[n]).powf(t) * scale;
            self.gains[n] = db_to_gain(ga[n] + (gb[n] - ga[n]) * t);
            for side in &mut self.filters {
                side[n].set(hz.min(self.sr * 0.45), res, self.sr);
            }
        }
    }
}

impl Effect for Formant {
    fn set_tempo(&mut self, bpm: f32) {
        self.bpm = bpm.clamp(20.0, 999.0);
        self.update_lfo();
    }

    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_param(&mut self, id: &str, value: f32) {
        match id {
            "vowel" => self.vowel.target = value.clamp(0.0, 4.0),
            "shift" => self.shift = value.clamp(-12.0, 12.0),
            "resonance" => self.resonance = value.clamp(0.0, 1.0),
            "lfo_rate" => {
                self.lfo_rate = value.clamp(0.05, 10.0);
                self.update_lfo();
            }
            "lfo_sync" => {
                self.lfo_sync = value >= 0.5;
                self.update_lfo();
            }
            "lfo_division" => {
                self.lfo_division = value.round().clamp(0.0, (DIVISIONS.len() - 1) as f32) as usize;
                self.update_lfo();
            }
            "lfo_depth" => self.lfo_depth = value.clamp(0.0, 1.0),
            "env_amount" => self.env_amount = value.clamp(-1.0, 1.0),
            "env_release" => self.env.set_times(5.0, value.clamp(20.0, 1_000.0), self.sr),
            "drive" => self.drive = value.clamp(0.0, 1.0),
            "output" => self.output = db_to_gain(value.clamp(-12.0, 12.0)),
            "mix" => self.mix.target = value.clamp(0.0, 1.0),
            _ => {}
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let pre = 1.0 + 7.0 * self.drive;
        let post = 1.0 / pre.tanh();
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let lfo = self.lfo.next();
            let level = self.env.process(0.5 * (*l + *r));
            let vowel = self.vowel.next();
            if self.countdown == 0 {
                self.countdown = CONTROL;
                // About 0.5 linear (-6 dBFS peak) counts as fully open.
                let env = (level * 2.0).min(1.0);
                let v = vowel + LFO_SPAN * self.lfo_depth * lfo + ENV_SPAN * self.env_amount * env;
                self.retune(v);
            }
            self.countdown -= 1;
            let mix = self.mix.next();
            for (k, x) in [l, r].into_iter().enumerate() {
                let input = *x;
                let driven = if self.drive > 0.0 {
                    (input * pre).tanh() * post
                } else {
                    input
                };
                let mut wet = 0.0;
                for n in 0..3 {
                    wet += self.filters[k][n].process(driven).band * self.gains[n];
                }
                wet *= self.k * MAKEUP * self.output;
                *x = input * (1.0 - mix) + wet * mix;
            }
        }
    }

    fn reset(&mut self) {
        for side in &mut self.filters {
            for f in side {
                f.reset();
            }
        }
        self.env.reset();
        self.lfo.set_phase(0.0);
        self.vowel.snap();
        self.mix.snap();
        self.countdown = 0;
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

    /// A bright buzz (a band-limited saw at 110 Hz).
    fn buzz(n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| {
                let t = i as f32 / SR;
                (1..40)
                    .map(|h| (t * 110.0 * h as f32 * TAU).sin() / h as f32)
                    .sum::<f32>()
                    * 0.3
            })
            .collect()
    }

    fn bin(x: &[f32], hz: f32) -> f32 {
        let (mut re, mut im) = (0.0f32, 0.0f32);
        for (i, v) in x.iter().enumerate() {
            let w = i as f32 * hz * TAU / SR;
            re += v * w.cos();
            im += v * w.sin();
        }
        (re * re + im * im).sqrt() * 2.0 / x.len() as f32
    }

    /// Ratio of the 880 Hz harmonic (near A's first formant) to the 2200 Hz one (I's second).
    fn a_to_i(vowel: f32) -> f32 {
        let mut fx = Formant::new(SR);
        fx.set_param("vowel", vowel);
        fx.reset();
        let mut l = buzz(19_200);
        let mut r = l.clone();
        fx.process(&mut l, &mut r);
        bin(&l[4_800..], 880.0) / bin(&l[4_800..], 2_200.0)
    }

    #[test]
    fn vowels_put_the_energy_where_their_formants_are() {
        let a = a_to_i(0.0);
        let i = a_to_i(2.0);
        assert!(a > 4.0 * i, "A {a} vs I {i}");
    }

    #[test]
    fn presets_in_range_bounded_and_audible() {
        for p in PRESETS {
            let mut fx = Formant::new(SR);
            for (id, v) in p.params {
                let info = INFO.params.iter().find(|i| i.id == *id).expect(id);
                assert!(*v >= info.min && *v <= info.max, "{} {id}", p.name);
                fx.set_param(id, *v);
            }
            fx.reset();
            let mut l = buzz(24_000);
            let mut r = l.clone();
            fx.process(&mut l, &mut r);
            let peak = l.iter().chain(&r).fold(0f32, |m, x| m.max(x.abs()));
            assert!(l.iter().all(|x| x.is_finite()), "{}", p.name);
            assert!(peak > 0.05 && peak < 2.0, "{} peak {peak}", p.name);
            fx.reset();
            let mut l = vec![0.0; 256];
            let mut r = vec![0.0; 256];
            fx.process(&mut l, &mut r);
            assert!(l.iter().chain(&r).all(|x| *x == 0.0), "{} reset", p.name);
        }
        assert_eq!(Formant::new(SR).latency(), 0);
    }

    #[test]
    fn synced_lfo_follows_the_tempo() {
        let mut fx = Formant::new(SR);
        fx.set_param("lfo_sync", 1.0);
        fx.set_param("lfo_division", 4.0);
        fx.set_tempo(120.0);
        fx.reset();
        // A quarter note at 120 bpm is 2 Hz: a quarter cycle in 6000 samples.
        fx.process(&mut [0.0; 6_000], &mut [0.0; 6_000]);
        let moved = fx.lfo.phase();
        assert!((moved - 0.25).abs() < 1e-3, "moved {moved}");
    }
}
