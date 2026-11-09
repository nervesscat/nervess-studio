//! Ring modulator: the input multiplied by a carrier oscillator, giving the sum and
//! difference frequencies and none of the input's own pitch. Bells and metallic clangs at
//! audio rates, a robot voice around 30-80 Hz, tremolo when slowed down. Bias morphs from
//! true ring modulation (carrier centred on zero) to amplitude modulation (carrier offset so
//! the input's fundamental survives), an LFO sweeps the carrier, and the stereo phase offset
//! sets the two sides' carriers apart for a spinning image.

use studio_device::{DeviceInfo, DeviceRole, Effect, ParamInfo, Preset, Unit};
use studio_dsp::{Lfo, LfoShape, OnePole, Smoother, TAU};

const SHAPES: &[&str] = &["Sine", "Triangle", "Square"];

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "fx.ringmod",
    name: "Ring Mod",
    role: DeviceRole::Effect,
    category: "Modulation",
    description: "Ring modulator: input times a sine, triangle or square carrier for bells, \
                  clangs and robot voices; bias from ring to AM, LFO sweep, stereo offset.",
    params: &[
        ParamInfo::new("frequency", "Frequency", 1.0, 5_000.0, 440.0, Unit::Hz).group("Carrier"),
        ParamInfo::new("fine", "Fine", -100.0, 100.0, 0.0, Unit::Generic).group("Carrier"),
        ParamInfo::choice("shape", "Shape", SHAPES, 0).group("Carrier"),
        ParamInfo::new("bias", "Bias", 0.0, 1.0, 0.0, Unit::Normal).group("Carrier"),
        ParamInfo::new("stereo", "Stereo Phase", 0.0, 1.0, 0.0, Unit::Normal).group("Carrier"),
        ParamInfo::new("lfo_rate", "LFO Rate", 0.02, 20.0, 0.5, Unit::Hz).group("LFO"),
        ParamInfo::new("lfo_depth", "LFO Depth", 0.0, 1.0, 0.0, Unit::Normal).group("LFO"),
        ParamInfo::new("lfo_sync", "LFO Sync", 0.0, 1.0, 0.0, Unit::Toggle).group("LFO"),
        ParamInfo::choice("lfo_division", "LFO Division", DIVISIONS, 4).group("LFO"),
        ParamInfo::new("drive", "Drive", 0.0, 1.0, 0.0, Unit::Normal).group("Tone"),
        ParamInfo::new("low_cut", "Low Cut", 20.0, 2_000.0, 20.0, Unit::Hz).group("Tone"),
        ParamInfo::new(
            "high_cut",
            "High Cut",
            1_000.0,
            20_000.0,
            20_000.0,
            Unit::Hz,
        )
        .group("Tone"),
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
        name: "Classic Ring",
        tags: &["classic", "metallic", "bell"],
        params: &[
            ("frequency", 440.0),
            ("shape", 0.0),
            ("bias", 0.0),
            ("mix", 1.0),
        ],
    },
    Preset {
        name: "Robot Voice",
        tags: &["robot", "vocal", "sci-fi", "dalek"],
        params: &[
            ("frequency", 30.0),
            ("shape", 0.0),
            ("bias", 0.0),
            ("low_cut", 150.0),
            ("high_cut", 6_000.0),
            ("drive", 0.3),
        ],
    },
    Preset {
        name: "Bell Tower",
        tags: &["bell", "inharmonic", "keys", "metallic"],
        params: &[
            ("frequency", 1_230.0),
            ("fine", 17.0),
            ("bias", 0.2),
            ("mix", 0.7),
        ],
    },
    Preset {
        name: "AM Tremolo",
        tags: &["tremolo", "am", "subtle", "guitar"],
        params: &[
            ("frequency", 6.0),
            ("shape", 1.0),
            ("bias", 1.0),
            ("mix", 1.0),
        ],
    },
    Preset {
        name: "Square Grit",
        tags: &["square", "aggressive", "lofi", "bass"],
        params: &[
            ("frequency", 110.0),
            ("shape", 2.0),
            ("bias", 0.3),
            ("drive", 0.6),
            ("high_cut", 8_000.0),
            ("mix", 0.6),
        ],
    },
    Preset {
        name: "Sweeping Clang",
        tags: &["sweep", "lfo", "metallic", "experimental"],
        params: &[
            ("frequency", 600.0),
            ("lfo_rate", 0.2),
            ("lfo_depth", 0.8),
            ("mix", 0.8),
        ],
    },
    Preset {
        name: "Stereo Spinner",
        tags: &["stereo", "wide", "pad", "movement"],
        params: &[
            ("frequency", 3.0),
            ("bias", 0.8),
            ("stereo", 0.5),
            ("mix", 1.0),
        ],
    },
    Preset {
        name: "Sub Rumble",
        tags: &["drums", "sub", "low", "dark"],
        params: &[
            ("frequency", 45.0),
            ("bias", 0.5),
            ("high_cut", 3_000.0),
            ("mix", 0.5),
        ],
    },
    Preset {
        name: "Radio Interference",
        tags: &["radio", "lofi", "sci-fi", "experimental"],
        params: &[
            ("frequency", 2_400.0),
            ("shape", 1.0),
            ("lfo_rate", 7.0),
            ("lfo_depth", 0.3),
            ("low_cut", 400.0),
            ("high_cut", 4_000.0),
            ("mix", 0.4),
        ],
    },
];

/// Octaves the LFO sweeps either side of the carrier at full depth.
const LFO_OCT: f32 = 2.0;

pub struct RingMod {
    sr: f32,
    frequency: Smoother,
    fine: f32,
    shape: usize,
    bias: Smoother,
    stereo: f32,
    lfo_depth: f32,
    drive: Smoother,
    mix: Smoother,
    lfo: Lfo,
    lfo_rate: f32,
    lfo_sync: bool,
    lfo_division: usize,
    bpm: f32,
    /// Carrier phase, 0..1, shared by both sides (the right side reads it offset).
    phase: f32,
    low_cut: [OnePole; 2],
    high_cut: [OnePole; 2],
}

impl RingMod {
    pub fn new(sample_rate: f32) -> Self {
        let mut lfo = Lfo::new(LfoShape::Sine);
        lfo.set_rate(0.5, sample_rate);
        Self {
            sr: sample_rate,
            frequency: Smoother::new(440.0, 20.0, sample_rate),
            fine: 0.0,
            shape: 0,
            bias: Smoother::new(0.0, 20.0, sample_rate),
            stereo: 0.0,
            lfo_depth: 0.0,
            drive: Smoother::new(0.0, 20.0, sample_rate),
            mix: Smoother::new(1.0, 20.0, sample_rate),
            lfo,
            lfo_rate: 0.5,
            lfo_sync: false,
            lfo_division: 4,
            bpm: 120.0,
            phase: 0.0,
            low_cut: [
                OnePole::new(20.0, sample_rate),
                OnePole::new(20.0, sample_rate),
            ],
            high_cut: [
                OnePole::new(20_000.0, sample_rate),
                OnePole::new(20_000.0, sample_rate),
            ],
        }
    }

    /// The carrier at `phase` (0..1), bipolar -1..1. The square is softened a little so the
    /// edges do not alias as hard as a naive switch.
    #[inline]
    fn carrier(&self, phase: f32) -> f32 {
        match self.shape {
            0 => (phase * TAU).sin(),
            1 => 1.0 - 4.0 * (phase - 0.5).abs(),
            _ => ((phase * TAU).sin() * 8.0).tanh(),
        }
    }
}

impl RingMod {
    fn update_lfo(&mut self) {
        let hz = if self.lfo_sync {
            self.bpm / 60.0 / DIVISION_BEATS[self.lfo_division]
        } else {
            self.lfo_rate
        };
        self.lfo.set_rate(hz, self.sr);
    }
}

impl Effect for RingMod {
    fn set_tempo(&mut self, bpm: f32) {
        self.bpm = bpm.clamp(20.0, 999.0);
        self.update_lfo();
    }

    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_param(&mut self, id: &str, value: f32) {
        match id {
            "frequency" => self.frequency.target = value.clamp(1.0, 5_000.0),
            "fine" => self.fine = value.clamp(-100.0, 100.0),
            "shape" => self.shape = value.round().clamp(0.0, (SHAPES.len() - 1) as f32) as usize,
            "bias" => self.bias.target = value.clamp(0.0, 1.0),
            "stereo" => self.stereo = value.clamp(0.0, 1.0),
            "lfo_rate" => {
                self.lfo_rate = value.clamp(0.02, 20.0);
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
            "drive" => self.drive.target = value.clamp(0.0, 1.0),
            "low_cut" => {
                let hz = value.clamp(20.0, 2_000.0);
                for f in &mut self.low_cut {
                    f.set(hz, self.sr);
                }
            }
            "high_cut" => {
                let hz = value.clamp(1_000.0, 20_000.0).min(self.sr * 0.45);
                for f in &mut self.high_cut {
                    f.set(hz, self.sr);
                }
            }
            "mix" => self.mix.target = value.clamp(0.0, 1.0),
            _ => {}
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let fine = (self.fine / 1200.0).exp2();
        let nyquist = self.sr * 0.45;
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let lfo = self.lfo.next();
            let hz = (self.frequency.next() * fine * (LFO_OCT * self.lfo_depth * lfo).exp2())
                .min(nyquist);
            self.phase += hz / self.sr;
            self.phase -= self.phase.floor();
            let bias = self.bias.next();
            let mix = self.mix.next();
            // Drive glides, so automating it does not step the level.
            let drive = self.drive.next();
            let pre = 1.0 + drive * 9.0;
            // Keep the driven level near the clean one.
            let post = 1.0 / pre.tanh();
            let phases = [self.phase, (self.phase + self.stereo * 0.5).fract()];
            for (k, x) in [l, r].into_iter().enumerate() {
                let c = self.carrier(phases[k]);
                // Bias 0: ring (c); bias 1: AM, carrier lifted to 0..1.
                let m = c * (1.0 - 0.5 * bias) + 0.5 * bias;
                let input = *x;
                // The shaper fades in over the first tenth of Drive: at full strength its
                // level match differs from the clean signal, so switching it in would jump.
                let driven = if drive > 1e-6 {
                    input + ((input * pre).tanh() * post - input) * (drive * 10.0).min(1.0)
                } else {
                    input
                };
                let mut wet = driven * m;
                wet = self.low_cut[k].highpass(wet);
                wet = self.high_cut[k].lowpass(wet);
                *x = input * (1.0 - mix) + wet * mix;
            }
        }
    }

    fn reset(&mut self) {
        self.phase = 0.0;
        self.lfo.set_phase(0.0);
        self.frequency.snap();
        self.bias.snap();
        self.drive.snap();
        self.mix.snap();
        for f in self.low_cut.iter_mut().chain(self.high_cut.iter_mut()) {
            f.reset();
        }
    }

    fn presets(&self) -> &'static [Preset] {
        PRESETS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    fn sine(hz: f32, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| (i as f32 * hz * TAU / SR).sin() * 0.5)
            .collect()
    }

    /// Magnitude of `hz` in `x` by correlation (a one-bin DFT).
    fn bin(x: &[f32], hz: f32) -> f32 {
        let (mut re, mut im) = (0.0f32, 0.0f32);
        for (i, v) in x.iter().enumerate() {
            let w = i as f32 * hz * TAU / SR;
            re += v * w.cos();
            im += v * w.sin();
        }
        (re * re + im * im).sqrt() * 2.0 / x.len() as f32
    }

    #[test]
    fn ring_gives_sum_and_difference_and_removes_the_input() {
        let mut fx = RingMod::new(SR);
        fx.set_param("frequency", 300.0);
        fx.reset();
        let n = 24_000;
        let mut l = sine(1_000.0, n);
        let mut r = l.clone();
        fx.process(&mut l, &mut r);
        let tail = &l[4_800..];
        assert!(bin(tail, 700.0) > 0.2, "difference {}", bin(tail, 700.0));
        assert!(bin(tail, 1_300.0) > 0.2, "sum {}", bin(tail, 1_300.0));
        assert!(bin(tail, 1_000.0) < 0.01, "input {}", bin(tail, 1_000.0));

        // Full bias is AM: the input's own tone comes back.
        fx.set_param("bias", 1.0);
        fx.reset();
        let mut l = sine(1_000.0, n);
        let mut r = l.clone();
        fx.process(&mut l, &mut r);
        assert!(bin(&l[4_800..], 1_000.0) > 0.2);
    }

    #[test]
    fn presets_in_range_and_output_bounded() {
        for p in PRESETS {
            let mut fx = RingMod::new(SR);
            for (id, v) in p.params {
                let info = INFO.params.iter().find(|i| i.id == *id).expect(id);
                assert!(*v >= info.min && *v <= info.max, "{} {id}", p.name);
                fx.set_param(id, *v);
            }
            fx.reset();
            let mut l = sine(220.0, 9_600);
            let mut r = sine(330.0, 9_600);
            fx.process(&mut l, &mut r);
            assert!(
                l.iter().chain(&r).all(|x| x.is_finite() && x.abs() <= 1.0),
                "{}",
                p.name
            );
            assert!(l.iter().any(|x| x.abs() > 0.01), "{} silent", p.name);
        }
        let mut fx = RingMod::new(SR);
        fx.process(&mut [0.0; 64], &mut [0.0; 64]);
        assert_eq!(fx.latency(), 0);
    }

    #[test]
    fn synced_lfo_follows_the_tempo() {
        let mut fx = RingMod::new(SR);
        fx.set_param("lfo_sync", 1.0);
        fx.set_param("lfo_division", 4.0);
        fx.set_tempo(120.0);
        // A quarter note at 120 bpm: 2 Hz, so the LFO phase advances 2/SR a sample.
        fx.reset();
        let before = fx.lfo.phase();
        fx.process(&mut [0.0; 6_000], &mut [0.0; 6_000]);
        let moved = (fx.lfo.phase() - before).rem_euclid(1.0);
        assert!((moved - 0.25).abs() < 1e-3, "moved {moved}");
        fx.set_param("lfo_sync", 0.0);
        fx.set_param("lfo_rate", 1.0);
        fx.reset();
        fx.process(&mut [0.0; 6_000], &mut [0.0; 6_000]);
        let moved = fx.lfo.phase().rem_euclid(1.0);
        assert!((moved - 0.125).abs() < 1e-3, "free {moved}");
    }
}
