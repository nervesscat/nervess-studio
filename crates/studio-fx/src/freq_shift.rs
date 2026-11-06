//! Frequency shifter in the manner of the Bode / Moog frequency shifter: a Hilbert transform
//! (two allpass chains 90 degrees apart) splits the signal into an analytic pair, which is
//! multiplied by a quadrature oscillator. Every partial moves by the same number of Hz, so
//! harmonics stop being harmonic: a few Hz is a slow phasing swirl, tens of Hz a metallic
//! detune, hundreds a clangorous ring-mod-like shift without the mirror image. The Up and
//! Down sidebands are available alone or one per side; feedback through a short delay makes
//! the endless barber-pole rise or fall.

use studio_device::{DeviceInfo, DeviceRole, Effect, ParamInfo, Preset, Unit};
use studio_dsp::saturate::tanh_fast;
use studio_dsp::{DelayLine, Lfo, LfoShape, OnePole, Smoother, TAU};

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "fx.freq_shift",
    name: "Frequency Shifter",
    role: DeviceRole::Effect,
    category: "Modulation",
    description: "Bode-style frequency shifter: moves every partial by the same Hz, up, down or \
                  both (one per side), with LFO, feedback for barber-pole spirals, and mix. \
                  Swirls, metallic detune, clang and sci-fi.",
    params: &[
        ParamInfo::new("shift", "Shift", -2_000.0, 2_000.0, 5.0, Unit::Hz),
        ParamInfo::new("fine", "Fine", -20.0, 20.0, 0.0, Unit::Hz),
        ParamInfo::choice("output", "Output", OUTPUTS, 0),
        ParamInfo::new("lfo_rate", "Rate", 0.01, 10.0, 0.5, Unit::Hz).group("LFO"),
        ParamInfo::new("lfo_depth", "Depth", 0.0, 500.0, 0.0, Unit::Hz).group("LFO"),
        ParamInfo::new("feedback", "Feedback", 0.0, 0.95, 0.0, Unit::Normal).group("Feedback"),
        ParamInfo::new("delay", "Delay", 1.0, 500.0, 20.0, Unit::Ms).group("Feedback"),
        ParamInfo::new("mix", "Mix", 0.0, 1.0, 1.0, Unit::Normal),
    ],
};

const OUTPUTS: &[&str] = &["Up", "Down", "Up / Down"];

static PRESETS: &[Preset] = &[
    Preset {
        name: "Slow Swirl",
        tags: &["subtle", "phasing", "pad"],
        params: &[("shift", 0.5), ("mix", 0.5)],
    },
    Preset {
        name: "Stereo Spin",
        tags: &["stereo", "wide", "swirl"],
        params: &[("shift", 1.5), ("output", 2.0), ("mix", 0.5)],
    },
    Preset {
        name: "Metallic Detune",
        tags: &["metallic", "detune", "synth"],
        params: &[("shift", 25.0), ("mix", 0.5)],
    },
    Preset {
        name: "Clang Up",
        tags: &["clang", "bell", "sound design"],
        params: &[("shift", 330.0), ("mix", 0.7)],
    },
    Preset {
        name: "Dalek Down",
        tags: &["robot", "vocal", "sci-fi"],
        params: &[
            ("shift", 0.0),
            ("fine", -12.0),
            ("output", 1.0),
            ("lfo_depth", 0.0),
        ],
    },
    Preset {
        name: "Barber Pole Rise",
        tags: &["barber pole", "endless", "feedback"],
        params: &[
            ("shift", 4.0),
            ("feedback", 0.75),
            ("delay", 40.0),
            ("mix", 0.6),
        ],
    },
    Preset {
        name: "Falling Spiral Echo",
        tags: &["echo", "feedback", "spiral", "dub"],
        params: &[
            ("shift", -60.0),
            ("feedback", 0.7),
            ("delay", 250.0),
            ("mix", 0.4),
        ],
    },
    Preset {
        name: "Warble Sweep",
        tags: &["lfo", "sweep", "sci-fi"],
        params: &[
            ("shift", 0.0),
            ("lfo_rate", 0.2),
            ("lfo_depth", 300.0),
            ("output", 2.0),
            ("mix", 0.6),
        ],
    },
];

/// Olli Niemitalo's 90-degree allpass pair (coefficients squared into the z^-2 sections):
/// the two chains' outputs stay within about a degree of quadrature from ~20 Hz to ~20 kHz
/// at 44.1/48 kHz. The second chain is read one sample later.
const HILBERT_A: [f32; 4] = [0.479_400_86, 0.876_218_6, 0.976_597_6, 0.997_499_2];
const HILBERT_B: [f32; 4] = [0.161_758_5, 0.733_028_7, 0.945_349_7, 0.990_599_2];
const MAX_DELAY_S: f32 = 0.5;

/// Four second-order (z^-2) allpass sections.
#[derive(Default, Clone)]
struct Chain {
    x1: [f32; 4],
    x2: [f32; 4],
    y1: [f32; 4],
    y2: [f32; 4],
}

impl Chain {
    #[inline]
    fn process(&mut self, mut x: f32, coefs: &[f32; 4]) -> f32 {
        for (k, a) in coefs.iter().enumerate() {
            let y = a * (x + self.y2[k]) - self.x2[k];
            self.x2[k] = self.x1[k];
            self.x1[k] = x;
            self.y2[k] = self.y1[k];
            self.y1[k] = y;
            x = y;
        }
        x
    }
}

/// Analytic-signal splitter: returns (real, imaginary) 90 degrees apart.
#[derive(Default, Clone)]
struct Hilbert {
    a: Chain,
    b: Chain,
    a_prev: f32,
}

impl Hilbert {
    #[inline]
    fn process(&mut self, x: f32) -> (f32, f32) {
        let re = self.a_prev;
        self.a_prev = self.a.process(x, &HILBERT_A);
        let im = self.b.process(x, &HILBERT_B);
        (re, im)
    }
}

/// One channel's shifter: input high-pass, Hilbert pair, feedback line.
struct Channel {
    hp: OnePole,
    hilbert: Hilbert,
    line: DelayLine,
}

impl Channel {
    fn new(sr: f32) -> Self {
        Self {
            hp: OnePole::new(20.0, sr),
            hilbert: Hilbert::default(),
            line: DelayLine::with_seconds(MAX_DELAY_S, sr),
        }
    }

    fn clear(&mut self) {
        self.hp.reset();
        self.hilbert = Hilbert::default();
        self.line.clear();
    }
}

pub struct FreqShift {
    sr: f32,
    shift: f32,
    fine: f32,
    output: usize,
    lfo_depth: f32,
    feedback: f32,
    mix: f32,
    hz: Smoother,
    delay: Smoother,
    lfo: Lfo,
    phase: f32,
    ch: [Channel; 2],
}

impl FreqShift {
    pub fn new(sample_rate: f32) -> Self {
        let mut f = Self {
            sr: sample_rate,
            shift: 5.0,
            fine: 0.0,
            output: 0,
            lfo_depth: 0.0,
            feedback: 0.0,
            mix: 1.0,
            hz: Smoother::new(5.0, 15.0, sample_rate),
            delay: Smoother::new(20.0, 60.0, sample_rate),
            lfo: Lfo::new(LfoShape::Sine),
            phase: 0.0,
            ch: [Channel::new(sample_rate), Channel::new(sample_rate)],
        };
        f.lfo.set_rate(0.5, sample_rate);
        f
    }

    fn update_shift(&mut self) {
        self.hz.target = self.shift + self.fine;
    }

    /// Shifts one channel's sample; returns (up, down).
    #[inline]
    fn shift(c: &mut Channel, x: f32, fb: f32, delay: f32, cos: f32, sin: f32, up: bool) -> f32 {
        let back = c.line.read(delay);
        let x = c.hp.highpass(x) + fb * back;
        let (re, im) = c.hilbert.process(x);
        // The second chain lags the first by 90 degrees, so adding its product shifts up.
        let y = if up {
            re * cos + im * sin
        } else {
            re * cos - im * sin
        };
        // Keep a runaway spiral round instead of hard.
        c.line.write(tanh_fast(y));
        y
    }
}

impl Effect for FreqShift {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_param(&mut self, id: &str, value: f32) {
        match id {
            "shift" => self.shift = value.clamp(-2_000.0, 2_000.0),
            "fine" => self.fine = value.clamp(-20.0, 20.0),
            "output" => self.output = value.round().clamp(0.0, 2.0) as usize,
            "lfo_rate" => self.lfo.set_rate(value.clamp(0.01, 10.0), self.sr),
            "lfo_depth" => self.lfo_depth = value.clamp(0.0, 500.0),
            "feedback" => self.feedback = value.clamp(0.0, 0.95),
            "delay" => self.delay.target = value.clamp(1.0, 500.0),
            "mix" => self.mix = value.clamp(0.0, 1.0),
            _ => return,
        }
        self.update_shift();
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let ms = self.sr * 0.001;
        let fb = self.feedback;
        let mix = self.mix;
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let hz = self.hz.next() + self.lfo.next() * self.lfo_depth;
            let delay = self.delay.next() * ms;
            self.phase += hz / self.sr;
            self.phase -= self.phase.floor();
            let (sin, cos) = (self.phase * TAU).sin_cos();
            let (dl, dr) = (*l, *r);
            let [a, b] = &mut self.ch;
            let (wl, wr) = match self.output {
                0 => (
                    Self::shift(a, dl, fb, delay, cos, sin, true),
                    Self::shift(b, dr, fb, delay, cos, sin, true),
                ),
                1 => (
                    Self::shift(a, dl, fb, delay, cos, sin, false),
                    Self::shift(b, dr, fb, delay, cos, sin, false),
                ),
                _ => {
                    let m = 0.5 * (dl + dr);
                    (
                        Self::shift(a, m, fb, delay, cos, sin, true),
                        Self::shift(b, m, fb, delay, cos, sin, false),
                    )
                }
            };
            *l = dl + (wl - dl) * mix;
            *r = dr + (wr - dr) * mix;
        }
    }

    fn reset(&mut self) {
        for c in &mut self.ch {
            c.clear();
        }
        self.phase = 0.0;
        self.lfo.set_phase(0.0);
        self.hz.snap();
        self.delay.snap();
    }

    fn presets(&self) -> &'static [Preset] {
        PRESETS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    fn sine(n: usize, hz: f32, amp: f32) -> Vec<f32> {
        (0..n)
            .map(|i| (i as f32 * hz * TAU / SR).sin() * amp)
            .collect()
    }

    /// Magnitude of `y` at `hz` (single-bin DFT).
    fn bin(y: &[f32], hz: f32) -> f32 {
        let (mut s, mut c) = (0.0f64, 0.0f64);
        for (i, v) in y.iter().enumerate() {
            let ph = i as f64 * hz as f64 * std::f64::consts::TAU / SR as f64;
            s += *v as f64 * ph.sin();
            c += *v as f64 * ph.cos();
        }
        ((s * s + c * c).sqrt() * 2.0 / y.len() as f64) as f32
    }

    fn shifted(output: f32, shift: f32, hz: f32) -> (Vec<f32>, Vec<f32>) {
        let mut f = FreqShift::new(SR);
        f.set_param("shift", shift);
        f.set_param("output", output);
        f.reset();
        let mut l = sine(24_000, hz, 0.5);
        let mut r = l.clone();
        f.process(&mut l, &mut r);
        (l[4_800..].to_vec(), r[4_800..].to_vec())
    }

    #[test]
    fn up_and_down_move_a_tone_by_the_shift_without_its_mirror() {
        for hz in [100.0, 1_000.0, 8_000.0] {
            let (up, _) = shifted(0.0, 200.0, hz);
            let (target, mirror) = (bin(&up, hz + 200.0), bin(&up, hz - 200.0));
            assert!(target > 0.45, "{hz} up: {target}");
            assert!(mirror < 0.02 && bin(&up, hz) < 0.02, "{hz} leaks {mirror}");
            let (down, _) = shifted(1.0, 200.0, hz);
            assert!(bin(&down, hz - 200.0) > 0.45, "{hz} down");
            assert!(bin(&down, hz + 200.0) < 0.02, "{hz} down mirror");
        }
        // Up / Down puts one sideband on each side.
        let (l, r) = shifted(2.0, 300.0, 1_000.0);
        assert!(bin(&l, 1_300.0) > 0.45 && bin(&l, 700.0) < 0.02);
        assert!(bin(&r, 700.0) > 0.45 && bin(&r, 1_300.0) < 0.02);
        // A negative shift turns Up into Down.
        let (up, _) = shifted(0.0, -150.0, 1_000.0);
        assert!(bin(&up, 850.0) > 0.45);
    }

    #[test]
    fn presets_in_range_and_bounded_with_feedback() {
        for p in PRESETS {
            let mut f = FreqShift::new(SR);
            for (id, v) in p.params {
                let info = INFO.params.iter().find(|i| i.id == *id).expect(id);
                assert!(*v >= info.min && *v <= info.max, "{} {id}", p.name);
                f.set_param(id, *v);
            }
            let mut l = sine(48_000, 220.0, 0.9);
            let mut r = l.clone();
            f.process(&mut l, &mut r);
            assert!(
                l.iter().chain(&r).all(|x| x.is_finite() && x.abs() < 4.0),
                "{}",
                p.name
            );
        }
        // Maximum feedback on the shortest delay stays bounded, and reset clears the loop.
        let mut f = FreqShift::new(SR);
        f.set_param("feedback", 0.95);
        f.set_param("delay", 1.0);
        f.set_param("shift", 2_000.0);
        let mut l = sine(48_000, 3_000.0, 1.0);
        let mut r = l.clone();
        f.process(&mut l, &mut r);
        assert!(l.iter().chain(&r).all(|x| x.is_finite() && x.abs() < 25.0));
        f.reset();
        let (mut l, mut r) = (vec![0.0; 480], vec![0.0; 480]);
        f.process(&mut l, &mut r);
        assert!(l.iter().chain(&r).all(|x| *x == 0.0));
    }
}
