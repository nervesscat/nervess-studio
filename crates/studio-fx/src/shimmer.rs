//! Shimmer reverb: a lush figure-8 tank (Dattorro topology) with a granular pitch shifter in
//! each cross-feed, so every trip round the loop lifts the tail by the chosen interval and it
//! climbs into octaves above the source. Damping and a low cut in the loop shape the climb;
//! freeze holds the tail (and stops the climb).

use studio_device::{DeviceInfo, DeviceRole, Effect, ParamInfo, Preset, Unit};
use studio_dsp::saturate::tanh_fast;
use studio_dsp::{Allpass, DelayLine, Drift, Lfo, LfoShape, OnePole, PitchShifter, Smoother};

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "fx.shimmer",
    name: "Shimmer",
    role: DeviceRole::Effect,
    category: "Reverb",
    description: "Shimmer reverb: a lush modulated tank with a pitch shifter in the feedback \
                  loop (octave, fifth, fourth, up two octaves or down), so the tail rises \
                  into a halo. Damping, low cut and freeze.",
    params: &[
        ParamInfo::choice("interval", "Interval", INTERVALS, 0).group("Shimmer"),
        ParamInfo::new("shimmer", "Shimmer", 0.0, 1.0, 0.5, Unit::Normal).group("Shimmer"),
        ParamInfo::new("decay", "Decay", 0.5, 30.0, 6.0, Unit::Seconds).group("Tank"),
        ParamInfo::new("size", "Size", 0.0, 1.0, 0.7, Unit::Normal).group("Tank"),
        ParamInfo::new("damping", "Damping", 1_000.0, 18_000.0, 6_000.0, Unit::Hz).group("Tank"),
        ParamInfo::new("low_cut", "Low Cut", 20.0, 1_000.0, 150.0, Unit::Hz).group("Tank"),
        ParamInfo::new("modulation", "Modulation", 0.0, 1.0, 0.4, Unit::Normal).group("Tank"),
        ParamInfo::new("predelay", "Predelay", 0.0, 500.0, 20.0, Unit::Ms),
        ParamInfo::new("width", "Width", 0.0, 1.0, 1.0, Unit::Normal),
        ParamInfo::new("freeze", "Freeze", 0.0, 1.0, 0.0, Unit::Toggle),
        ParamInfo::new("mix", "Mix", 0.0, 1.0, 0.35, Unit::Normal),
    ],
};

const INTERVALS: &[&str] = &["+12", "+7", "+5", "+19", "+24", "-12"];
const INTERVAL_ST: [f32; 6] = [12.0, 7.0, 5.0, 19.0, 24.0, -12.0];

static PRESETS: &[Preset] = &[
    Preset {
        name: "Octave Heaven",
        tags: &["shimmer", "octave", "ambient", "pad", "bright"],
        params: &[
            ("interval", 0.0),
            ("shimmer", 0.6),
            ("decay", 10.0),
            ("size", 0.9),
            ("damping", 7_000.0),
            ("mix", 0.45),
        ],
    },
    Preset {
        name: "Fifth Shimmer",
        tags: &["shimmer", "fifth", "ambient", "guitar"],
        params: &[
            ("interval", 1.0),
            ("shimmer", 0.45),
            ("decay", 7.0),
            ("size", 0.8),
            ("damping", 6_000.0),
            ("mix", 0.4),
        ],
    },
    Preset {
        name: "Frozen Pad",
        tags: &["freeze", "pad", "drone", "infinite"],
        params: &[
            ("shimmer", 0.4),
            ("decay", 30.0),
            ("size", 1.0),
            ("damping", 5_000.0),
            ("modulation", 0.6),
            ("freeze", 1.0),
            ("mix", 0.5),
        ],
    },
    Preset {
        name: "Subtle Halo",
        tags: &["subtle", "vocal", "shimmer", "mix"],
        params: &[
            ("shimmer", 0.2),
            ("decay", 3.5),
            ("size", 0.6),
            ("damping", 8_000.0),
            ("low_cut", 250.0),
            ("mix", 0.25),
        ],
    },
    Preset {
        name: "Two Octaves Up",
        tags: &["shimmer", "bright", "sparkle", "ambient"],
        params: &[
            ("interval", 4.0),
            ("shimmer", 0.4),
            ("decay", 8.0),
            ("size", 0.85),
            ("damping", 10_000.0),
            ("low_cut", 300.0),
            ("mix", 0.4),
        ],
    },
    Preset {
        name: "Twelfth Cascade",
        tags: &["shimmer", "twelfth", "cinematic", "pad"],
        params: &[
            ("interval", 3.0),
            ("shimmer", 0.5),
            ("decay", 12.0),
            ("size", 1.0),
            ("damping", 8_000.0),
            ("modulation", 0.5),
            ("mix", 0.45),
        ],
    },
    Preset {
        name: "Sub Bloom",
        tags: &["dark", "octave down", "cinematic", "drone"],
        params: &[
            ("interval", 5.0),
            ("shimmer", 0.45),
            ("decay", 9.0),
            ("size", 0.9),
            ("damping", 3_500.0),
            ("low_cut", 40.0),
            ("mix", 0.4),
        ],
    },
    Preset {
        name: "Fourth Choir",
        tags: &["shimmer", "fourth", "choir", "keys"],
        params: &[
            ("interval", 2.0),
            ("shimmer", 0.5),
            ("decay", 6.0),
            ("size", 0.75),
            ("damping", 7_000.0),
            ("modulation", 0.7),
            ("mix", 0.4),
        ],
    },
];

/// Dattorro's tank was tuned at this rate; lengths below are in its samples.
const REF_SR: f32 = 29_761.0;
const DIFF: [f32; 4] = [142.0, 107.0, 379.0, 277.0];
/// Per branch: modulated allpass, delay, allpass, delay.
const TANK: [[f32; 4]; 2] = [
    [672.0, 4_453.0, 1_800.0, 3_720.0],
    [908.0, 4_217.0, 2_656.0, 3_163.0],
];
/// Output taps: (branch, delay 0 or 1, position, sign) per side.
const TAPS: [[(usize, usize, f32, f32); 5]; 2] = [
    [
        (1, 0, 266.0, 1.0),
        (1, 0, 2_974.0, 1.0),
        (1, 1, 1_996.0, 1.0),
        (0, 0, 1_990.0, -1.0),
        (0, 1, 1_066.0, -1.0),
    ],
    [
        (0, 0, 353.0, 1.0),
        (0, 0, 3_627.0, 1.0),
        (0, 1, 2_673.0, 1.0),
        (1, 0, 2_111.0, -1.0),
        (1, 1, 121.0, -1.0),
    ],
];
/// Modulated allpass excursion at full modulation (reference samples).
const MOD_EXCURSION: f32 = 24.0;
/// Pitch shifter grain per branch (seconds).
const GRAIN: [f32; 2] = [0.061, 0.073];
/// Largest per-pass loop gain outside freeze: the loop always loses energy.
const MAX_GAIN: f32 = 0.98;
const OUT_GAIN: f32 = 0.5;
/// Frequency at which the Decay knob is an RT60.
const DECAY_REF_HZ: f32 = 1_000.0;

/// |H| at `f` of [`OnePole::lowpass`] set to `fc`.
fn one_pole_low_mag(fc: f32, f: f32, sr: f32) -> f32 {
    let a = (-studio_dsp::TAU * fc.clamp(1.0, sr * 0.49) / sr).exp();
    let w = studio_dsp::TAU * f / sr;
    let (re, im) = (1.0 - a * w.cos(), a * w.sin());
    (1.0 - a) / (re * re + im * im).sqrt()
}

/// |H| at `f` of [`OnePole::highpass`] set to `fc`.
fn one_pole_high_mag(fc: f32, f: f32, sr: f32) -> f32 {
    let a = (-studio_dsp::TAU * fc.clamp(1.0, sr * 0.49) / sr).exp();
    let w = studio_dsp::TAU * f / sr;
    let (re, im) = (1.0 - a * w.cos(), a * w.sin());
    let (nr, ni) = (1.0 - w.cos(), w.sin());
    a * (nr * nr + ni * ni).sqrt() / (re * re + im * im).sqrt()
}
const MAX_PREDELAY: f32 = 0.5;

fn size_scale(size: f32) -> f32 {
    0.5 + size
}

/// Loop saturation: unity slope at zero, rounds off towards ±2.
#[inline]
fn soft(x: f32) -> f32 {
    2.0 * tanh_fast(0.5 * x)
}

struct Branch {
    ap1: Allpass,
    d1: DelayLine,
    ap2: Allpass,
    d2: DelayLine,
    damp: OnePole,
    low_cut: OnePole,
    shifter: PitchShifter,
    lfo: Lfo,
    drift: Drift,
    seed: u32,
    /// The branch's last output, fed to the other branch next sample.
    out: f32,
}

pub struct Shimmer {
    sr: f32,
    interval: usize,
    shimmer: f32,
    decay: f32,
    size: f32,
    damping: f32,
    low_cut: f32,
    modulation: f32,
    predelay_ms: f32,
    width: f32,
    freeze: bool,
    mix: f32,

    /// Reference samples to this rate, times the size.
    k: f32,
    scale: Smoother,
    amount: Smoother,
    /// Scales the tank modulation: 1 normally, glides to 0 when frozen.
    mod_amount: Smoother,
    input_gain: Smoother,
    predelay: Smoother,
    pre: DelayLine,
    in_low_cut: OnePole,
    diffusers: [Allpass; 4],
    branches: [Branch; 2],
    gain: f32,
}

impl Shimmer {
    pub fn new(sample_rate: f32) -> Self {
        let sr = sample_rate;
        let k = sr / REF_SR;
        let kmax = k * size_scale(1.0);
        let excursion = (MOD_EXCURSION * k) as usize + 4;
        let branch = |b: usize| {
            let t = TANK[b];
            let cap = |n: f32| (n * kmax) as usize + 4;
            let seed = 0x2545_F491u32.wrapping_mul(b as u32 + 3);
            let mut lfo = Lfo::new(LfoShape::Sine);
            lfo.set_rate(if b == 0 { 0.61 } else { 0.83 }, sr);
            lfo.set_phase(0.25 * b as f32);
            let mut drift = Drift::new(seed);
            drift.set_rate(0.37, sr);
            let mut shifter = PitchShifter::new((GRAIN[b] * sr) as usize + 4);
            shifter.set_window(GRAIN[b] * sr);
            Branch {
                ap1: Allpass::new(cap(t[0]) + excursion, 0.7),
                d1: DelayLine::new(cap(t[1])),
                ap2: Allpass::new(cap(t[2]), 0.5),
                d2: DelayLine::new(cap(t[3])),
                damp: OnePole::new(6_000.0, sr),
                low_cut: OnePole::new(150.0, sr),
                shifter,
                lfo,
                drift,
                seed,
                out: 0.0,
            }
        };
        let mut s = Self {
            sr,
            interval: 0,
            shimmer: 0.5,
            decay: 6.0,
            size: 0.7,
            damping: 6_000.0,
            low_cut: 150.0,
            modulation: 0.4,
            predelay_ms: 20.0,
            width: 1.0,
            freeze: false,
            mix: 0.35,
            k,
            scale: Smoother::new(k * size_scale(0.7), 80.0, sr),
            amount: Smoother::new(0.5, 30.0, sr),
            mod_amount: Smoother::new(1.0, 50.0, sr),
            input_gain: Smoother::new(1.0, 10.0, sr),
            predelay: Smoother::new(0.02 * sr, 80.0, sr),
            pre: DelayLine::with_seconds(MAX_PREDELAY + 0.01, sr),
            in_low_cut: OnePole::new(150.0, sr),
            diffusers: std::array::from_fn(|i| {
                Allpass::new((DIFF[i] * k) as usize + 1, if i < 2 { 0.75 } else { 0.625 })
            }),
            branches: [branch(0), branch(1)],
            gain: 0.0,
        };
        s.update();
        s.reset();
        s
    }

    fn update(&mut self) {
        let sr = self.sr;
        self.scale.target = self.k * size_scale(self.size);
        self.amount.target = if self.freeze { 0.0 } else { self.shimmer };
        self.input_gain.target = if self.freeze { 0.0 } else { 1.0 };
        self.mod_amount.target = if self.freeze { 0.0 } else { 1.0 };
        self.predelay.target = self.predelay_ms * 0.001 * sr;
        self.in_low_cut.set(self.low_cut, sr);
        for br in &mut self.branches {
            br.damp.set(self.damping, sr);
            br.low_cut.set(self.low_cut, sr);
            br.shifter.set_semitones(INTERVAL_ST[self.interval]);
        }
        // The decay gain is applied twice per branch; one application covers half a branch
        // (its two delays and allpasses, plus half the shifter's average grain delay).
        let half: f32 = TANK.iter().flatten().sum::<f32>() * 0.25 * self.scale.target
            + 0.25 * (GRAIN[0] + GRAIN[1]) * 0.5 * sr;
        // The damping and low-cut filters take their own share each branch pass; at the
        // mid-band reference frequency that share is made up here (split over the gain's two
        // applications), so the tank's measured RT60 follows the Decay knob.
        let filters = one_pole_low_mag(self.damping, DECAY_REF_HZ, sr)
            * one_pole_high_mag(self.low_cut, DECAY_REF_HZ, sr);
        self.gain = if self.freeze {
            1.0
        } else {
            (10f32.powf(-3.0 * half / (self.decay * sr)) / filters.max(0.5).sqrt()).min(MAX_GAIN)
        };
    }
}

impl Effect for Shimmer {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_param(&mut self, id: &str, value: f32) {
        match id {
            "interval" => {
                self.interval = value.round().clamp(0.0, (INTERVALS.len() - 1) as f32) as usize
            }
            "shimmer" => self.shimmer = value.clamp(0.0, 1.0),
            "decay" => self.decay = value.clamp(0.5, 30.0),
            "size" => self.size = value.clamp(0.0, 1.0),
            "damping" => self.damping = value.clamp(1_000.0, 18_000.0),
            "low_cut" => self.low_cut = value.clamp(20.0, 1_000.0),
            "modulation" => self.modulation = value.clamp(0.0, 1.0),
            "predelay" => self.predelay_ms = value.clamp(0.0, 500.0),
            "width" => self.width = value.clamp(0.0, 1.0),
            "freeze" => self.freeze = value >= 0.5,
            "mix" => self.mix = value.clamp(0.0, 1.0),
            _ => return,
        }
        self.update();
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let g = self.gain;
        let freeze = self.freeze;
        let excursion = self.modulation * MOD_EXCURSION * self.k;
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let (dl, dr) = (*l, *r);
            let k = self.scale.next();
            let amt = self.amount.next();
            let ig = self.input_gain.next();
            let excursion = excursion * self.mod_amount.next();
            // Frozen, once the climb and the modulation have glided out: whole-sample reads and
            // no saturation, so the loop (lossless allpasses and delays, unit gain) holds the
            // tail exactly instead of wearing it down a little on every pass.
            let exact = freeze && amt < 1e-3 && excursion < 0.05;
            // The shifter's crossfade loses a little energy; make up some of it, never
            // reaching unity outside freeze.
            let gs = if freeze {
                1.0
            } else {
                (g * (1.0 + 0.15 * amt)).min(MAX_GAIN)
            };

            // Input: mono, predelayed, low-cut, diffused.
            self.pre.write(0.5 * (dl + dr) * ig);
            let x = self.pre.read(self.predelay.next());
            let x = self.in_low_cut.highpass(x);
            let x = self.diffusers.iter_mut().fold(x, |x, ap| ap.process(x));

            // Figure-8: each branch takes the input plus the other branch's (shifted) output.
            let feeds = [self.branches[1].out, self.branches[0].out];
            for ((b, br), feed) in self.branches.iter_mut().enumerate().zip(feeds) {
                let t = TANK[b];
                let m = excursion * (0.7 * br.lfo.next() + 0.3 * br.drift.next());
                // Whole-sample lengths: a fractional read would lowpass the loop every pass.
                br.ap1.delay = (t[0] * k).round();
                br.ap2.delay = (t[2] * k).round();
                let v = if exact {
                    br.ap1.process(x + feed)
                } else {
                    br.ap1.process_mod(x + feed, m)
                };
                let v1 = br.d1.read_cubic((t[1] * k).round() - 1.0);
                br.d1.write(v);
                let v1 = if freeze {
                    v1
                } else {
                    br.low_cut.highpass(br.damp.lowpass(v1)) * gs
                };
                let v2 = br.ap2.process(v1);
                let y = br.d2.read_cubic((t[3] * k).round() - 1.0);
                br.d2.write(v2);
                let y = y * gs;
                // The shimmer: a crossfade towards the pitch-shifted signal (no added gain).
                let shifted = br.shifter.process(y);
                let y = y + amt * (shifted - y);
                br.out = if exact { y } else { soft(y) };
            }

            let mut wet = [0.0f32; 2];
            for (w, taps) in wet.iter_mut().zip(&TAPS) {
                for &(b, d, pos, sign) in taps {
                    let br = &self.branches[b];
                    let line = if d == 0 { &br.d1 } else { &br.d2 };
                    *w += sign * line.read(pos * k);
                }
                *w *= OUT_GAIN;
            }

            let mid = 0.5 * (wet[0] + wet[1]);
            let side = 0.5 * (wet[0] - wet[1]) * self.width;
            *l = dl * (1.0 - self.mix) + (mid + side) * self.mix;
            *r = dr * (1.0 - self.mix) + (mid - side) * self.mix;
        }
    }

    fn reset(&mut self) {
        self.pre.clear();
        self.in_low_cut.reset();
        for ap in &mut self.diffusers {
            ap.clear();
        }
        for (b, br) in self.branches.iter_mut().enumerate() {
            br.ap1.clear();
            br.d1.clear();
            br.ap2.clear();
            br.d2.clear();
            br.damp.reset();
            br.low_cut.reset();
            br.shifter.clear();
            br.lfo.set_phase(0.25 * b as f32);
            br.drift = Drift::new(br.seed);
            br.drift.set_rate(0.37, self.sr);
            br.out = 0.0;
        }
        self.scale.snap();
        self.amount.snap();
        self.mod_amount.snap();
        self.input_gain.snap();
        self.predelay.snap();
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
        (0..n)
            .map(|i| ((i * 7919) % 200) as f32 / 100.0 - 1.0)
            .collect()
    }

    fn peak(x: &[f32]) -> f32 {
        x.iter().fold(0f32, |m, v| m.max(v.abs()))
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
    }

    #[test]
    fn presets_within_ranges() {
        assert!(PRESETS.len() >= 6);
        for p in PRESETS {
            assert!(!p.tags.is_empty());
            for (id, v) in p.params {
                let info = INFO.params.iter().find(|i| i.id == *id).expect(id);
                assert!(*v >= info.min && *v <= info.max, "{} {id}", p.name);
            }
        }
    }

    #[test]
    fn stable_at_max_decay_size_and_shimmer() {
        for interval in [0.0, 4.0, 5.0] {
            let mut s = Shimmer::new(SR);
            for (id, v) in [
                ("interval", interval),
                ("shimmer", 1.0),
                ("decay", 30.0),
                ("size", 1.0),
                ("damping", 18_000.0),
                ("low_cut", 20.0),
                ("modulation", 1.0),
                ("mix", 1.0),
            ] {
                s.set_param(id, v);
            }
            s.reset();
            let mut l = noise(24_000);
            let mut r = l.clone();
            s.process(&mut l, &mut r);
            let mut l2 = vec![0.0; 24_000];
            let mut r2 = vec![0.0; 24_000];
            s.process(&mut l2, &mut r2);
            assert!(
                l.iter()
                    .chain(&r)
                    .chain(&l2)
                    .chain(&r2)
                    .all(|x| x.is_finite() && x.abs() <= 2.0),
                "interval {interval} peak {}",
                l.iter()
                    .chain(&r)
                    .chain(&l2)
                    .chain(&r2)
                    .fold(0f32, |m, v| m.max(v.abs()))
            );
            assert!(rms(&l2[19_200..]) > 0.01, "still ringing");
        }
    }

    #[test]
    fn short_decay_dies_away_and_reset_clears() {
        let mut s = Shimmer::new(SR);
        s.set_param("decay", 0.5);
        s.set_param("size", 0.2);
        s.set_param("predelay", 0.0);
        s.set_param("mix", 1.0);
        s.reset();
        let mut l = noise(4_800);
        let mut r = l.clone();
        s.process(&mut l, &mut r);
        assert!(peak(&l) > 0.05, "makes sound");
        let mut l = vec![0.0; 43_200];
        let mut r = vec![0.0; 43_200];
        s.process(&mut l, &mut r);
        let tail = peak(&l[38_400..]).max(peak(&r[38_400..]));
        assert!(tail < 1e-3, "tail {tail}");

        let mut l = noise(4_800);
        let mut r = l.clone();
        s.process(&mut l, &mut r);
        s.reset();
        let mut l = vec![0.0; 4_800];
        let mut r = vec![0.0; 4_800];
        s.process(&mut l, &mut r);
        assert_eq!(peak(&l).max(peak(&r)), 0.0);
    }

    #[test]
    fn freeze_sustains_and_mutes_input() {
        let mut s = Shimmer::new(SR);
        s.set_param("decay", 1.0);
        s.set_param("modulation", 1.0);
        s.set_param("mix", 1.0);
        s.reset();
        let mut l = noise(9_600);
        let mut r = l.clone();
        s.process(&mut l, &mut r);
        s.set_param("freeze", 1.0);
        // Keep feeding loud noise: frozen, the input no longer enters. Once the diffusers
        // have emptied and the climb has stopped the tank holds its level; a frozen tank
        // beats, so compare 0.4 s averages.
        let mut l = noise(76_800);
        let mut r = l.clone();
        s.process(&mut l, &mut r);
        let held = rms(&l[14_400..33_600]);
        let later = rms(&l[57_600..]);
        assert!(
            held > 0.01 && later > held * 0.84 && later < held * 1.19,
            "held {held} later {later}"
        );
        assert!(l.iter().chain(&r).all(|x| x.is_finite() && x.abs() <= 2.0));
    }
}
