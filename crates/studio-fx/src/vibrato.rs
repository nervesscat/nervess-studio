//! Vibrato: pure pitch modulation from a 100% wet, swept short delay. Free mode has sine,
//! triangle or smoothed-random sweeps, free or tempo-synced, with the depth set in cents (the
//! sweep is sized from the depth and the rate so the pitch swing stays as set). The scanner
//! modes are the tonewheel organ's vibrato (V1–V3) and chorus (C1–C3, vibrato mixed with the
//! dry signal), at its fixed scanner speed.
//!
//! Latency: the sweep is centred on a fixed 5 ms delay (the longest sweep it can make), and
//! `latency()` reports it so delay compensation lines the track up again. The dry signal used
//! by Mix and by the chorus modes is taken from the same line, so it stays aligned.

use studio_device::{DeviceInfo, DeviceRole, Effect, ParamInfo, Preset, Unit};
use studio_dsp::{DelayLine, Drift, Lfo, LfoShape, Smoother};

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "fx.vibrato",
    name: "Vibrato",
    role: DeviceRole::Effect,
    category: "Modulation",
    description: "Pitch vibrato: sine, triangle or random sweeps in cents, free or tempo \
                  synced, stereo phase, plus the tonewheel organ's V1–V3 / C1–C3 scanner \
                  vibrato and chorus. Singers, strings, tape warble, organ.",
    params: &[
        ParamInfo::choice("mode", "Mode", MODES, 0),
        ParamInfo::choice("shape", "Shape", &["Sine", "Triangle", "Random"], 0),
        ParamInfo::new("rate", "Rate", 0.1, 14.0, 5.5, Unit::Hz).group("Rate"),
        ParamInfo::new("sync", "Sync", 0.0, 1.0, 0.0, Unit::Toggle).group("Rate"),
        ParamInfo::choice("division", "Division", DIVISIONS, 7).group("Rate"),
        ParamInfo::new("depth", "Depth", 0.0, 100.0, 25.0, Unit::Cents),
        ParamInfo::new("stereo", "Stereo Phase", 0.0, 1.0, 0.0, Unit::Normal),
        ParamInfo::new("mix", "Mix", 0.0, 1.0, 1.0, Unit::Normal),
    ],
};

const MODES: &[&str] = &["Free", "V1", "V2", "V3", "C1", "C2", "C3"];

const DIVISIONS: &[&str] = &[
    "1/1", "1/2", "1/2.", "1/2T", "1/4", "1/4.", "1/4T", "1/8", "1/8.", "1/8T", "1/16", "1/16.",
    "1/16T", "1/32",
];
/// Beats (quarter notes) per LFO cycle for each division.
const DIVISION_BEATS: [f32; 14] = [
    4.0,
    2.0,
    3.0,
    4.0 / 3.0,
    1.0,
    1.5,
    2.0 / 3.0,
    0.5,
    0.75,
    1.0 / 3.0,
    0.25,
    0.375,
    1.0 / 6.0,
    0.125,
];

static PRESETS: &[Preset] = &[
    Preset {
        name: "Classic Vibrato",
        tags: &["classic", "vocal", "strings", "subtle"],
        params: &[("rate", 5.5), ("depth", 25.0)],
    },
    Preset {
        name: "Opera",
        tags: &["vocal", "deep", "expressive"],
        params: &[("rate", 6.0), ("depth", 45.0)],
    },
    Preset {
        name: "Wide Warble",
        tags: &["stereo", "wide", "synth", "pad"],
        params: &[("rate", 4.5), ("depth", 20.0), ("stereo", 0.5)],
    },
    Preset {
        name: "Seasick",
        tags: &["random", "lofi", "detuned", "wobbly"],
        params: &[
            ("shape", 2.0),
            ("rate", 1.5),
            ("depth", 45.0),
            ("stereo", 0.4),
        ],
    },
    Preset {
        name: "Warped Tape",
        tags: &["tape", "random", "lofi", "subtle"],
        params: &[("shape", 2.0), ("rate", 0.8), ("depth", 12.0)],
    },
    Preset {
        name: "Synced Eighths",
        tags: &["sync", "rhythmic", "synth"],
        params: &[
            ("shape", 1.0),
            ("sync", 1.0),
            ("division", 7.0),
            ("depth", 35.0),
        ],
    },
    Preset {
        name: "Chorus Vibrato",
        tags: &["chorus", "mix", "guitar", "shimmer"],
        params: &[
            ("rate", 5.0),
            ("depth", 30.0),
            ("mix", 0.5),
            ("stereo", 0.25),
        ],
    },
    Preset {
        name: "Scanner V3",
        tags: &["organ", "scanner", "vibrato", "hammond"],
        params: &[("mode", 3.0)],
    },
    Preset {
        name: "Scanner C3",
        tags: &["organ", "scanner", "chorus", "hammond", "gospel"],
        params: &[("mode", 6.0)],
    },
    Preset {
        name: "Scanner C1",
        tags: &["organ", "scanner", "chorus", "subtle"],
        params: &[("mode", 4.0)],
    },
];

/// The longest sweep either side of the centre, in seconds. Deep, slow settings are limited
/// by it (50 cents is reachable down to about 1.9 Hz with a sine).
const MAX_SWEEP: f32 = 0.005;
/// Sweep slope per unit rate of the random glide, sized so its typical swings are about the
/// depth (the steepest possible glide, a full -1 to 1 segment, peaks at π and goes about 1.5
/// times as far).
const RANDOM_SLOPE: f32 = 2.0;
/// The tonewheel organ's scanner speed.
const SCANNER_HZ: f32 = 6.9;
/// Scanner sweep either side of the centre for V1/C1, V2/C2, V3/C3, in seconds.
const SCANNER_SWEEP: [f32; 3] = [0.0002, 0.0004, 0.0007];

pub struct Vibrato {
    sr: f32,
    mode: usize,
    shape: usize,
    rate: f32,
    sync: bool,
    division: usize,
    bpm: f32,
    depth: f32,
    stereo: f32,
    mix: Smoother,
    lfo: Lfo,
    drift: [Drift; 2],
    /// Sweep amplitude in samples.
    sweep: Smoother,
    /// Sweep centre in samples (the latency).
    centre: usize,
    lines: [DelayLine; 2],
}

impl Vibrato {
    pub fn new(sample_rate: f32) -> Self {
        let centre = (MAX_SWEEP * sample_rate).ceil() as usize + 2;
        let mut v = Self {
            sr: sample_rate,
            mode: 0,
            shape: 0,
            rate: 5.5,
            sync: false,
            division: 7,
            bpm: 120.0,
            depth: 25.0,
            stereo: 0.0,
            mix: Smoother::new(1.0, 20.0, sample_rate),
            lfo: Lfo::new(LfoShape::Sine),
            drift: [Drift::new(0x2545_f491), Drift::new(0x9e37_79b9)],
            sweep: Smoother::new(0.0, 30.0, sample_rate),
            centre,
            lines: [
                DelayLine::new(2 * centre + 8),
                DelayLine::new(2 * centre + 8),
            ],
        };
        v.update();
        v.reset();
        v
    }

    /// The LFO rate in Hz from the rate, the tempo or the scanner.
    fn rate_hz(&self) -> f32 {
        if self.mode > 0 {
            SCANNER_HZ
        } else if self.sync {
            (self.bpm / 60.0 / DIVISION_BEATS[self.division]).clamp(0.05, 30.0)
        } else {
            self.rate
        }
    }

    /// Sets the LFO rate and sizes the sweep for the depth: the pitch ratio is one minus the
    /// delay's slope, so a swing of `c` cents needs a peak slope of `2^(c/1200) - 1`. A sine
    /// sweep of amplitude `A` seconds peaks at slope `2πfA`, a triangle at `4fA`, the random
    /// glide (cosine segments between values in -1..1) at most `πfA`, typically well below.
    fn update(&mut self) {
        let f = self.rate_hz();
        self.lfo.set_rate(f, self.sr);
        for d in &mut self.drift {
            d.set_rate(f, self.sr);
        }
        self.lfo.shape = if self.mode > 0 || self.shape == 1 {
            LfoShape::Triangle
        } else {
            LfoShape::Sine
        };
        let seconds = if self.mode > 0 {
            SCANNER_SWEEP[(self.mode - 1) % 3]
        } else {
            let slope = 2f32.powf(self.depth / 1_200.0) - 1.0;
            let per = match self.shape {
                0 => std::f32::consts::TAU,
                1 => 4.0,
                _ => RANDOM_SLOPE,
            };
            (slope / (per * f)).min(MAX_SWEEP)
        };
        self.sweep.target = seconds * self.sr;
    }
}

/// A triangle with rounded turnarounds (the scanner's pickup crosses its plates gradually):
/// steeper through the middle by 1.5 and flat at the ends.
#[inline]
fn rounded(t: f32) -> f32 {
    t * (1.5 - 0.5 * t * t)
}

impl Effect for Vibrato {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_param(&mut self, id: &str, value: f32) {
        match id {
            "mode" => self.mode = value.round().clamp(0.0, (MODES.len() - 1) as f32) as usize,
            "shape" => self.shape = value.round().clamp(0.0, 2.0) as usize,
            "rate" => self.rate = value.clamp(0.1, 14.0),
            "sync" => self.sync = value >= 0.5,
            "division" => {
                self.division = value.round().clamp(0.0, (DIVISIONS.len() - 1) as f32) as usize
            }
            "depth" => self.depth = value.clamp(0.0, 100.0),
            "stereo" => self.stereo = value.clamp(0.0, 1.0),
            "mix" => {
                self.mix.target = value.clamp(0.0, 1.0);
                return;
            }
            _ => return,
        }
        self.update();
    }

    fn set_tempo(&mut self, bpm: f32) {
        self.bpm = bpm.clamp(20.0, 999.0);
        self.update();
    }

    /// Synced, the LFO is locked to the song: a cycle starts on every division from the top,
    /// wherever playback starts or loops.
    fn set_position(&mut self, beats: f64) {
        if self.mode == 0
            && self.sync
            && (0.05..=30.0).contains(&(self.bpm / 60.0 / DIVISION_BEATS[self.division]))
        {
            let cycles = beats / DIVISION_BEATS[self.division] as f64;
            self.lfo.set_phase(cycles.rem_euclid(1.0) as f32);
        }
    }

    fn latency(&self) -> usize {
        self.centre
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let centre = self.centre as f32;
        let scanner = self.mode > 0;
        let chorus = self.mode >= 4;
        let random = !scanner && self.shape == 2;
        // Random: the right channel glides from the left's path to its own as Stereo rises.
        let blend = (2.0 * self.stereo).min(1.0);
        let [la, lb] = &mut self.lines;
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            la.write(*l);
            lb.write(*r);
            let (ml, mr) = if random {
                let a = self.drift[0].next();
                let b = self.drift[1].next();
                (a, a + (b - a) * blend)
            } else {
                self.lfo.advance();
                let a = self.lfo.value_at(0.0);
                let b = self.lfo.value_at(self.stereo);
                if scanner {
                    (rounded(a), rounded(b))
                } else {
                    (a, b)
                }
            };
            let sweep = self.sweep.next();
            let mut wl = la.read_cubic(centre + sweep * ml);
            let mut wr = lb.read_cubic(centre + sweep * mr);
            let dry_l = la.tap(self.centre);
            let dry_r = lb.tap(self.centre);
            if chorus {
                // The organ's chorus: the scanned signal with the unscanned one, which is
                // the sweep's shortest delay earlier.
                wl = 0.5 * (wl + la.read_cubic(centre - sweep));
                wr = 0.5 * (wr + lb.read_cubic(centre - sweep));
            }
            let mix = self.mix.next();
            *l = dry_l + (wl - dry_l) * mix;
            *r = dry_r + (wr - dry_r) * mix;
        }
    }

    fn reset(&mut self) {
        for l in &mut self.lines {
            l.clear();
        }
        self.lfo.set_phase(0.0);
        self.drift = [Drift::new(0x2545_f491), Drift::new(0x9e37_79b9)];
        self.update();
        self.sweep.snap();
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
            .map(|i| 0.5 * (i as f32 * hz / SR * std::f32::consts::TAU).sin())
            .collect()
    }

    /// Instantaneous frequency in cents from 1 kHz, from interpolated rising zero crossings,
    /// as `(time in samples, cents)`.
    fn pitch_track(x: &[f32]) -> Vec<(f32, f32)> {
        let mut out = Vec::new();
        let mut last: Option<f32> = None;
        for i in 1..x.len() {
            if x[i - 1] < 0.0 && x[i] >= 0.0 {
                let t = (i - 1) as f32 + x[i - 1] / (x[i - 1] - x[i]);
                if let Some(p) = last {
                    let hz = SR / (t - p);
                    out.push((t, 1_200.0 * (hz / 1_000.0).log2()));
                }
                last = Some(t);
            }
        }
        out
    }

    #[test]
    fn presets_in_range_bounded_and_tail_dies() {
        for p in PRESETS {
            for (id, v) in p.params {
                let info = INFO.params.iter().find(|i| i.id == *id).expect(id);
                assert!(*v >= info.min && *v <= info.max, "{} {id}", p.name);
            }
        }
        for (mode, shape, rate, depth) in [
            (0.0, 0.0, 0.1, 100.0),
            (0.0, 1.0, 14.0, 100.0),
            (0.0, 2.0, 14.0, 100.0),
            (6.0, 0.0, 5.0, 0.0),
        ] {
            let mut fx = Vibrato::new(SR);
            fx.set_param("mode", mode);
            fx.set_param("shape", shape);
            fx.set_param("rate", rate);
            fx.set_param("depth", depth);
            fx.set_param("stereo", 1.0);
            fx.reset();
            let mut l: Vec<f32> = (0..24_000)
                .map(|i| ((i * 7919) % 200) as f32 / 100.0 - 1.0)
                .collect();
            let mut r = l.clone();
            fx.process(&mut l, &mut r);
            assert!(l.iter().chain(&r).all(|x| x.is_finite() && x.abs() <= 2.0));
            let mut l = vec![0.0; 4_800];
            let mut r = vec![0.0; 4_800];
            fx.process(&mut l, &mut r);
            let tail = l[960..]
                .iter()
                .chain(&r[960..])
                .fold(0f32, |m, x| m.max(x.abs()));
            assert!(tail < 1e-3, "mode {mode} tail {tail}");
        }
    }

    #[test]
    fn pitch_swings_by_the_depth_and_the_level_is_kept() {
        let mut fx = Vibrato::new(SR);
        fx.set_param("rate", 5.0);
        fx.set_param("depth", 50.0);
        fx.set_param("stereo", 0.5);
        fx.reset();
        let x = sine(1_000.0, 48_000);
        let (mut l, mut r) = (x.clone(), x.clone());
        fx.process(&mut l, &mut r);
        let skip = 2_400;
        for ch in [&l, &r] {
            let track = pitch_track(&ch[skip..]);
            let hi = track.iter().map(|p| p.1).fold(f32::MIN, f32::max);
            let lo = track.iter().map(|p| p.1).fold(f32::MAX, f32::min);
            assert!(
                (hi - 50.0).abs() < 6.0 && (lo + 50.0).abs() < 6.0,
                "{lo} {hi}"
            );
        }
        // Stereo phase 0.5: the channels bend in opposite directions.
        let (tl, tr) = (pitch_track(&l[skip..]), pitch_track(&r[skip..]));
        let n = tl.len().min(tr.len());
        let corr: f32 = (0..n).map(|i| tl[i].1 * tr[i].1).sum();
        assert!(corr < 0.0);
        // A pure pitch modulation leaves the level alone.
        let rms = |v: &[f32]| (v.iter().map(|x| x * x).sum::<f32>() / v.len() as f32).sqrt();
        let db = 20.0 * (rms(&l[skip..]) / rms(&x[skip..])).log10();
        assert!(db.abs() < 0.1, "level {db} dB");

        // At zero depth it is the input, delayed by exactly the reported latency.
        fx.set_param("depth", 0.0);
        fx.reset();
        let (mut l, mut r) = (x.clone(), x.clone());
        fx.process(&mut l, &mut r);
        let lat = fx.latency();
        assert_eq!(lat, 242);
        assert!(l[lat..].iter().zip(&x).all(|(y, x)| (y - x).abs() < 1e-6));
    }

    #[test]
    fn synced_rate_follows_the_tempo() {
        let mut fx = Vibrato::new(SR);
        fx.set_param("sync", 1.0);
        fx.set_param("division", 4.0);
        fx.set_tempo(150.0);
        // A quarter at 150 BPM is 0.4 s: 2.5 Hz.
        assert!((fx.rate_hz() - 2.5).abs() < 1e-4);
        fx.set_param("mode", 3.0);
        assert_eq!(fx.rate_hz(), SCANNER_HZ);
    }
}
