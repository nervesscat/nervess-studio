//! Barber-pole flanger: a flange that rises (or falls) for ever, like the stripes on a barber's
//! pole or a Shepard tone. Four comb taps share one delay line; each sweeps its delay from the
//! top of the range to the bottom on an exponential curve, so its notches climb at an even
//! musical rate, and starts a quarter cycle after the one before. Each tap fades in and out on
//! a sine-squared window as it sweeps, so a tap's jump back to the top is never heard and there
//! is always a sweep in the middle of its travel. Feedback deepens the notches into the
//! resonant "jet"; Stereo offsets the right side's cycle.

use studio_device::{DeviceInfo, DeviceRole, Effect, ParamInfo, Preset, Unit};
use studio_dsp::saturate::tanh_fast;
use studio_dsp::{DelayLine, OnePole, Smoother};

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "fx.barberpole",
    name: "Barber Pole",
    role: DeviceRole::Effect,
    category: "Modulation",
    description: "Endless flanger: notches that rise or fall for ever, Shepard-style, free or \
                  tempo-synced, with feedback for the jet sound and a stereo offset. Risers, \
                  tension, psychedelia.",
    params: &[
        ParamInfo::choice("direction", "Direction", &["Up", "Down"], 0),
        ParamInfo::new("rate", "Rate", 0.01, 2.0, 0.1, Unit::Hz),
        ParamInfo::new("sync", "Sync", 0.0, 1.0, 0.0, Unit::Toggle),
        ParamInfo::choice("division", "Division", DIVISIONS, 2),
        ParamInfo::new("min_delay", "Min Delay", 0.2, 3.0, 0.4, Unit::Ms).group("Range"),
        ParamInfo::new("max_delay", "Max Delay", 2.0, 15.0, 8.0, Unit::Ms).group("Range"),
        ParamInfo::new("feedback", "Feedback", -0.9, 0.9, 0.5, Unit::Normal),
        ParamInfo::new("stereo", "Stereo", 0.0, 1.0, 0.25, Unit::Normal),
        ParamInfo::new("tone", "Tone", 1_000.0, 20_000.0, 14_000.0, Unit::Hz),
        ParamInfo::new("mix", "Mix", 0.0, 1.0, 0.5, Unit::Normal),
    ],
};

const DIVISIONS: &[&str] = &["8 bars", "4 bars", "2 bars", "1 bar", "1/2", "1/4"];
/// Beats per cycle (one tap's full sweep) for each division.
const DIVISION_BEATS: [f32; 6] = [32.0, 16.0, 8.0, 4.0, 2.0, 1.0];

static PRESETS: &[Preset] = &[
    Preset {
        name: "Endless Rise",
        tags: &["riser", "endless", "classic"],
        params: &[],
    },
    Preset {
        name: "Endless Fall",
        tags: &["fall", "endless", "downer"],
        params: &[("direction", 1.0)],
    },
    Preset {
        name: "Jet Climb",
        tags: &["jet", "resonant", "intense"],
        params: &[("feedback", 0.85), ("rate", 0.15)],
    },
    Preset {
        name: "Negative Hollow Rise",
        tags: &["hollow", "negative", "thin"],
        params: &[("feedback", -0.7), ("rate", 0.08)],
    },
    Preset {
        name: "Two-Bar Riser",
        tags: &["sync", "build", "edm", "riser"],
        params: &[("sync", 1.0), ("division", 2.0), ("feedback", 0.7)],
    },
    Preset {
        name: "Slow Drift Down",
        tags: &["ambient", "slow", "pad"],
        params: &[
            ("direction", 1.0),
            ("rate", 0.03),
            ("feedback", 0.3),
            ("stereo", 0.5),
            ("mix", 0.4),
        ],
    },
    Preset {
        name: "Wide Spiral",
        tags: &["stereo", "wide", "spiral"],
        params: &[("stereo", 0.5), ("rate", 0.2), ("feedback", 0.6)],
    },
    Preset {
        name: "Dark Tape Pole",
        tags: &["tape", "dark", "subtle"],
        params: &[
            ("tone", 5_000.0),
            ("feedback", 0.4),
            ("max_delay", 12.0),
            ("min_delay", 1.0),
            ("mix", 0.45),
        ],
    },
];

const TAPS: usize = 4;
const MAX_DELAY_MS: f32 = 20.0;

struct Channel {
    line: DelayLine,
    tone: OnePole,
    last: f32,
}

impl Channel {
    fn new(sr: f32) -> Self {
        Self {
            line: DelayLine::with_seconds(MAX_DELAY_MS * 0.001, sr),
            tone: OnePole::new(14_000.0, sr),
            last: 0.0,
        }
    }

    fn clear(&mut self) {
        self.line.clear();
        self.tone.reset();
        self.last = 0.0;
    }

    /// One sample: the windowed taps at master phase `phase`, sweeping `lo..hi` samples.
    #[inline]
    fn process(&mut self, x: f32, phase: f32, lo: f32, hi: f32, up: bool, fb: f32) -> f32 {
        self.line.write(x + fb * self.last);
        let ratio = lo / hi;
        let mut wet = 0.0;
        for k in 0..TAPS {
            let p = studio_dsp::math::fract(phase + k as f32 / TAPS as f32);
            // Up: the delay shrinks over the tap's sweep, so its notches climb.
            let t = if up { p } else { 1.0 - p };
            let d = hi * ratio.powf(t);
            let w = (std::f32::consts::PI * p).sin();
            wet += w * w * self.line.read_cubic(d);
        }
        // Four sine-squared windows a quarter apart always sum to 2.
        let wet = self.tone.lowpass(wet * 0.5);
        self.last = tanh_fast(wet);
        wet
    }
}

pub struct BarberPole {
    sr: f32,
    up: bool,
    rate: f32,
    sync: bool,
    division: usize,
    bpm: f32,
    feedback: f32,
    stereo: f32,
    mix: f32,
    min_delay: Smoother,
    max_delay: Smoother,
    phase: f32,
    inc: f32,
    ch: [Channel; 2],
}

impl BarberPole {
    pub fn new(sample_rate: f32) -> Self {
        let mut b = Self {
            sr: sample_rate,
            up: true,
            rate: 0.1,
            sync: false,
            division: 2,
            bpm: 120.0,
            feedback: 0.5,
            stereo: 0.25,
            mix: 0.5,
            min_delay: Smoother::new(0.4, 50.0, sample_rate),
            max_delay: Smoother::new(8.0, 50.0, sample_rate),
            phase: 0.0,
            inc: 0.0,
            ch: [Channel::new(sample_rate), Channel::new(sample_rate)],
        };
        b.update_rate();
        b
    }

    fn update_rate(&mut self) {
        let hz = if self.sync {
            self.bpm / 60.0 / DIVISION_BEATS[self.division]
        } else {
            self.rate
        };
        self.inc = hz / self.sr;
    }
}

impl Effect for BarberPole {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_param(&mut self, id: &str, value: f32) {
        match id {
            "direction" => self.up = value < 0.5,
            "rate" => self.rate = value.clamp(0.01, 2.0),
            "sync" => self.sync = value >= 0.5,
            "division" => {
                self.division = value.round().clamp(0.0, (DIVISIONS.len() - 1) as f32) as usize
            }
            "min_delay" => self.min_delay.target = value.clamp(0.2, 3.0),
            "max_delay" => self.max_delay.target = value.clamp(2.0, 15.0),
            "feedback" => self.feedback = value.clamp(-0.9, 0.9),
            "stereo" => self.stereo = value.clamp(0.0, 1.0),
            "tone" => {
                for c in &mut self.ch {
                    c.tone.set(value.clamp(1_000.0, 20_000.0), self.sr);
                }
            }
            "mix" => self.mix = value.clamp(0.0, 1.0),
            _ => return,
        }
        self.update_rate();
    }

    fn set_tempo(&mut self, bpm: f32) {
        self.bpm = bpm.clamp(20.0, 999.0);
        self.update_rate();
    }

    /// Synced, the cycle is locked to the song, so a riser lands on the same bar line however
    /// playback starts or loops.
    fn set_position(&mut self, beats: f64) {
        if self.sync {
            let cycles = beats / DIVISION_BEATS[self.division] as f64;
            self.phase = cycles.rem_euclid(1.0) as f32;
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let ms = self.sr * 0.001;
        let (up, fb, mix) = (self.up, self.feedback, self.mix);
        // The right side runs a fraction of a tap's spacing behind.
        let offset = self.stereo * 0.5 / TAPS as f32;
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let lo = self.min_delay.next() * ms;
            let hi = self.max_delay.next().max(self.min_delay.value + 0.5) * ms;
            self.phase = studio_dsp::math::fract(self.phase + self.inc);
            let pr = studio_dsp::math::fract(self.phase + 1.0 - offset);
            let wl = self.ch[0].process(*l, self.phase, lo, hi, up, fb);
            let wr = self.ch[1].process(*r, pr, lo, hi, up, fb);
            // Equal dry and wet at Mix 0.5 makes the deepest notches.
            *l += (wl - *l) * mix;
            *r += (wr - *r) * mix;
        }
    }

    fn reset(&mut self) {
        for c in &mut self.ch {
            c.clear();
        }
        self.phase = 0.0;
        self.min_delay.snap();
        self.max_delay.snap();
    }

    fn presets(&self) -> &'static [Preset] {
        PRESETS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    fn noise(n: usize) -> Vec<f32> {
        let mut s = 0x1234_5678u32;
        (0..n)
            .map(|_| {
                s ^= s << 13;
                s ^= s >> 17;
                s ^= s << 5;
                (s as f32 / u32::MAX as f32 - 0.5) * 0.6
            })
            .collect()
    }

    /// Delay (ms) of the loudest tap at a master phase, and which tap it is.
    fn loudest(phase: f32, up: bool) -> (usize, f32) {
        let (lo, hi) = (0.4f32, 8.0f32);
        (0..TAPS)
            .map(|k| {
                let p = studio_dsp::math::fract(phase + k as f32 / TAPS as f32);
                let t = if up { p } else { 1.0 - p };
                (
                    k,
                    (std::f32::consts::PI * p).sin().powi(2),
                    hi * (lo / hi).powf(t),
                )
            })
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(k, _, d)| (k, d))
            .unwrap()
    }

    #[test]
    fn the_windows_sum_to_a_constant_and_each_tap_hides_its_jump() {
        for i in 0..100 {
            let phase = i as f32 / 100.0;
            let sum: f32 = (0..TAPS)
                .map(|k| {
                    let p = studio_dsp::math::fract(phase + k as f32 / TAPS as f32);
                    (std::f32::consts::PI * p).sin().powi(2)
                })
                .sum();
            assert!((sum - 2.0).abs() < 1e-4, "{phase}: {sum}");
        }
        // At the wrap (p = 0 or 1) a tap's weight is zero.
        assert!((std::f32::consts::PI * 0.0f32).sin().abs() < 1e-6);
        assert!((std::f32::consts::PI * 1.0f32).sin().powi(2) < 1e-6);
    }

    #[test]
    fn up_keeps_shortening_the_loudest_delay_and_down_lengthens_it() {
        // Whenever the same tap stays loudest, its delay moves the right way; only the
        // hand-overs to the next tap (four per cycle) go back.
        for up in [true, false] {
            let mut handovers = 0;
            for i in 0..1_000 {
                let (a, b) = (i as f32 / 1_000.0, (i as f32 + 1.0) / 1_000.0);
                let ((ka, da), (kb, db)) = (loudest(a, up), loudest(b, up));
                if ka != kb {
                    handovers += 1;
                } else if up {
                    assert!(db < da, "up at {a}: {da} -> {db}");
                } else {
                    assert!(db > da, "down at {a}: {da} -> {db}");
                }
            }
            assert!(handovers <= 5, "{handovers}");
        }
    }

    #[test]
    fn presets_and_extremes_stay_bounded_and_the_tail_ends() {
        let mut setups: Vec<Vec<(&str, f32)>> = PRESETS.iter().map(|p| p.params.to_vec()).collect();
        setups.push(vec![
            ("feedback", 0.9),
            ("min_delay", 0.2),
            ("max_delay", 2.0),
        ]);
        setups.push(vec![("feedback", -0.9), ("rate", 2.0)]);
        for p in PRESETS {
            for (id, v) in p.params {
                let info = INFO.params.iter().find(|i| i.id == *id).expect(id);
                assert!(*v >= info.min && *v <= info.max, "{} {id}", p.name);
            }
        }
        for s in setups {
            let mut b = BarberPole::new(SR);
            b.set_tempo(120.0);
            for (id, v) in &s {
                b.set_param(id, *v);
            }
            b.reset();
            let mut l = noise(48_000);
            let mut r = l.clone();
            b.process(&mut l, &mut r);
            assert!(
                l.iter().chain(&r).all(|x| x.is_finite() && x.abs() < 2.5),
                "{s:?}"
            );
            let rms = (l.iter().map(|x| x * x).sum::<f32>() / 48e3).sqrt();
            assert!(rms > 0.05, "{s:?} silent");
            let (mut l, mut r) = (vec![0.0; 24_000], vec![0.0; 24_000]);
            b.process(&mut l, &mut r);
            let tail = l[19_200..]
                .iter()
                .chain(&r[19_200..])
                .fold(0f32, |m, x| m.max(x.abs()));
            assert!(tail < 1e-4, "{s:?} tail {tail}");
        }
    }

    #[test]
    fn synced_cycle_follows_the_tempo() {
        let mut b = BarberPole::new(SR);
        b.set_param("sync", 1.0);
        b.set_param("division", 3.0); // one bar
        b.set_tempo(120.0);
        b.reset();
        let (mut l, mut r) = (vec![0.0; 12_000], vec![0.0; 12_000]);
        b.process(&mut l, &mut r);
        // A quarter second of a two-second bar.
        assert!((b.phase - 0.125).abs() < 1e-3, "{}", b.phase);
        // Locked to the song: beat 6 of a one-bar cycle is halfway through.
        b.set_position(6.0);
        assert!((b.phase - 0.5).abs() < 1e-6, "{}", b.phase);
    }
}
