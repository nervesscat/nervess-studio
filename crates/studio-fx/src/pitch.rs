//! Pitch shifter: the classic dual-tap delay-line shifter. Two read taps sweep through a short
//! window at the rate the pitch ratio asks for, half a window apart, and each fades in and out
//! with a Hann window so one is always at full level while the other jumps back. No formant
//! correction: voices shifted up sound small, shifted down sound big, as on the old boxes.
//!
//! The taps sit half a window behind the input on average, so the wet signal is that late. The
//! dry path is delayed to match and [`Effect::latency`] reports that delay, so the mix stays
//! phase-coherent and the host can line the track up.

use studio_device::{DeviceInfo, DeviceRole, Effect, ParamInfo, Preset, Unit};
use studio_dsp::{DelayLine, Smoother};

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "fx.pitch",
    name: "Pitch Shifter",
    role: DeviceRole::Effect,
    category: "Pitch",
    description: "Dual-tap crossfading pitch shifter: up to two octaves either way, fine cents, \
                  stereo detune for doubling, feedback for rising or falling cascades. No \
                  formant correction, for chipmunks and giants.",
    params: &[
        ParamInfo::new("semitones", "Pitch", -24.0, 24.0, 0.0, Unit::Semitones),
        ParamInfo::new("cents", "Fine", -100.0, 100.0, 0.0, Unit::Cents),
        ParamInfo::new("spread", "Detune Spread", 0.0, 50.0, 0.0, Unit::Cents).group("Stereo"),
        ParamInfo::new("window", "Window", 10.0, 200.0, 60.0, Unit::Ms).group("Grain"),
        ParamInfo::new("feedback", "Feedback", 0.0, 0.9, 0.0, Unit::Normal),
        ParamInfo::new("mix", "Mix", 0.0, 1.0, 1.0, Unit::Normal),
    ],
};

static PRESETS: &[Preset] = &[
    Preset {
        name: "Octave Up",
        tags: &["octave", "up", "bright", "guitar"],
        params: &[("semitones", 12.0), ("window", 40.0), ("mix", 0.5)],
    },
    Preset {
        name: "Octave Down",
        tags: &["octave", "down", "sub", "bass", "dark"],
        params: &[("semitones", -12.0), ("window", 90.0), ("mix", 0.5)],
    },
    Preset {
        name: "Perfect Fifth",
        tags: &["fifth", "harmony", "interval", "lead"],
        params: &[("semitones", 7.0), ("window", 60.0), ("mix", 0.45)],
    },
    Preset {
        name: "Fourth Below",
        tags: &["fourth", "harmony", "interval", "down"],
        params: &[("semitones", -5.0), ("window", 70.0), ("mix", 0.4)],
    },
    Preset {
        name: "Micro-Detune Doubler",
        tags: &["doubler", "detune", "wide", "vocal", "stereo"],
        params: &[("spread", 18.0), ("window", 35.0), ("mix", 0.5)],
    },
    Preset {
        name: "Chipmunk",
        tags: &["chipmunk", "cartoon", "vocal", "up", "fun"],
        params: &[("semitones", 9.0), ("window", 25.0), ("mix", 1.0)],
    },
    Preset {
        name: "Giant",
        tags: &["giant", "monster", "vocal", "down", "dark"],
        params: &[("semitones", -9.0), ("window", 110.0), ("mix", 1.0)],
    },
    Preset {
        name: "Rising Cascade",
        tags: &["cascade", "feedback", "riser", "fx", "ambient"],
        params: &[
            ("semitones", 12.0),
            ("window", 80.0),
            ("feedback", 0.6),
            ("mix", 0.45),
        ],
    },
    Preset {
        name: "Two Octaves Down",
        tags: &["sub", "down", "drone", "extreme"],
        params: &[("semitones", -24.0), ("window", 150.0), ("mix", 0.5)],
    },
    Preset {
        name: "Wide Quarter-Tone",
        tags: &["detune", "wide", "dissonant", "stereo", "lofi"],
        params: &[("cents", 50.0), ("spread", 30.0), ("mix", 0.5)],
    },
];

const MAX_WINDOW_MS: f32 = 200.0;
/// Taps never read closer to the input than this, so cubic reads stay inside written samples.
const MIN_DELAY: f32 = 2.0;

struct Channel {
    line: DelayLine,
    dry: DelayLine,
    /// 0..1 position of tap A through the window; tap B runs half a window behind.
    phase: f32,
    fb: f32,
}

impl Channel {
    fn new(sr: f32) -> Self {
        let max = MAX_WINDOW_MS * 0.001 * sr;
        Self {
            line: DelayLine::new(max.ceil() as usize + 8),
            dry: DelayLine::new((max * 0.5).ceil() as usize + 8),
            phase: 0.5,
            fb: 0.0,
        }
    }

    fn clear(&mut self) {
        self.line.clear();
        self.dry.clear();
        // Tap A at the middle of the window at full level: unshifted, the output is a clean delay.
        self.phase = 0.5;
        self.fb = 0.0;
    }
}

#[inline]
fn soft_clip(x: f32) -> f32 {
    let x = x.clamp(-3.0, 3.0);
    x * (27.0 + x * x) / (27.0 + 9.0 * x * x)
}

/// Hann window over 0..1; two copies half a period apart sum to exactly 1.
#[inline]
fn hann(p: f32) -> f32 {
    let s = (std::f32::consts::PI * p).sin();
    s * s
}

pub struct PitchShifter {
    sr: f32,
    semitones: f32,
    cents: f32,
    spread: f32,
    window_ms: f32,
    feedback: f32,
    mix: f32,
    /// Pitch ratio per channel.
    ratio: [f32; 2],
    window: Smoother,
    ch: [Channel; 2],
}

impl PitchShifter {
    pub fn new(sample_rate: f32) -> Self {
        let mut p = Self {
            sr: sample_rate,
            semitones: 0.0,
            cents: 0.0,
            spread: 0.0,
            window_ms: 60.0,
            feedback: 0.0,
            mix: 1.0,
            ratio: [1.0; 2],
            window: Smoother::new(60.0 * 0.001 * sample_rate, 30.0, sample_rate),
            ch: [Channel::new(sample_rate), Channel::new(sample_rate)],
        };
        p.update();
        p
    }

    fn update(&mut self) {
        let base = self.semitones * 100.0 + self.cents;
        let half = self.spread * 0.5;
        self.ratio = [
            ((base - half) / 1200.0).exp2(),
            ((base + half) / 1200.0).exp2(),
        ];
        self.window.target = self.window_ms * 0.001 * self.sr;
    }

    fn latency_samples(&self) -> usize {
        // Taps are read before the write, so they sit one sample further back than their delay.
        (self.window.target * 0.5 + MIN_DELAY).round() as usize + 1
    }
}

impl Effect for PitchShifter {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_param(&mut self, id: &str, value: f32) {
        match id {
            "semitones" => self.semitones = value.clamp(-24.0, 24.0),
            "cents" => self.cents = value.clamp(-100.0, 100.0),
            "spread" => self.spread = value.clamp(0.0, 50.0),
            "window" => self.window_ms = value.clamp(10.0, MAX_WINDOW_MS),
            "feedback" => self.feedback = value.clamp(0.0, 0.9),
            "mix" => self.mix = value.clamp(0.0, 1.0),
            _ => return,
        }
        self.update();
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let lat = self.latency_samples();
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let w = self.window.next();
            let inv_w = 1.0 / w;
            for (k, x) in [l, r].into_iter().enumerate() {
                let c = &mut self.ch[k];
                let input = *x;
                // The delay shrinks by (ratio - 1) samples per sample: the phase walks through
                // the window at that rate, wrapping where its Hann gain is zero.
                let mut p = c.phase + (1.0 - self.ratio[k]) * inv_w;
                p -= p.floor();
                c.phase = p;
                let q = if p >= 0.5 { p - 0.5 } else { p + 0.5 };
                let a = c.line.read_cubic(MIN_DELAY + p * w);
                let b = c.line.read_cubic(MIN_DELAY + q * w);
                let wet = a * hann(p) + b * hann(q);
                // Clip only the recirculation, so the shifted signal itself stays clean.
                c.line.write(input + soft_clip(wet * self.feedback));
                c.dry.write(input);
                let dry = c.dry.tap(lat);
                *x = dry * (1.0 - self.mix) + wet * self.mix;
            }
        }
    }

    fn reset(&mut self) {
        self.window.snap();
        for c in &mut self.ch {
            c.clear();
        }
    }

    fn latency(&self) -> usize {
        self.latency_samples()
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
            .map(|i| (i as f32 * hz * studio_dsp::TAU / SR).sin() * 0.5)
            .collect()
    }

    /// Zero crossings per second of the second half of a buffer: a rough frequency estimate.
    fn freq(x: &[f32]) -> f32 {
        let s = &x[x.len() / 2..];
        let crossings = s.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
        crossings as f32 * SR / s.len() as f32
    }

    #[test]
    fn presets_in_range() {
        for p in PRESETS {
            for (id, v) in p.params {
                let info = INFO.params.iter().find(|i| i.id == *id).expect(id);
                assert!(*v >= info.min && *v <= info.max, "{} {id}", p.name);
            }
        }
    }

    #[test]
    fn shifts_by_the_interval_asked() {
        for (semis, want) in [(12.0, 880.0), (-12.0, 220.0), (7.0, 440.0 * 1.4983)] {
            let mut p = PitchShifter::new(SR);
            p.set_param("semitones", semis);
            p.set_param("window", 40.0);
            p.reset();
            let mut l = sine(440.0, 24_000);
            let mut r = l.clone();
            p.process(&mut l, &mut r);
            let f = freq(&l);
            assert!(
                (f / want - 1.0).abs() < 0.03,
                "{semis} st: {f} Hz, want {want}"
            );
            assert!(l.iter().chain(&r).all(|x| x.is_finite() && x.abs() < 1.0));
        }
    }

    #[test]
    fn unshifted_is_a_clean_delay_of_the_reported_latency() {
        let mut p = PitchShifter::new(SR);
        p.reset();
        let lat = p.latency();
        assert_eq!(lat, (0.03 * SR + MIN_DELAY) as usize + 1);
        let input = sine(300.0, 9_600);
        let mut l = input.clone();
        let mut r = input.clone();
        p.process(&mut l, &mut r);
        for i in lat + 10..input.len() {
            assert!((l[i] - input[i - lat]).abs() < 1e-3, "sample {i}");
        }
        // Half wet, the dry is delayed to match: no comb filtering, the level holds.
        p.set_param("mix", 0.5);
        p.reset();
        let mut l = input.clone();
        let mut r = input.clone();
        p.process(&mut l, &mut r);
        let peak = l[4_800..].iter().fold(0f32, |m, x| m.max(x.abs()));
        assert!((peak - 0.5).abs() < 0.01, "peak {peak}");
    }

    #[test]
    fn spread_detunes_the_sides_and_feedback_tail_decays() {
        let mut p = PitchShifter::new(SR);
        p.set_param("spread", 50.0);
        p.set_param("feedback", 0.9);
        p.set_param("semitones", 12.0);
        p.reset();
        let mut l = sine(440.0, 24_000);
        let mut r = l.clone();
        p.process(&mut l, &mut r);
        assert!(l.iter().chain(&r).all(|x| x.is_finite() && x.abs() < 4.0));
        let diff = l
            .iter()
            .zip(&r)
            .fold(0f32, |m, (a, b)| m.max((a - b).abs()));
        assert!(diff > 0.05, "sides identical");
        p.set_param("feedback", 0.5);
        let mut l = vec![0.0; 24_000];
        let mut r = vec![0.0; 24_000];
        p.process(&mut l, &mut r);
        let tail = l[20_000..].iter().fold(0f32, |m, x| m.max(x.abs()));
        assert!(tail < 1e-3, "tail {tail}");
        p.reset();
        let mut l = vec![0.0; 512];
        let mut r = vec![0.0; 512];
        p.process(&mut l, &mut r);
        assert!(l.iter().chain(&r).all(|x| *x == 0.0));
    }
}
