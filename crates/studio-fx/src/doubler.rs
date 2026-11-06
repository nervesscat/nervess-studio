//! Doubler: the second take nobody sang. Each side gets a copy of the input a few tens of ms
//! late, with the delay wandering at random like a varispeed tape machine (artificial double
//! tracking, as the Abbey Road engineers did it) and, optionally, pitched a few cents away
//! (the micro-pitch-shift trick of the 80s digital boxes): left flat, right sharp. The dry
//! signal stays where it is; the doubles are mixed under it, panned apart, darkened by Tone.
//!
//! The detune is a two-tap crossfading delay-ramp shifter per side: two taps half a window
//! apart sweep through a 40 ms window at the rate that bends the pitch, each faded in and
//! out with a sine-squared window so they always sum to one.

use studio_device::{DeviceInfo, DeviceRole, Effect, ParamInfo, Preset, Unit};
use studio_dsp::{DelayLine, Drift, OnePole, Smoother};

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "fx.doubler",
    name: "Doubler",
    role: DeviceRole::Effect,
    category: "Modulation",
    description: "ADT and micro-shift doubler: a late copy per side with tape-like random drift \
                  and an optional few-cents detune, panned apart under the dry signal. Vocals, \
                  guitars, synth leads.",
    params: &[
        ParamInfo::new("delay", "Delay", 5.0, 60.0, 22.0, Unit::Ms),
        ParamInfo::new("offset", "L/R Offset", 0.0, 20.0, 6.0, Unit::Ms),
        ParamInfo::new("drift", "Drift", 0.0, 1.0, 0.4, Unit::Normal).group("Tape"),
        ParamInfo::new("drift_rate", "Drift Rate", 0.1, 5.0, 1.2, Unit::Hz).group("Tape"),
        ParamInfo::new("detune", "Detune", 0.0, 30.0, 0.0, Unit::Cents).group("Shift"),
        ParamInfo::new("spread", "Spread", 0.0, 1.0, 0.8, Unit::Normal),
        ParamInfo::new("tone", "Tone", 2_000.0, 20_000.0, 12_000.0, Unit::Hz),
        ParamInfo::new("level", "Double Level", 0.0, 1.0, 0.7, Unit::Normal),
        ParamInfo::new("dry", "Dry", 0.0, 1.0, 1.0, Unit::Toggle),
    ],
};

static PRESETS: &[Preset] = &[
    Preset {
        name: "Tape ADT",
        tags: &["adt", "vocal", "60s", "tape"],
        params: &[],
    },
    Preset {
        name: "Tight Vocal Double",
        tags: &["vocal", "tight", "subtle"],
        params: &[
            ("delay", 14.0),
            ("offset", 3.0),
            ("drift", 0.3),
            ("level", 0.55),
        ],
    },
    Preset {
        name: "Micro Shift",
        tags: &["micro shift", "80s", "wide", "vocal"],
        params: &[
            ("detune", 9.0),
            ("drift", 0.0),
            ("delay", 12.0),
            ("offset", 4.0),
        ],
    },
    Preset {
        name: "Wide Guitar Wall",
        tags: &["guitar", "wide", "rock"],
        params: &[
            ("delay", 28.0),
            ("offset", 10.0),
            ("drift", 0.5),
            ("detune", 6.0),
            ("spread", 1.0),
            ("level", 0.8),
        ],
    },
    Preset {
        name: "Lead Thickener",
        tags: &["synth", "lead", "detune"],
        params: &[
            ("detune", 14.0),
            ("drift", 0.2),
            ("delay", 18.0),
            ("tone", 9_000.0),
        ],
    },
    Preset {
        name: "Slapback Double",
        tags: &["slap", "rockabilly", "vocal"],
        params: &[
            ("delay", 55.0),
            ("offset", 0.0),
            ("drift", 0.2),
            ("spread", 0.3),
            ("level", 0.6),
        ],
    },
    Preset {
        name: "Wobbly Tape Twin",
        tags: &["lofi", "wobbly", "tape"],
        params: &[
            ("drift", 1.0),
            ("drift_rate", 3.0),
            ("tone", 6_000.0),
            ("level", 0.75),
        ],
    },
    Preset {
        name: "Doubles Only (Send)",
        tags: &["send", "aux", "wet"],
        params: &[("dry", 0.0), ("level", 1.0), ("detune", 7.0)],
    },
];

/// Peak delay excursion at full drift, either way.
const DRIFT_MS: f32 = 1.5;
/// The pitch shifter's window: each tap sweeps this much delay before it hands over.
const WINDOW_MS: f32 = 40.0;
const MAX_DELAY_S: f32 = 0.15;

/// One side's double: delay line, drift, pitch-shifter phase, tone filter.
struct Voice {
    line: DelayLine,
    drift: Drift,
    seed: u32,
    phase: f32,
    tone: OnePole,
}

impl Voice {
    fn new(seed: u32, sr: f32) -> Self {
        Self {
            line: DelayLine::with_seconds(MAX_DELAY_S, sr),
            drift: Drift::new(seed),
            seed,
            phase: 0.0,
            tone: OnePole::new(12_000.0, sr),
        }
    }

    fn clear(&mut self, drift_rate: f32, sr: f32) {
        self.line.clear();
        self.drift = Drift::new(self.seed);
        self.drift.set_rate(drift_rate, sr);
        self.phase = 0.0;
        self.tone.reset();
    }

    /// Writes `x` and returns the double: `base` samples late plus drift, blended by `shift`
    /// (0..1) into the pitch-shifted read, whose window phase advances by `step` per sample.
    #[inline]
    fn process(
        &mut self,
        x: f32,
        base: f32,
        drift: f32,
        step: f32,
        shift: f32,
        window: f32,
    ) -> f32 {
        self.line.write(x);
        let d = base + drift * self.drift.next();
        let plain = self.line.read_cubic(d);
        let y = if shift <= 1e-5 {
            self.phase = 0.0;
            plain
        } else {
            self.phase = studio_dsp::math::wrap01(self.phase + step);
            let p2 = studio_dsp::math::wrap01(self.phase + 0.5);
            let g1 = (std::f32::consts::PI * self.phase).sin();
            let g2 = (std::f32::consts::PI * p2).sin();
            let shifted = g1 * g1 * self.line.read_cubic(d + self.phase * window)
                + g2 * g2 * self.line.read_cubic(d + p2 * window);
            plain + (shifted - plain) * shift
        };
        self.tone.lowpass(y)
    }
}

pub struct Doubler {
    sr: f32,
    drift_rate: f32,
    detune: f32,
    spread: f32,
    dry: bool,
    delay: Smoother,
    offset: Smoother,
    drift: Smoother,
    level: Smoother,
    /// Fades between the plain and the pitch-shifted reads as detune leaves or reaches 0.
    shift: Smoother,
    v: [Voice; 2],
}

impl Doubler {
    pub fn new(sample_rate: f32) -> Self {
        let mut d = Self {
            sr: sample_rate,
            drift_rate: 1.2,
            detune: 0.0,
            spread: 0.8,
            dry: true,
            delay: Smoother::new(22.0, 50.0, sample_rate),
            offset: Smoother::new(6.0, 50.0, sample_rate),
            drift: Smoother::new(0.4, 50.0, sample_rate),
            level: Smoother::new(0.7, 20.0, sample_rate),
            shift: Smoother::new(0.0, 15.0, sample_rate),
            v: [
                Voice::new(0x2545_F491, sample_rate),
                Voice::new(0x9E37_79B9, sample_rate),
            ],
        };
        d.reset();
        d
    }

    /// Window-phase step per sample for a shift of `cents` (positive is sharp).
    fn step(&self, cents: f32) -> f32 {
        let ratio = (cents / 1_200.0).exp2();
        // A tap's delay grows by (1 - ratio) samples per sample: shorter delay is sharper.
        (1.0 - ratio) / (WINDOW_MS * 0.001 * self.sr)
    }
}

impl Effect for Doubler {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_param(&mut self, id: &str, value: f32) {
        match id {
            "delay" => self.delay.target = value.clamp(5.0, 60.0),
            "offset" => self.offset.target = value.clamp(0.0, 20.0),
            "drift" => self.drift.target = value.clamp(0.0, 1.0),
            "drift_rate" => {
                self.drift_rate = value.clamp(0.1, 5.0);
                for v in &mut self.v {
                    v.drift.set_rate(self.drift_rate, self.sr);
                }
            }
            "detune" => {
                self.detune = value.clamp(0.0, 30.0);
                self.shift.target = if self.detune > 0.0 { 1.0 } else { 0.0 };
            }
            "spread" => self.spread = value.clamp(0.0, 1.0),
            "tone" => {
                for v in &mut self.v {
                    v.tone.set(value.clamp(2_000.0, 20_000.0), self.sr);
                }
            }
            "level" => self.level.target = value.clamp(0.0, 1.0),
            "dry" => self.dry = value >= 0.5,
            _ => {}
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let ms = self.sr * 0.001;
        let window = WINDOW_MS * ms;
        let (step_l, step_r) = (self.step(-self.detune), self.step(self.detune));
        // Spread pans the left double from centre to hard left, the right one to hard right.
        let keep = 0.5 + 0.5 * self.spread;
        let cross = 1.0 - keep;
        let dry = if self.dry { 1.0 } else { 0.0 };
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let base = self.delay.next() * ms;
            let off = self.offset.next() * ms;
            let drift = self.drift.next() * DRIFT_MS * ms;
            let g = self.level.next();
            let shift = self.shift.next();
            let [a, b] = &mut self.v;
            let dl = a.process(*l, base, drift, step_l, shift, window);
            let dr = b.process(*r, base + off, drift, step_r, shift, window);
            let (wl, wr) = (dl * keep + dr * cross, dr * keep + dl * cross);
            *l = *l * dry + g * wl;
            *r = *r * dry + g * wr;
        }
    }

    fn reset(&mut self) {
        let (rate, sr) = (self.drift_rate, self.sr);
        for v in &mut self.v {
            v.clear(rate, sr);
        }
        self.delay.snap();
        self.offset.snap();
        self.drift.snap();
        self.level.snap();
        self.shift.snap();
    }

    fn presets(&self) -> &'static [Preset] {
        PRESETS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    fn sine(n: usize, hz: f32) -> Vec<f32> {
        (0..n)
            .map(|i| (i as f32 * hz * studio_dsp::TAU / SR).sin() * 0.5)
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

    #[test]
    fn presets_in_range_bounded_and_the_tail_ends() {
        for p in PRESETS {
            let mut d = Doubler::new(SR);
            for (id, v) in p.params {
                let info = INFO.params.iter().find(|i| i.id == *id).expect(id);
                assert!(*v >= info.min && *v <= info.max, "{} {id}", p.name);
                d.set_param(id, *v);
            }
            d.reset();
            let mut l = sine(24_000, 330.0);
            let mut r = l.clone();
            d.process(&mut l, &mut r);
            let rms = (l.iter().map(|x| x * x).sum::<f32>() / 24e3).sqrt();
            assert!(rms > 0.1, "{} is silent: {rms}", p.name);
            assert!(l.iter().chain(&r).all(|x| x.is_finite() && x.abs() < 1.5));
            let (mut l, mut r) = (vec![0.0; 9_600], vec![0.0; 9_600]);
            d.process(&mut l, &mut r);
            let tail = l[7_200..]
                .iter()
                .chain(&r[7_200..])
                .fold(0f32, |m, x| m.max(x.abs()));
            assert!(tail < 1e-4, "{} tail {tail}", p.name);
        }
    }

    #[test]
    fn without_drift_or_detune_the_doubles_are_plain_delays() {
        let mut d = Doubler::new(SR);
        for (id, v) in [
            ("drift", 0.0),
            ("dry", 0.0),
            ("level", 1.0),
            ("spread", 1.0),
            ("delay", 10.0),
            ("offset", 5.0),
            ("tone", 20_000.0),
        ] {
            d.set_param(id, v);
        }
        d.reset();
        let (mut l, mut r) = (vec![0.0; 2_400], vec![0.0; 2_400]);
        l[0] = 1.0;
        r[0] = 1.0;
        d.process(&mut l, &mut r);
        let peak_at = |x: &[f32]| {
            (0..x.len())
                .max_by(|a, b| x[*a].abs().total_cmp(&x[*b].abs()))
                .unwrap()
        };
        assert_eq!(peak_at(&l), 480);
        assert_eq!(peak_at(&r), 720);
    }

    #[test]
    fn detune_flattens_the_left_double_and_sharpens_the_right() {
        let mut d = Doubler::new(SR);
        for (id, v) in [
            ("drift", 0.0),
            ("dry", 0.0),
            ("level", 1.0),
            ("spread", 1.0),
            ("detune", 25.0),
            ("tone", 20_000.0),
        ] {
            d.set_param(id, v);
        }
        d.reset();
        let mut l = sine(48_000, 1_000.0);
        let mut r = l.clone();
        d.process(&mut l, &mut r);
        let (l, r) = (&l[9_600..], &r[9_600..]);
        let flat = 1_000.0 * (-25.0f32 / 1_200.0).exp2();
        let sharp = 1_000.0 * (25.0f32 / 1_200.0).exp2();
        assert!(bin(l, flat) > 3.0 * bin(l, 1_000.0), "left not flat");
        assert!(bin(r, sharp) > 3.0 * bin(r, 1_000.0), "right not sharp");
        assert!(bin(l, flat) > 0.3 && bin(r, sharp) > 0.3);
    }
}
