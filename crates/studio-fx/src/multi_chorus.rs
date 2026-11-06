//! Multi-voice chorus: the modern, clean, lush chorus of the digital rack era. Two to eight
//! taps on one delay line, each swept by its own sine LFO, their phases spread evenly round
//! the cycle and their rates fanned apart a little so they never fall back in step, their
//! centre delays staggered, and the voices panned across the stereo field. Feedback, a low
//! cut that keeps the bass out of the swirl and a high cut finish it. Voices fade in and out
//! when their number changes, so switching from 3 to 6 never clicks.

use studio_device::{DeviceInfo, DeviceRole, Effect, ParamInfo, Preset, Unit};
use studio_dsp::{DelayLine, Lfo, LfoShape, OnePole, Smoother};

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "fx.multi_chorus",
    name: "Multi Chorus",
    role: DeviceRole::Effect,
    category: "Modulation",
    description: "Clean multi-voice chorus: 2 to 8 voices with staggered delays, fanned rates \
                  and stereo spread, feedback, low and high cut. From subtle doubling to huge \
                  pads and 12-string shimmer.",
    params: &[
        ParamInfo::choice("voices", "Voices", &["2", "3", "4", "5", "6", "7", "8"], 1),
        ParamInfo::new("rate", "Rate", 0.05, 5.0, 0.6, Unit::Hz),
        ParamInfo::new("depth", "Depth", 0.0, 1.0, 0.4, Unit::Normal),
        ParamInfo::new("delay", "Delay", 4.0, 30.0, 10.0, Unit::Ms),
        ParamInfo::new("rate_spread", "Rate Spread", 0.0, 1.0, 0.3, Unit::Normal),
        ParamInfo::new("width", "Width", 0.0, 1.0, 1.0, Unit::Normal),
        ParamInfo::new("feedback", "Feedback", 0.0, 0.7, 0.0, Unit::Normal).group("Tone"),
        ParamInfo::new("low_cut", "Low Cut", 20.0, 1_000.0, 150.0, Unit::Hz).group("Tone"),
        ParamInfo::new(
            "high_cut",
            "High Cut",
            2_000.0,
            20_000.0,
            12_000.0,
            Unit::Hz,
        )
        .group("Tone"),
        ParamInfo::new("mix", "Mix", 0.0, 1.0, 0.5, Unit::Normal),
    ],
};

static PRESETS: &[Preset] = &[
    Preset {
        name: "Three-Voice Classic",
        tags: &["classic", "clean", "guitar", "keys"],
        params: &[],
    },
    Preset {
        name: "Subtle Doubling",
        tags: &["subtle", "vocal", "mix"],
        params: &[
            ("voices", 0.0),
            ("rate", 0.3),
            ("depth", 0.2),
            ("delay", 14.0),
            ("mix", 0.3),
        ],
    },
    Preset {
        name: "Huge Pad",
        tags: &["pad", "lush", "wide", "synth"],
        params: &[
            ("voices", 6.0),
            ("rate", 0.35),
            ("depth", 0.7),
            ("delay", 18.0),
            ("rate_spread", 0.6),
            ("mix", 0.6),
        ],
    },
    Preset {
        name: "12-String Shimmer",
        tags: &["guitar", "12-string", "bright"],
        params: &[
            ("voices", 2.0),
            ("rate", 1.6),
            ("depth", 0.25),
            ("delay", 6.0),
            ("low_cut", 400.0),
            ("high_cut", 16_000.0),
            ("mix", 0.45),
        ],
    },
    Preset {
        name: "80s Rack Chorus",
        tags: &["80s", "rack", "guitar", "clean"],
        params: &[
            ("voices", 1.0),
            ("rate", 0.9),
            ("depth", 0.55),
            ("delay", 8.0),
            ("feedback", 0.2),
            ("high_cut", 9_000.0),
        ],
    },
    Preset {
        name: "Bass Safe Chorus",
        tags: &["bass", "mono-safe", "subtle"],
        params: &[
            ("voices", 0.0),
            ("rate", 0.5),
            ("depth", 0.35),
            ("low_cut", 350.0),
            ("width", 0.6),
            ("mix", 0.45),
        ],
    },
    Preset {
        name: "Choir of Eight",
        tags: &["choir", "vocal", "huge", "ensemble"],
        params: &[
            ("voices", 6.0),
            ("rate", 0.8),
            ("depth", 0.5),
            ("delay", 24.0),
            ("rate_spread", 1.0),
            ("mix", 0.55),
        ],
    },
    Preset {
        name: "Metallic Swirl",
        tags: &["metallic", "feedback", "sound design"],
        params: &[
            ("voices", 3.0),
            ("rate", 2.5),
            ("depth", 0.6),
            ("delay", 5.0),
            ("feedback", 0.6),
            ("mix", 0.5),
        ],
    },
];

const MAX_VOICES: usize = 8;
const MAX_DELAY_MS: f32 = 60.0;
/// Each voice's place (-1..1): its pan, its delay stagger and its rate fan all follow it. The
/// first voices take the extremes and the centre, later ones fill in, so any count is spread
/// and a voice never moves when the count changes.
const POSITIONS: [f32; MAX_VOICES] = [-1.0, 1.0, 0.0, -0.5, 0.5, -0.75, 0.75, -0.25];
/// How far the voices' centre delays are staggered around the set delay (fraction of it).
const STAGGER: f32 = 0.35;

pub struct MultiChorus {
    sr: f32,
    voices: usize,
    rate: f32,
    rate_spread: f32,
    width: f32,
    feedback: f32,
    mix: f32,
    delay: Smoother,
    depth: Smoother,
    lfos: [Lfo; MAX_VOICES],
    on: [Smoother; MAX_VOICES],
    pans: [(f32, f32); MAX_VOICES],
    line: DelayLine,
    low_cut: OnePole,
    high_cut: [OnePole; 2],
    last: f32,
}

impl MultiChorus {
    pub fn new(sample_rate: f32) -> Self {
        let mut c = Self {
            sr: sample_rate,
            voices: 3,
            rate: 0.6,
            rate_spread: 0.3,
            width: 1.0,
            feedback: 0.0,
            mix: 0.5,
            delay: Smoother::new(10.0, 60.0, sample_rate),
            depth: Smoother::new(0.4, 30.0, sample_rate),
            lfos: std::array::from_fn(|_| Lfo::new(LfoShape::Sine)),
            on: std::array::from_fn(|_| Smoother::new(0.0, 20.0, sample_rate)),
            pans: [(0.0, 0.0); MAX_VOICES],
            line: DelayLine::with_seconds(MAX_DELAY_MS * 0.001, sample_rate),
            low_cut: OnePole::new(150.0, sample_rate),
            high_cut: [
                OnePole::new(12_000.0, sample_rate),
                OnePole::new(12_000.0, sample_rate),
            ],
            last: 0.0,
        };
        c.layout();
        c.reset();
        c
    }

    /// Sets each voice's rate, pan and whether it plays, from the voice count and spreads.
    fn layout(&mut self) {
        for (i, pos) in POSITIONS.iter().enumerate() {
            let angle = (pos * self.width + 1.0) * std::f32::consts::FRAC_PI_4;
            self.pans[i] = (angle.cos(), angle.sin());
            let fan = 1.0 + 0.4 * self.rate_spread * pos;
            self.lfos[i].set_rate(self.rate * fan, self.sr);
            self.on[i].target = if i < self.voices { 1.0 } else { 0.0 };
        }
    }
}

impl Effect for MultiChorus {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_param(&mut self, id: &str, value: f32) {
        match id {
            "voices" => self.voices = 2 + value.round().clamp(0.0, 6.0) as usize,
            "rate" => self.rate = value.clamp(0.05, 5.0),
            "depth" => self.depth.target = value.clamp(0.0, 1.0),
            "delay" => self.delay.target = value.clamp(4.0, 30.0),
            "rate_spread" => self.rate_spread = value.clamp(0.0, 1.0),
            "width" => self.width = value.clamp(0.0, 1.0),
            "feedback" => self.feedback = value.clamp(0.0, 0.7),
            "low_cut" => self.low_cut.set(value.clamp(20.0, 1_000.0), self.sr),
            "high_cut" => {
                for f in &mut self.high_cut {
                    f.set(value.clamp(2_000.0, 20_000.0), self.sr);
                }
            }
            "mix" => self.mix = value.clamp(0.0, 1.0),
            _ => return,
        }
        self.layout();
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let ms = self.sr * 0.001;
        let n = self.voices;
        let norm = 1.0 / (n as f32).sqrt();
        let fb = self.feedback;
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let centre = self.delay.next();
            let depth = self.depth.next();
            let x = self.low_cut.highpass(0.5 * (*l + *r));
            self.line.write(x + fb * self.last);
            let (mut wl, mut wr, mut sum) = (0.0, 0.0, 0.0);
            for (i, pos) in POSITIONS.iter().enumerate() {
                let m = self.lfos[i].next();
                let g = self.on[i].next();
                if g < 1e-5 {
                    continue;
                }
                // Each voice centres a little earlier or later and sweeps up to most of it.
                let c = centre * (1.0 + STAGGER * pos);
                let d = (c + m * depth * (c - 1.0) * 0.5) * ms;
                let v = self.line.read_cubic(d) * g;
                sum += v;
                wl += v * self.pans[i].0;
                wr += v * self.pans[i].1;
            }
            // Feed back the voices' mean, so the loop gain never passes Feedback (< 1).
            self.last = sum / n as f32;
            let wl = self.high_cut[0].lowpass(wl * norm * std::f32::consts::SQRT_2);
            let wr = self.high_cut[1].lowpass(wr * norm * std::f32::consts::SQRT_2);
            *l += (wl - *l) * self.mix;
            *r += (wr - *r) * self.mix;
        }
    }

    fn reset(&mut self) {
        self.line.clear();
        self.low_cut.reset();
        for f in &mut self.high_cut {
            f.reset();
        }
        self.last = 0.0;
        let n = MAX_VOICES as f32;
        for (i, lfo) in self.lfos.iter_mut().enumerate() {
            lfo.set_phase(i as f32 / n);
        }
        for s in &mut self.on {
            s.snap();
        }
        self.delay.snap();
        self.depth.snap();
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
            .map(|i| (i as f32 * hz * studio_dsp::TAU / SR).sin() * 0.7)
            .collect()
    }

    #[test]
    fn every_voice_count_and_preset_is_wide_bounded_and_ends() {
        let mut setups: Vec<Vec<(&str, f32)>> =
            (0..7).map(|v| vec![("voices", v as f32)]).collect();
        setups.extend(PRESETS.iter().map(|p| p.params.to_vec()));
        for p in PRESETS {
            for (id, v) in p.params {
                let info = INFO.params.iter().find(|i| i.id == *id).expect(id);
                assert!(*v >= info.min && *v <= info.max, "{} {id}", p.name);
            }
        }
        for s in setups {
            let mut c = MultiChorus::new(SR);
            for (id, v) in &s {
                c.set_param(id, *v);
            }
            c.reset();
            let mut l = sine(24_000, 440.0);
            let mut r = l.clone();
            c.process(&mut l, &mut r);
            let side: f32 = l.iter().zip(&r).map(|(a, b)| (a - b).powi(2)).sum::<f32>() / 24e3;
            let rms = (l.iter().map(|x| x * x).sum::<f32>() / 24e3).sqrt();
            assert!(side > 1e-4, "{s:?} is not wide: {side}");
            assert!(rms > 0.1 && rms < 1.0, "{s:?} level {rms}");
            assert!(l.iter().chain(&r).all(|x| x.is_finite() && x.abs() < 2.0));
            let (mut l, mut r) = (vec![0.0; 24_000], vec![0.0; 24_000]);
            c.process(&mut l, &mut r);
            let tail = l[19_200..]
                .iter()
                .chain(&r[19_200..])
                .fold(0f32, |m, x| m.max(x.abs()));
            assert!(tail < 1e-4, "{s:?} tail {tail}");
        }
    }

    #[test]
    fn voices_fade_in_and_out_when_their_number_changes() {
        let mut c = MultiChorus::new(SR);
        c.set_param("voices", 0.0); // 2
        c.reset();
        assert_eq!(c.on.iter().filter(|s| s.value > 0.5).count(), 2);
        c.set_param("voices", 6.0); // 8
        let (mut l, mut r) = (vec![0.0; 48], vec![0.0; 48]);
        c.process(&mut l, &mut r);
        // A millisecond in, the new voices are on their way but not there yet.
        assert!(
            c.on[7].value > 0.0 && c.on[7].value < 0.5,
            "{}",
            c.on[7].value
        );
        let (mut l, mut r) = (vec![0.0; 9_600], vec![0.0; 9_600]);
        c.process(&mut l, &mut r);
        assert_eq!(c.on.iter().filter(|s| s.value > 0.99).count(), 8);
    }

    #[test]
    fn width_zero_is_mono_and_rate_spread_fans_the_rates() {
        let mut c = MultiChorus::new(SR);
        c.set_param("width", 0.0);
        c.reset();
        let mut l = sine(9_600, 300.0);
        let mut r = l.clone();
        c.process(&mut l, &mut r);
        let diff = l
            .iter()
            .zip(&r)
            .fold(0f32, |m, (a, b)| m.max((a - b).abs()));
        assert!(diff < 1e-5, "width 0 still wide: {diff}");

        c.set_param("rate_spread", 0.0);
        c.reset();
        let (mut l, mut r) = (vec![0.0; 4_800], vec![0.0; 4_800]);
        c.process(&mut l, &mut r);
        let turned = |c: &MultiChorus, i: usize| {
            (c.lfos[i].phase() - i as f32 / MAX_VOICES as f32).rem_euclid(1.0)
        };
        assert!((turned(&c, 0) - turned(&c, 2)).abs() < 1e-4);
        c.set_param("rate_spread", 1.0);
        c.reset();
        c.process(&mut l, &mut r);
        assert!(turned(&c, 2) > turned(&c, 0) * 1.3, "rates not fanned");
    }
}
