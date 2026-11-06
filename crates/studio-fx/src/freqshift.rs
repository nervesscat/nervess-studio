//! Frequency shifter, after the Bode/Moog shifter: every partial moves by the same number
//! of hertz (not the same ratio, as a pitch shifter does), so harmonic sounds turn
//! inharmonic and clangorous, small shifts give a slow phasing beat, and feedback around
//! the shifter makes the endless "barber-pole" rise or fall. An IIR Hilbert pair (two
//! chains of second-order allpasses with about 90 degrees between them across the audio
//! band) builds the analytic signal, which a quadrature oscillator turns up or down.

use studio_device::{DeviceInfo, DeviceRole, Effect, ParamInfo, Preset, Unit};
use studio_dsp::{Lfo, LfoShape, OnePole, Smoother, TAU};

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "fx.freqshift",
    name: "Frequency Shifter",
    role: DeviceRole::Effect,
    category: "Modulation",
    description: "Bode-style frequency shifter: moves every partial by the same Hz for \
                  clangorous, inharmonic tones, slow phasing and barber-pole feedback sweeps.",
    params: &[
        ParamInfo::new("shift", "Shift", -2_000.0, 2_000.0, 50.0, Unit::Hz).group("Shift"),
        ParamInfo::new("fine", "Fine", -10.0, 10.0, 0.0, Unit::Hz).group("Shift"),
        ParamInfo::new("spread", "Stereo Spread", 0.0, 1.0, 0.0, Unit::Normal).group("Shift"),
        ParamInfo::new("feedback", "Feedback", -0.95, 0.95, 0.0, Unit::Normal).group("Shift"),
        ParamInfo::new("lfo_rate", "LFO Rate", 0.02, 10.0, 0.3, Unit::Hz).group("LFO"),
        ParamInfo::new("lfo_depth", "LFO Depth", 0.0, 1_000.0, 0.0, Unit::Hz).group("LFO"),
        ParamInfo::new("lfo_sync", "LFO Sync", 0.0, 1.0, 0.0, Unit::Toggle).group("LFO"),
        ParamInfo::choice("lfo_division", "LFO Division", DIVISIONS, 4).group("LFO"),
        ParamInfo::new("tone", "Tone", 1_000.0, 20_000.0, 20_000.0, Unit::Hz).group("Output"),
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
        name: "Slow Phasing",
        tags: &["subtle", "phaser", "movement", "pad"],
        params: &[("shift", 0.5), ("fine", 0.0), ("mix", 0.5)],
    },
    Preset {
        name: "Barber-Pole Up",
        tags: &["barber pole", "rising", "feedback", "sweep"],
        params: &[("shift", 3.0), ("feedback", 0.8), ("mix", 0.6)],
    },
    Preset {
        name: "Barber-Pole Down",
        tags: &["barber pole", "falling", "feedback", "sweep"],
        params: &[("shift", -3.0), ("feedback", 0.8), ("mix", 0.6)],
    },
    Preset {
        name: "Clangorous Bells",
        tags: &["metallic", "bell", "inharmonic", "keys"],
        params: &[("shift", 230.0), ("mix", 0.8)],
    },
    Preset {
        name: "Stereo Detune",
        tags: &["stereo", "wide", "detune", "subtle"],
        params: &[("shift", 4.0), ("spread", 1.0), ("mix", 0.5)],
    },
    Preset {
        name: "Drum Pitch Drop",
        tags: &["drums", "low", "dark"],
        params: &[("shift", -120.0), ("tone", 8_000.0), ("mix", 0.6)],
    },
    Preset {
        name: "Sci-Fi Sweep",
        tags: &["sci-fi", "experimental", "lfo", "sweep"],
        params: &[
            ("shift", 0.0),
            ("lfo_rate", 0.15),
            ("lfo_depth", 600.0),
            ("feedback", 0.4),
            ("mix", 0.8),
        ],
    },
    Preset {
        name: "Vocal Alien",
        tags: &["vocal", "robot", "sci-fi"],
        params: &[
            ("shift", 90.0),
            ("spread", 0.5),
            ("tone", 9_000.0),
            ("mix", 1.0),
        ],
    },
    Preset {
        name: "Thicken",
        tags: &["thicken", "guitar", "subtle", "chorus"],
        params: &[
            ("shift", 1.5),
            ("spread", 1.0),
            ("feedback", 0.2),
            ("mix", 0.35),
        ],
    },
];

/// Allpass coefficients (squared into the z^-2 sections) for the in-phase and quadrature
/// chains: about 90 degrees apart from ~20 Hz to ~20 kHz at 44.1-48 kHz.
const COEF_I: [f32; 4] = [0.692_387_8, 0.936_065_43, 0.988_229_5, 0.998_748_8];
const COEF_Q: [f32; 4] = [0.402_192_1, 0.856_171_1, 0.972_290_95, 0.995_288_5];

/// Four second-order allpass sections `y = a^2 (x + y[n-2]) - x[n-2]`.
#[derive(Clone, Copy, Default)]
struct AllpassChain {
    a2: [f32; 4],
    x1: [f32; 4],
    x2: [f32; 4],
    y1: [f32; 4],
    y2: [f32; 4],
}

impl AllpassChain {
    fn new(coefs: [f32; 4]) -> Self {
        Self {
            a2: coefs.map(|a| a * a),
            ..Self::default()
        }
    }

    #[inline]
    fn process(&mut self, mut x: f32) -> f32 {
        for k in 0..4 {
            let y = self.a2[k] * (x + self.y2[k]) - self.x2[k];
            self.x2[k] = self.x1[k];
            self.x1[k] = x;
            self.y2[k] = self.y1[k];
            self.y1[k] = y;
            x = y;
        }
        x
    }

    fn clear(&mut self) {
        self.x1 = [0.0; 4];
        self.x2 = [0.0; 4];
        self.y1 = [0.0; 4];
        self.y2 = [0.0; 4];
    }
}

/// The analytic-signal pair for one channel.
#[derive(Clone, Copy)]
struct Hilbert {
    i: AllpassChain,
    q: AllpassChain,
    /// The in-phase chain's extra sample of delay.
    i_z: f32,
}

impl Hilbert {
    fn new() -> Self {
        Self {
            i: AllpassChain::new(COEF_I),
            q: AllpassChain::new(COEF_Q),
            i_z: 0.0,
        }
    }

    #[inline]
    fn process(&mut self, x: f32) -> (f32, f32) {
        let i = self.i_z;
        self.i_z = self.i.process(x);
        (i, self.q.process(x))
    }

    fn clear(&mut self) {
        self.i.clear();
        self.q.clear();
        self.i_z = 0.0;
    }
}

#[inline]
fn soft_clip(x: f32) -> f32 {
    let x = x.clamp(-3.0, 3.0);
    x * (27.0 + x * x) / (27.0 + 9.0 * x * x)
}

pub struct FreqShift {
    sr: f32,
    shift: Smoother,
    fine: f32,
    spread: f32,
    feedback: f32,
    lfo_depth: f32,
    mix: Smoother,
    lfo: Lfo,
    lfo_rate: f32,
    lfo_sync: bool,
    lfo_division: usize,
    bpm: f32,
    /// Oscillator phase (0..1) per side.
    phase: [f32; 2],
    hilbert: [Hilbert; 2],
    fb: [f32; 2],
    tone: [OnePole; 2],
}

impl FreqShift {
    pub fn new(sample_rate: f32) -> Self {
        let mut lfo = Lfo::new(LfoShape::Sine);
        lfo.set_rate(0.3, sample_rate);
        Self {
            sr: sample_rate,
            shift: Smoother::new(50.0, 30.0, sample_rate),
            fine: 0.0,
            spread: 0.0,
            feedback: 0.0,
            lfo_depth: 0.0,
            mix: Smoother::new(1.0, 20.0, sample_rate),
            lfo,
            lfo_rate: 0.3,
            lfo_sync: false,
            lfo_division: 4,
            bpm: 120.0,
            phase: [0.0; 2],
            hilbert: [Hilbert::new(); 2],
            fb: [0.0; 2],
            tone: [
                OnePole::new(20_000f32.min(sample_rate * 0.45), sample_rate),
                OnePole::new(20_000f32.min(sample_rate * 0.45), sample_rate),
            ],
        }
    }
}

impl FreqShift {
    fn update_lfo(&mut self) {
        let hz = if self.lfo_sync {
            self.bpm / 60.0 / DIVISION_BEATS[self.lfo_division]
        } else {
            self.lfo_rate
        };
        self.lfo.set_rate(hz, self.sr);
    }
}

impl Effect for FreqShift {
    fn set_tempo(&mut self, bpm: f32) {
        self.bpm = bpm.clamp(20.0, 999.0);
        self.update_lfo();
    }

    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_param(&mut self, id: &str, value: f32) {
        match id {
            "shift" => self.shift.target = value.clamp(-2_000.0, 2_000.0),
            "fine" => self.fine = value.clamp(-10.0, 10.0),
            "spread" => self.spread = value.clamp(0.0, 1.0),
            "feedback" => self.feedback = value.clamp(-0.95, 0.95),
            "lfo_rate" => {
                self.lfo_rate = value.clamp(0.02, 10.0);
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
            "lfo_depth" => self.lfo_depth = value.clamp(0.0, 1_000.0),
            "tone" => {
                let hz = value.clamp(1_000.0, 20_000.0).min(self.sr * 0.45);
                for t in &mut self.tone {
                    t.set(hz, self.sr);
                }
            }
            "mix" => self.mix.target = value.clamp(0.0, 1.0),
            _ => {}
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let hz = self.shift.next() + self.fine + self.lfo_depth * self.lfo.next();
            // Spread 1 sends the right side the other way.
            let shifts = [hz, hz * (1.0 - 2.0 * self.spread)];
            let mix = self.mix.next();
            for (k, x) in [l, r].into_iter().enumerate() {
                let input = *x;
                self.phase[k] += shifts[k] / self.sr;
                self.phase[k] -= self.phase[k].floor();
                let (s, c) = (self.phase[k] * TAU).sin_cos();
                let (i, q) = self.hilbert[k].process(soft_clip(input + self.fb[k] * self.feedback));
                let shifted = i * c + q * s;
                self.fb[k] = shifted;
                let wet = self.tone[k].lowpass(shifted);
                *x = input * (1.0 - mix) + wet * mix;
            }
        }
    }

    fn reset(&mut self) {
        for h in &mut self.hilbert {
            h.clear();
        }
        for t in &mut self.tone {
            t.reset();
        }
        self.fb = [0.0; 2];
        self.phase = [0.0; 2];
        self.lfo.set_phase(0.0);
        self.shift.snap();
        self.mix.snap();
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
    fn shifts_by_hertz_in_the_set_direction() {
        for (shift, want, image) in [(200.0, 1_200.0, 800.0), (-200.0, 800.0, 1_200.0)] {
            let mut fx = FreqShift::new(SR);
            fx.set_param("shift", shift);
            fx.reset();
            let mut l = sine(1_000.0, 24_000);
            let mut r = l.clone();
            fx.process(&mut l, &mut r);
            let tail = &l[4_800..];
            let (w, i, o) = (bin(tail, want), bin(tail, image), bin(tail, 1_000.0));
            assert!(w > 0.4, "shift {shift}: wanted {w}");
            assert!(i < 0.02 && o < 0.02, "shift {shift}: image {i} input {o}");
        }
    }

    #[test]
    fn spread_sends_the_sides_opposite_ways_and_presets_stay_bounded() {
        let mut fx = FreqShift::new(SR);
        fx.set_param("shift", 100.0);
        fx.set_param("spread", 1.0);
        fx.reset();
        let mut l = sine(1_000.0, 24_000);
        let mut r = l.clone();
        fx.process(&mut l, &mut r);
        assert!(bin(&l[4_800..], 1_100.0) > 0.4);
        assert!(bin(&r[4_800..], 900.0) > 0.4);

        for p in PRESETS {
            let mut fx = FreqShift::new(SR);
            for (id, v) in p.params {
                let info = INFO.params.iter().find(|i| i.id == *id).expect(id);
                assert!(*v >= info.min && *v <= info.max, "{} {id}", p.name);
                fx.set_param(id, *v);
            }
            fx.set_param("feedback", 0.95);
            fx.reset();
            let mut l = sine(220.0, 24_000);
            let mut r = sine(330.0, 24_000);
            fx.process(&mut l, &mut r);
            assert!(
                l.iter().chain(&r).all(|x| x.is_finite() && x.abs() <= 3.0),
                "{}",
                p.name
            );
            // Tail dies once the input stops (feedback below 1).
            fx.set_param("feedback", 0.5);
            let mut l = vec![0.0; 24_000];
            let mut r = vec![0.0; 24_000];
            fx.process(&mut l, &mut r);
            let tail = l[19_200..]
                .iter()
                .chain(&r[19_200..])
                .fold(0f32, |m, x| m.max(x.abs()));
            assert!(tail < 1e-3, "{} tail {tail}", p.name);
        }
        assert_eq!(FreqShift::new(SR).latency(), 0);
    }

    #[test]
    fn synced_lfo_follows_the_tempo() {
        let mut fx = FreqShift::new(SR);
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
