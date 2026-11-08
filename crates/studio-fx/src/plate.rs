//! Plate reverb after the EMT 140 by way of Dattorro's figure-eight tank: a band-limited,
//! predelayed input through four diffusers into two cross-coupled halves, each a modulated
//! allpass, a delay, damping and a second allpass. The output is a sum of taps spread through
//! both halves, so the stereo image is dense from the first few milliseconds.

use studio_device::{DeviceInfo, DeviceRole, Effect, ParamInfo, Preset, Unit};
use studio_dsp::{DelayLine, Lfo, LfoShape, OnePole, Smoother};

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "fx.plate",
    name: "Plate Reverb",
    role: DeviceRole::Effect,
    category: "Reverb",
    description: "EMT 140-style plate: instantly dense, bright and smooth, with predelay (free or \
                  tempo-synced), size, damping, diffusion and a gently modulated tank.",
    params: &[
        ParamInfo::new("predelay", "Predelay", 0.0, 250.0, 10.0, Unit::Ms).group("Time"),
        ParamInfo::new("sync", "Sync", 0.0, 1.0, 0.0, Unit::Toggle).group("Time"),
        ParamInfo::choice("division", "Division", DIVISIONS, 2).group("Time"),
        ParamInfo::new("decay", "Decay", 0.2, 12.0, 2.2, Unit::Seconds),
        ParamInfo::new("size", "Size", 0.0, 1.0, 0.7, Unit::Normal),
        ParamInfo::new("diffusion", "Diffusion", 0.0, 1.0, 0.75, Unit::Normal).group("Tank"),
        ParamInfo::new("damping", "Damping", 1_000.0, 18_000.0, 7_000.0, Unit::Hz).group("Tank"),
        ParamInfo::new("modulation", "Modulation", 0.0, 1.0, 0.3, Unit::Normal).group("Tank"),
        ParamInfo::new(
            "bandwidth",
            "Bandwidth",
            1_000.0,
            20_000.0,
            12_000.0,
            Unit::Hz,
        )
        .group("Tone"),
        ParamInfo::new("low_cut", "Low Cut", 20.0, 1_000.0, 120.0, Unit::Hz).group("Tone"),
        ParamInfo::new("width", "Width", 0.0, 1.0, 1.0, Unit::Normal),
        ParamInfo::new("mix", "Mix", 0.0, 1.0, 0.25, Unit::Normal),
    ],
};

const DIVISIONS: &[&str] = &["1/16", "1/32", "1/64", "1/8T", "1/16T", "1/8"];
/// Beats (quarter notes) per division.
const DIVISION_BEATS: [f32; 6] = [0.25, 0.125, 0.0625, 1.0 / 3.0, 1.0 / 6.0, 0.5];

static PRESETS: &[Preset] = &[
    Preset {
        name: "Classic Plate",
        tags: &["emt", "classic", "vocal", "bright"],
        params: &[],
    },
    Preset {
        name: "Vocal Plate",
        tags: &["vocal", "smooth", "predelay"],
        params: &[
            ("predelay", 60.0),
            ("decay", 1.8),
            ("damping", 9_000.0),
            ("low_cut", 200.0),
            ("mix", 0.2),
        ],
    },
    Preset {
        name: "Snare Plate",
        tags: &["drums", "snare", "80s", "bright"],
        params: &[
            ("predelay", 5.0),
            ("decay", 1.3),
            ("size", 0.5),
            ("damping", 12_000.0),
            ("low_cut", 250.0),
            ("mix", 0.3),
        ],
    },
    Preset {
        name: "Dark Plate",
        tags: &["dark", "warm", "keys", "vintage"],
        params: &[
            ("decay", 3.0),
            ("damping", 2_500.0),
            ("bandwidth", 5_000.0),
            ("mix", 0.3),
        ],
    },
    Preset {
        name: "Short Bright Plate",
        tags: &["short", "bright", "percussion", "tight"],
        params: &[
            ("decay", 0.6),
            ("size", 0.35),
            ("damping", 16_000.0),
            ("bandwidth", 18_000.0),
            ("mix", 0.25),
        ],
    },
    Preset {
        name: "Long Shimmer Plate",
        tags: &["long", "ambient", "pad", "lush"],
        params: &[
            ("decay", 8.0),
            ("size", 1.0),
            ("modulation", 0.7),
            ("damping", 8_000.0),
            ("mix", 0.4),
        ],
    },
    Preset {
        name: "Synced Predelay Vocal",
        tags: &["vocal", "sync", "tempo", "pop"],
        params: &[
            ("sync", 1.0),
            ("division", 0.0),
            ("decay", 2.0),
            ("low_cut", 180.0),
            ("mix", 0.22),
        ],
    },
    Preset {
        name: "Sparse Plate",
        tags: &["sparse", "grainy", "lofi", "experimental"],
        params: &[
            ("diffusion", 0.1),
            ("decay", 2.5),
            ("modulation", 0.0),
            ("mix", 0.3),
        ],
    },
    Preset {
        name: "Guitar Plate",
        tags: &["guitar", "warm", "medium"],
        params: &[
            ("predelay", 25.0),
            ("decay", 2.0),
            ("damping", 5_500.0),
            ("bandwidth", 8_000.0),
            ("low_cut", 150.0),
            ("mix", 0.25),
        ],
    },
];

/// Dattorro's delays are given at this rate; they scale with the sample rate.
const REF_SR: f32 = 29_761.0;
const MAX_PREDELAY_S: f32 = 1.0;
/// Size 0 shrinks the tank to this fraction of Dattorro's lengths, size 1 grows it to `MAX_SCALE`.
const MIN_SCALE: f32 = 0.35;
const MAX_SCALE: f32 = 1.3;
/// Excursion of the modulated allpasses at full modulation, reference samples.
const MOD_EXCURSION: f32 = 16.0;
/// How long a size change takes to slide the delays, ms.
const SIZE_GLIDE_MS: f32 = 50.0;

const INPUT_DIFFUSERS: [f32; 4] = [142.0, 107.0, 379.0, 277.0];
/// Per half: modulated allpass, delay, allpass, delay.
const HALF: [[f32; 4]; 2] = [
    [672.0, 4453.0, 1800.0, 3720.0],
    [908.0, 4217.0, 2656.0, 3163.0],
];
/// Output taps (reference samples): (half, element, position, sign). Elements: 1 = first delay,
/// 2 = second allpass, 3 = second delay.
/// (half, element, position, sign).
type Tap = (usize, usize, f32, f32);
const TAPS_L: [Tap; 7] = [
    (1, 1, 266.0, 1.0),
    (1, 1, 2974.0, 1.0),
    (1, 2, 1913.0, -1.0),
    (1, 3, 1996.0, 1.0),
    (0, 1, 1990.0, -1.0),
    (0, 2, 187.0, -1.0),
    (0, 3, 1066.0, -1.0),
];
const TAPS_R: [Tap; 7] = [
    (0, 1, 353.0, 1.0),
    (0, 1, 3627.0, 1.0),
    (0, 2, 1228.0, -1.0),
    (0, 3, 2673.0, 1.0),
    (1, 1, 2111.0, -1.0),
    (1, 2, 335.0, -1.0),
    (1, 3, 121.0, -1.0),
];

/// A Schroeder allpass whose line can also be tapped for the output.
struct Ap {
    line: DelayLine,
    delay: f32,
}

impl Ap {
    fn new(max: f32) -> Self {
        Self {
            line: DelayLine::new(max.ceil() as usize + 4),
            delay: max,
        }
    }

    #[inline]
    fn process(&mut self, x: f32, gain: f32, offset: f32) -> f32 {
        let d = self.line.read((self.delay + offset - 1.0).max(0.0));
        let v = x + gain * d;
        self.line.write(v);
        d - gain * v
    }
}

struct Half {
    ap1: Ap,
    d1: DelayLine,
    damp: OnePole,
    ap2: Ap,
    d2: DelayLine,
    len_d1: f32,
    len_d2: f32,
    out: f32,
}

pub struct PlateReverb {
    sr: f32,
    /// Reference samples to device samples.
    k: f32,
    predelay_ms: f32,
    sync: bool,
    division: usize,
    bpm: f32,
    decay: f32,
    size: f32,
    diffusion: f32,
    modulation: f32,
    width: f32,
    mix: f32,
    /// Loop gain, gliding with the size so the decay follows it smoothly.
    gain: Smoother,
    /// Delay length scale from size, gliding so a size change slides the tank's delays (a
    /// brief pitch bend) instead of jumping them.
    length: Smoother,
    pre: DelayLine,
    pre_time: Smoother,
    band: OnePole,
    diffusers: [Ap; 4],
    halves: [Half; 2],
    lfo: Lfo,
    low_cut: [OnePole; 2],
}

impl PlateReverb {
    pub fn new(sample_rate: f32) -> Self {
        let k = sample_rate / REF_SR;
        let big = k * MAX_SCALE;
        let half = |h: [f32; 4]| Half {
            ap1: Ap::new((h[0] + MOD_EXCURSION + 2.0) * big),
            d1: DelayLine::new((h[1] * big) as usize + 4),
            damp: OnePole::default(),
            ap2: Ap::new(h[2] * big),
            d2: DelayLine::new((h[3] * big) as usize + 4),
            len_d1: h[1] * k,
            len_d2: h[3] * k,
            out: 0.0,
        };
        let mut p = Self {
            sr: sample_rate,
            k,
            predelay_ms: 10.0,
            sync: false,
            division: 2,
            bpm: 120.0,
            decay: 2.2,
            size: 0.7,
            diffusion: 0.75,
            modulation: 0.3,
            width: 1.0,
            mix: 0.25,
            gain: Smoother::new(0.5, SIZE_GLIDE_MS, sample_rate),
            length: Smoother::new(1.0, SIZE_GLIDE_MS, sample_rate),
            pre: DelayLine::with_seconds(MAX_PREDELAY_S, sample_rate),
            pre_time: Smoother::new(0.0, 50.0, sample_rate),
            band: OnePole::default(),
            diffusers: INPUT_DIFFUSERS.map(|d| Ap::new(d * big)),
            halves: [half(HALF[0]), half(HALF[1])],
            lfo: Lfo::new(LfoShape::Sine),
            low_cut: Default::default(),
        };
        p.lfo.set_rate(0.9, sample_rate);
        p.set_damping(7_000.0);
        p.band.set(12_000.0, sample_rate);
        p.set_low_cut(120.0);
        p.update();
        p.snap();
        p
    }

    /// Settles the glides on their targets.
    fn snap(&mut self) {
        self.pre_time.snap();
        self.gain.snap();
        self.length.snap();
        self.set_lengths(self.length.value * self.k);
    }

    /// The tank's delay lengths for a length scale `s` (device samples per reference sample).
    fn set_lengths(&mut self, s: f32) {
        for (i, d) in self.diffusers.iter_mut().enumerate() {
            d.delay = INPUT_DIFFUSERS[i] * s;
        }
        for (h, len) in self.halves.iter_mut().zip(HALF) {
            h.ap1.delay = len[0] * s;
            h.len_d1 = len[1] * s;
            h.ap2.delay = len[2] * s;
            h.len_d2 = len[3] * s;
        }
    }

    fn set_damping(&mut self, hz: f32) {
        for h in &mut self.halves {
            h.damp.set(hz, self.sr);
        }
    }

    fn set_low_cut(&mut self, hz: f32) {
        for f in &mut self.low_cut {
            f.set(hz, self.sr);
        }
    }

    fn scale(&self) -> f32 {
        MIN_SCALE + (MAX_SCALE - MIN_SCALE) * self.size
    }

    /// Delay lengths from size, the loop gain from decay, the predelay from time or tempo.
    fn update(&mut self) {
        self.length.target = self.scale();
        let s = self.scale() * self.k;
        let loop_samples: f32 = HALF.iter().flatten().sum::<f32>() * s;
        // The decay gain is applied twice in each half, four times per trip round the figure
        // eight: -60 dB over `decay` seconds.
        let trip = loop_samples / self.sr;
        self.gain.target = 10f32.powf(-3.0 * trip / (4.0 * self.decay)).min(0.9995);
        let ms = if self.sync {
            60_000.0 / self.bpm * DIVISION_BEATS[self.division]
        } else {
            self.predelay_ms
        };
        self.pre_time.target = (ms * 0.001 * self.sr).clamp(0.0, MAX_PREDELAY_S * self.sr - 4.0);
    }
}

impl Effect for PlateReverb {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_param(&mut self, id: &str, value: f32) {
        match id {
            "predelay" => self.predelay_ms = value.clamp(0.0, 250.0),
            "sync" => self.sync = value >= 0.5,
            "division" => {
                self.division = value.round().clamp(0.0, (DIVISIONS.len() - 1) as f32) as usize
            }
            "decay" => self.decay = value.clamp(0.2, 12.0),
            "size" => self.size = value.clamp(0.0, 1.0),
            "diffusion" => self.diffusion = value.clamp(0.0, 1.0),
            "damping" => self.set_damping(value.clamp(1_000.0, 18_000.0)),
            "modulation" => self.modulation = value.clamp(0.0, 1.0),
            "bandwidth" => self.band.set(value.clamp(1_000.0, 20_000.0), self.sr),
            "low_cut" => self.set_low_cut(value.clamp(20.0, 1_000.0)),
            "width" => self.width = value.clamp(0.0, 1.0),
            "mix" => self.mix = value.clamp(0.0, 1.0),
            _ => return,
        }
        self.update();
    }

    fn set_tempo(&mut self, bpm: f32) {
        self.bpm = bpm.clamp(20.0, 999.0);
        self.update();
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let in_diff = [0.75, 0.75, 0.625, 0.625].map(|g| g * self.diffusion);
        let dd1 = -0.7 * self.diffusion.sqrt();
        let dd2 = (0.5 * self.diffusion.sqrt()).min(0.5);
        let excursion = MOD_EXCURSION * self.k * self.modulation;
        let keep = 0.5 + 0.5 * self.width;
        let out_gain = 0.6;
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let g = self.gain.next();
            if self.length.value != self.length.target {
                self.length.next();
                if (self.length.value - self.length.target).abs() < 1e-6 {
                    self.length.snap();
                }
                self.set_lengths(self.length.value * self.k);
            }
            let s = self.length.value * self.k;
            let (dl, dr) = (*l, *r);
            self.pre.write(0.5 * (dl + dr));
            let mut x = self.pre.read(self.pre_time.next());
            x = self.band.lowpass(x);
            for (d, gd) in self.diffusers.iter_mut().zip(in_diff) {
                x = d.process(x, gd, 0.0);
            }
            self.lfo.advance();
            let m = [
                self.lfo.value_at(0.0) * excursion,
                self.lfo.value_at(0.25) * excursion,
            ];
            // Each half is fed by the input plus the other half's last output.
            let feed = [self.halves[1].out, self.halves[0].out];
            for ((h, fb), mi) in self.halves.iter_mut().zip(feed).zip(m) {
                let a = h.ap1.process(x + fb * g, dd1, mi);
                h.d1.write(a);
                let y = h.damp.lowpass(h.d1.read(h.len_d1)) * g;
                let y = h.ap2.process(y, dd2, 0.0);
                h.d2.write(y);
                h.out = h.d2.read(h.len_d2);
            }
            let tap = |taps: &[Tap; 7], hs: &[Half; 2]| -> f32 {
                taps.iter()
                    .map(|&(hi, el, pos, sign)| {
                        let h = &hs[hi];
                        let n = pos * s;
                        sign * match el {
                            1 => h.d1.read(n),
                            2 => h.ap2.line.read(n),
                            _ => h.d2.read(n),
                        }
                    })
                    .sum()
            };
            let a = tap(&TAPS_L, &self.halves) * out_gain;
            let b = tap(&TAPS_R, &self.halves) * out_gain;
            let wl = self.low_cut[0].highpass(a * keep + b * (1.0 - keep));
            let wr = self.low_cut[1].highpass(b * keep + a * (1.0 - keep));
            *l = dl * (1.0 - self.mix) + wl * self.mix;
            *r = dr * (1.0 - self.mix) + wr * self.mix;
        }
    }

    fn reset(&mut self) {
        self.pre.clear();
        self.snap();
        self.band.reset();
        for d in &mut self.diffusers {
            d.line.clear();
        }
        for h in &mut self.halves {
            h.ap1.line.clear();
            h.d1.clear();
            h.damp.reset();
            h.ap2.line.clear();
            h.d2.clear();
            h.out = 0.0;
        }
        self.lfo.set_phase(0.0);
        self.low_cut.iter_mut().for_each(OnePole::reset);
    }

    fn presets(&self) -> &'static [Preset] {
        PRESETS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn impulse_tail(p: &mut PlateReverb, n: usize) -> Vec<f32> {
        p.reset();
        let mut l = vec![0.0; n];
        let mut r = vec![0.0; n];
        l[0] = 1.0;
        r[0] = 1.0;
        p.process(&mut l, &mut r);
        l.iter().zip(&r).map(|(a, b)| 0.5 * (a + b)).collect()
    }

    /// Energy in dB of 50 ms windows starting at `t` seconds.
    fn level_db(x: &[f32], sr: f32, t: f32) -> f32 {
        let a = (t * sr) as usize;
        let e: f32 = x[a..a + (0.05 * sr) as usize].iter().map(|v| v * v).sum();
        10.0 * (e + 1e-30).log10()
    }

    #[test]
    fn stable_in_range_and_tail_decays() {
        for p in PRESETS {
            for (id, v) in p.params {
                let info = INFO.params.iter().find(|i| i.id == *id).expect(id);
                assert!(*v >= info.min && *v <= info.max, "{} {id}", p.name);
            }
        }
        let sr = 48_000.0;
        // Longest, biggest, most modulated: stays bounded on noise.
        let mut p = PlateReverb::new(sr);
        for (id, v) in [
            ("decay", 12.0),
            ("size", 1.0),
            ("modulation", 1.0),
            ("mix", 1.0),
        ] {
            p.set_param(id, v);
        }
        p.set_param("damping", 18_000.0);
        let mut l: Vec<f32> = (0..24_000)
            .map(|i| ((i * 7919) % 200) as f32 / 100.0 - 1.0)
            .collect();
        let mut r = l.clone();
        p.process(&mut l, &mut r);
        let mut l2 = vec![0.0; 24_000];
        let mut r2 = vec![0.0; 24_000];
        p.process(&mut l2, &mut r2);
        assert!(l
            .iter()
            .chain(&r)
            .chain(&l2)
            .chain(&r2)
            .all(|x| x.is_finite() && x.abs() <= 2.0));
        assert!(
            l2[20_000..].iter().any(|x| x.abs() > 1e-3),
            "a long plate still rings"
        );

        // Short decay: the tail is gone within a second.
        let mut p = PlateReverb::new(sr);
        p.set_param("decay", 0.3);
        p.set_param("mix", 1.0);
        let y = impulse_tail(&mut p, 48_000);
        let tail = y[43_200..].iter().fold(0f32, |m, x| m.max(x.abs()));
        assert!(tail < 1e-3, "tail {tail}");
    }

    #[test]
    fn decay_time_tracks_the_parameter() {
        let sr = 48_000.0;
        for decay in [0.5, 1.0] {
            let mut p = PlateReverb::new(sr);
            p.set_param("decay", decay);
            p.set_param("predelay", 0.0);
            p.set_param("mix", 1.0);
            let y = impulse_tail(&mut p, 48_000);
            // Slope between 0.15 s and 0.15 s + decay/2, extrapolated to 60 dB.
            let t0 = 0.15;
            let t1 = t0 + 0.5 * decay;
            let rt60 = 60.0 * (t1 - t0) / (level_db(&y, sr, t0) - level_db(&y, sr, t1));
            assert!(
                (rt60 / decay - 1.0).abs() < 0.35,
                "decay {decay}: rt60 {rt60}"
            );
        }
    }

    #[test]
    fn synced_predelay_follows_tempo() {
        let sr = 48_000.0;
        let mut p = PlateReverb::new(sr);
        p.set_param("mix", 1.0);
        p.set_param("diffusion", 0.0);
        p.set_param("sync", 1.0);
        p.set_param("division", 5.0); // 1/8: 250 ms at 120 BPM, 500 ms at 60
        let onset = |p: &mut PlateReverb, bpm: f32| {
            p.set_tempo(bpm);
            let y = impulse_tail(p, 36_000);
            y.iter().position(|x| x.abs() > 1e-4).unwrap()
        };
        let fast = onset(&mut p, 120.0);
        let slow = onset(&mut p, 60.0);
        assert!((slow - fast).abs_diff(12_000) < 16, "{fast} -> {slow}");
    }
}
