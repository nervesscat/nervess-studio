//! Spring reverb: two or three springs, each a loop of a long chain of first-order allpasses
//! (the dispersion that makes high frequencies arrive before low ones, the "boing" chirp) and
//! a delay for the wave's round trip. Dwell drives the tank like the Fender 6G15's tube, drip
//! emphasises the transients that make surf guitar splash.

use studio_device::{DeviceInfo, DeviceRole, Effect, ParamInfo, Preset, Unit};
use studio_dsp::{Allpass1, DelayLine, Drift, OnePole};

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "fx.spring",
    name: "Spring Reverb",
    role: DeviceRole::Effect,
    category: "Reverb",
    description: "Two- or three-spring tank reverb: chirpy dispersive drip, boingy surf splash, \
                  dub and amp-style springs, with dwell, tension and tone.",
    params: &[
        ParamInfo::choice("springs", "Springs", &["2", "3"], 1),
        ParamInfo::new("decay", "Decay", 0.5, 8.0, 2.5, Unit::Seconds),
        ParamInfo::new("tension", "Tension", 0.0, 1.0, 0.5, Unit::Normal).group("Tank"),
        ParamInfo::new("drip", "Drip", 0.0, 1.0, 0.5, Unit::Normal).group("Tank"),
        ParamInfo::new("dwell", "Dwell", 0.0, 1.0, 0.4, Unit::Normal).group("Tank"),
        ParamInfo::new("tone", "Tone", 1_500.0, 8_000.0, 4_000.0, Unit::Hz).group("Tone"),
        ParamInfo::new("low_cut", "Low Cut", 50.0, 800.0, 180.0, Unit::Hz).group("Tone"),
        ParamInfo::new("width", "Width", 0.0, 1.0, 0.7, Unit::Normal),
        ParamInfo::new("mix", "Mix", 0.0, 1.0, 0.3, Unit::Normal),
    ],
};

static PRESETS: &[Preset] = &[
    Preset {
        name: "Amp Spring",
        tags: &["amp", "guitar", "classic", "fender"],
        params: &[],
    },
    Preset {
        name: "Surf Splash",
        tags: &["surf", "drip", "guitar", "60s"],
        params: &[
            ("drip", 1.0),
            ("dwell", 0.8),
            ("decay", 3.0),
            ("tone", 5_000.0),
            ("mix", 0.45),
        ],
    },
    Preset {
        name: "Dub Tank",
        tags: &["dub", "reggae", "boing", "dark"],
        params: &[
            ("springs", 0.0),
            ("decay", 4.5),
            ("tension", 0.25),
            ("drip", 0.8),
            ("tone", 2_800.0),
            ("mix", 0.5),
        ],
    },
    Preset {
        name: "Tight Short Spring",
        tags: &["short", "tight", "drums", "subtle"],
        params: &[
            ("decay", 0.9),
            ("tension", 0.85),
            ("drip", 0.2),
            ("mix", 0.25),
        ],
    },
    Preset {
        name: "Organ Spring",
        tags: &["organ", "keys", "hammond", "warm"],
        params: &[
            ("decay", 2.0),
            ("tension", 0.6),
            ("drip", 0.3),
            ("dwell", 0.3),
            ("low_cut", 120.0),
            ("mix", 0.3),
        ],
    },
    Preset {
        name: "Lo-Fi Box",
        tags: &["lofi", "dark", "vintage"],
        params: &[
            ("springs", 0.0),
            ("tone", 1_800.0),
            ("low_cut", 400.0),
            ("dwell", 0.7),
            ("mix", 0.4),
        ],
    },
    Preset {
        name: "Bright Vocal Spring",
        tags: &["vocal", "bright", "retro"],
        params: &[
            ("decay", 1.8),
            ("tension", 0.7),
            ("drip", 0.35),
            ("tone", 7_000.0),
            ("low_cut", 250.0),
            ("mix", 0.22),
        ],
    },
    Preset {
        name: "Endless Boing",
        tags: &["ambient", "long", "boing", "extreme"],
        params: &[
            ("decay", 8.0),
            ("tension", 0.15),
            ("drip", 0.9),
            ("mix", 0.5),
        ],
    },
];

/// Dispersion stages per spring.
const STAGES: usize = 24;
/// Round-trip delays at tension 0 and 1, ms, and each spring's length relative to the first.
const SLACK_MS: f32 = 55.0;
const TIGHT_MS: f32 = 24.0;
/// How much longer the loop gain alone must be set than the Decay knob for the tail's
/// measured RT60 to match it.
const DECAY_TRIM: f32 = 1.45;
const LENGTHS: [f32; 3] = [1.0, 1.137, 1.291];
/// Wobble of each spring's delay, samples at [`DESIGN_RATE`].
const JITTER: f32 = 4.0;
/// The rate the dispersion coefficients and jitter are designed at; other rates map to it so
/// the tank sounds the same (the chirp, echo spacing and wobble are in seconds, not samples).
const DESIGN_RATE: f32 = 48_000.0;

/// The first-order allpass coefficient at `sr` with the same corner frequency as `a` has at
/// [`DESIGN_RATE`] (so the same phase and group delay in Hz and seconds).
fn coef_at_rate(a: f32, sr: f32) -> f32 {
    use std::f32::consts::PI;
    let corner = ((1.0 + a) / (1.0 - a)).atan() * DESIGN_RATE / PI;
    let t = (PI * corner.min(0.49 * sr) / sr).tan();
    (t - 1.0) / (t + 1.0)
}
/// Time constant of a spring's delay following a change of tension, seconds.
const GLIDE_SECONDS: f32 = 0.02;

struct Spring {
    disperse: [Allpass1; STAGES],
    line: DelayLine,
    damp: OnePole,
    jitter: Drift,
    /// Round-trip delay in samples, gliding towards `target` so a change of tension
    /// retensions the spring (a short pitch bend) instead of clicking.
    delay: f32,
    target: f32,
    glide: f32,
    /// [`JITTER`] in this rate's samples.
    jitter_depth: f32,
    gain: f32,
    out: f32,
}

impl Spring {
    fn new(sr: f32, seed: u32) -> Self {
        let mut jitter = Drift::new(seed);
        jitter.set_rate(0.8 + seed as f32 * 0.1, sr);
        Self {
            disperse: Default::default(),
            line: DelayLine::with_seconds(SLACK_MS * LENGTHS[2] * 0.001 + 0.01, sr),
            damp: OnePole::default(),
            jitter,
            delay: 1.0,
            target: 1.0,
            glide: 1.0 - (-1.0 / (GLIDE_SECONDS * sr)).exp(),
            jitter_depth: JITTER * sr / DESIGN_RATE,
            gain: 0.0,
            out: 0.0,
        }
    }

    fn clear(&mut self) {
        self.disperse.iter_mut().for_each(Allpass1::clear);
        self.line.clear();
        self.damp.reset();
        self.jitter.reset();
        self.delay = self.target;
        self.out = 0.0;
    }

    #[inline]
    fn process(&mut self, x: f32) -> f32 {
        self.delay += (self.target - self.delay) * self.glide;
        let d = self
            .line
            .read(self.delay + self.jitter_depth * self.jitter.next());
        let mut y = x + self.damp.lowpass(d) * self.gain;
        for s in &mut self.disperse {
            y = s.process(y);
        }
        self.line.write(y);
        d
    }
}

#[inline]
fn soft_clip(x: f32) -> f32 {
    let x = x.clamp(-3.0, 3.0);
    x * (27.0 + x * x) / (27.0 + 9.0 * x * x)
}

pub struct SpringReverb {
    sr: f32,
    three: bool,
    decay: f32,
    tension: f32,
    drip: f32,
    dwell: f32,
    width: f32,
    mix: f32,
    springs: [Spring; 3],
    drip_hp: OnePole,
    low_cut: [OnePole; 2],
}

impl SpringReverb {
    pub fn new(sample_rate: f32) -> Self {
        let mut s = Self {
            sr: sample_rate,
            three: true,
            decay: 2.5,
            tension: 0.5,
            drip: 0.5,
            dwell: 0.4,
            width: 0.7,
            mix: 0.3,
            springs: [
                Spring::new(sample_rate, 11),
                Spring::new(sample_rate, 12),
                Spring::new(sample_rate, 13),
            ],
            drip_hp: OnePole::new(1_500.0, sample_rate),
            low_cut: Default::default(),
        };
        s.set_tone(4_000.0);
        s.set_low_cut(180.0);
        s.update_tank();
        s.springs.iter_mut().for_each(|sp| sp.delay = sp.target);
        s
    }

    fn set_tone(&mut self, hz: f32) {
        for sp in &mut self.springs {
            sp.damp.set(hz, self.sr);
        }
    }

    fn set_low_cut(&mut self, hz: f32) {
        for f in &mut self.low_cut {
            f.set(hz, self.sr);
        }
    }

    /// Delay lengths, dispersion and loop gains from tension, drip and decay.
    fn update_tank(&mut self) {
        let base_ms = SLACK_MS + (TIGHT_MS - SLACK_MS) * self.tension;
        // A negative coefficient delays the lows more than the highs, so each echo arrives as
        // a falling chirp. Slack springs and more drip disperse more: a longer, deeper chirp.
        let a = coef_at_rate(
            -(0.55 + 0.2 * self.drip + 0.15 * (1.0 - self.tension)),
            self.sr,
        );
        for (sp, len) in self.springs.iter_mut().zip(LENGTHS) {
            let ms = base_ms * len;
            sp.target = ms * 0.001 * self.sr;
            // Each pass loses 60 dB over `decay` seconds, measured: the damping filter and
            // the dispersion chain take their own share each pass, so the loop gain alone is
            // set for a proportionally longer time (studio-qa's RT60 check holds this).
            sp.gain = 10f32
                .powf(-3.0 * ms * 0.001 / (self.decay * DECAY_TRIM))
                .min(0.985);
            for st in &mut sp.disperse {
                st.set_coef(a);
            }
        }
    }
}

impl Effect for SpringReverb {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_param(&mut self, id: &str, value: f32) {
        match id {
            "springs" => self.three = value.round() >= 1.0,
            "decay" => self.decay = value.clamp(0.5, 8.0),
            "tension" => self.tension = value.clamp(0.0, 1.0),
            "drip" => self.drip = value.clamp(0.0, 1.0),
            "dwell" => self.dwell = value.clamp(0.0, 1.0),
            "tone" => self.set_tone(value.clamp(1_500.0, 8_000.0)),
            "low_cut" => self.set_low_cut(value.clamp(50.0, 800.0)),
            "width" => self.width = value.clamp(0.0, 1.0),
            "mix" => self.mix = value.clamp(0.0, 1.0),
            _ => return,
        }
        self.update_tank();
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let dwell = 0.5 + 3.5 * self.dwell;
        let drip = 2.0 * self.drip;
        let n = if self.three { 3 } else { 2 };
        let keep = 0.5 + 0.5 * self.width;
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let (dl, dr) = (*l, *r);
            let x = 0.5 * (dl + dr);
            // The driver: transients pushed up by drip, then the dwell tube's saturation.
            let x = x + drip * self.drip_hp.highpass(x);
            let x = soft_clip(x * dwell) / dwell.sqrt();
            let mut out = [0.0f32; 3];
            for (o, sp) in out.iter_mut().zip(&mut self.springs).take(n) {
                *o = sp.process(x);
            }
            // Spring 1 leans left, 2 right, 3 (if fitted) sits in the middle.
            let (a, b) = (out[0] + 0.5 * out[2], out[1] + 0.5 * out[2]);
            let wl = self.low_cut[0].highpass(a * keep + b * (1.0 - keep));
            let wr = self.low_cut[1].highpass(b * keep + a * (1.0 - keep));
            *l = dl * (1.0 - self.mix) + wl * self.mix;
            *r = dr * (1.0 - self.mix) + wr * self.mix;
        }
    }

    fn reset(&mut self) {
        self.springs.iter_mut().for_each(Spring::clear);
        self.drip_hp.reset();
        self.low_cut.iter_mut().for_each(OnePole::reset);
    }

    fn presets(&self) -> &'static [Preset] {
        PRESETS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stable_in_range_and_tail_decays() {
        for p in PRESETS {
            for (id, v) in p.params {
                let info = INFO.params.iter().find(|i| i.id == *id).expect(id);
                assert!(*v >= info.min && *v <= info.max, "{} {id}", p.name);
            }
        }
        let sr = 48_000.0;
        for (decay, drip) in [(8.0, 1.0), (0.5, 0.5)] {
            let mut s = SpringReverb::new(sr);
            s.set_param("decay", decay);
            s.set_param("drip", drip);
            s.set_param("dwell", 1.0);
            s.set_param("mix", 1.0);
            let mut l: Vec<f32> = (0..4_800)
                .map(|i| ((i * 7919) % 200) as f32 / 100.0 - 1.0)
                .collect();
            let mut r = l.clone();
            s.process(&mut l, &mut r);
            let mut l = vec![0.0; 43_200];
            let mut r = vec![0.0; 43_200];
            s.process(&mut l, &mut r);
            assert!(l.iter().chain(&r).all(|x| x.is_finite() && x.abs() <= 2.0));
            let early: f32 = l[..4_800].iter().map(|x| x * x).sum();
            assert!(early > 1e-3, "the tank rings");
            if decay < 1.0 {
                let tail = l[38_400..]
                    .iter()
                    .chain(&r[38_400..])
                    .fold(0f32, |m, x| m.max(x.abs()));
                assert!(tail < 1e-3, "tail {tail}");
            }
        }
    }

    /// RMS in 10 ms windows of the wet response to a 30 ms 220 Hz burst, 0.4 s long.
    fn response(sr: f32) -> Vec<f32> {
        let mut s = SpringReverb::new(sr);
        s.set_param("mix", 1.0);
        let n = (0.4 * sr) as usize;
        let mut l: Vec<f32> = (0..n)
            .map(|i| {
                let t = i as f32 / sr;
                if t < 0.03 {
                    0.5 * (std::f32::consts::TAU * 220.0 * t).sin()
                } else {
                    0.0
                }
            })
            .collect();
        let mut r = l.clone();
        s.process(&mut l, &mut r);
        let w = (0.01 * sr) as usize;
        l.chunks(w)
            .map(|c| (c.iter().map(|x| x * x).sum::<f32>() / c.len() as f32).sqrt())
            .collect()
    }

    #[test]
    fn the_tank_sounds_the_same_at_every_sample_rate() {
        assert!((coef_at_rate(-0.7, DESIGN_RATE) + 0.7).abs() < 1e-5);
        let reference = response(48_000.0);
        let total: f32 = reference.iter().sum();
        for sr in [44_100.0, 96_000.0, 192_000.0] {
            let other = response(sr);
            let diff: f32 = reference
                .iter()
                .zip(&other)
                .map(|(a, b)| (a - b).abs())
                .sum();
            assert!(
                diff / total < 0.1,
                "{sr} Hz: echoes differ by {:.0}%",
                diff / total * 100.0
            );
        }
    }
}
