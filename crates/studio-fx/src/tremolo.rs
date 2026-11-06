//! Tremolo and autopan: the level (Tremolo), the stereo position (Autopan, equal power) or,
//! as in the Fender brownface amps, the lows and highs in antiphase (Harmonic: a phasey,
//! throbbing sweep rather than a plain volume wobble). Sine, triangle, square, saw up, saw
//! down or random steps, free or locked to the tempo, with the square, saw and random edges
//! smoothed to taste.

use studio_device::{DeviceInfo, DeviceRole, Effect, ParamInfo, Preset, Unit};
use studio_dsp::{Crossover2, LfoWave, ShapedLfo, Smoother};

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "fx.tremolo",
    name: "Tremolo",
    role: DeviceRole::Effect,
    category: "Modulation",
    description: "Tremolo, equal-power autopan and brownface harmonic tremolo: six LFO \
                  shapes (sine to random steps) with edge smoothing, free or synced \
                  (straight, dotted, triplet), stereo phase. Guitar, keys, pads, gated chops.",
    params: &[
        ParamInfo::choice("mode", "Mode", &["Tremolo", "Autopan", "Harmonic"], 0),
        ParamInfo::choice("shape", "Shape", SHAPES, 0),
        ParamInfo::new("rate", "Rate", 0.1, 20.0, 5.0, Unit::Hz).group("Rate"),
        ParamInfo::new("sync", "Sync", 0.0, 1.0, 0.0, Unit::Toggle).group("Rate"),
        ParamInfo::choice("division", "Division", DIVISIONS, 7).group("Rate"),
        ParamInfo::new("depth", "Depth", 0.0, 1.0, 0.6, Unit::Normal),
        ParamInfo::new("smooth", "Smooth", 0.0, 1.0, 0.3, Unit::Normal),
        ParamInfo::new("stereo", "Stereo Phase", 0.0, 1.0, 0.0, Unit::Normal),
        ParamInfo::new("split", "Split", 200.0, 2_000.0, 650.0, Unit::Hz),
        ParamInfo::new("mix", "Mix", 0.0, 1.0, 1.0, Unit::Normal),
    ],
};

const SHAPES: &[&str] = &["Sine", "Triangle", "Square", "Saw Up", "Saw Down", "Random"];
const WAVES: [LfoWave; 6] = [
    LfoWave::Sine,
    LfoWave::Triangle,
    LfoWave::Square,
    LfoWave::SawUp,
    LfoWave::SawDown,
    LfoWave::SampleHold,
];

const DIVISIONS: &[&str] = &[
    "1/1", "1/2", "1/2.", "1/2T", "1/4", "1/4.", "1/4T", "1/8", "1/8.", "1/8T", "1/16", "1/16.",
    "1/16T", "1/32", "1/64",
];
/// Beats (quarter notes) per LFO cycle for each division.
const DIVISION_BEATS: [f32; 15] = [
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
    0.0625,
];

static PRESETS: &[Preset] = &[
    Preset {
        name: "Vintage Amp",
        tags: &["guitar", "amp", "classic", "60s"],
        params: &[("rate", 5.5), ("depth", 0.6)],
    },
    Preset {
        name: "Brownface Harmonic",
        tags: &["guitar", "harmonic", "fender", "phasey"],
        params: &[("mode", 2.0), ("rate", 4.0), ("depth", 0.8)],
    },
    Preset {
        name: "Slow Harmonic Swirl",
        tags: &["harmonic", "pad", "keys", "slow"],
        params: &[
            ("mode", 2.0),
            ("rate", 1.2),
            ("depth", 1.0),
            ("split", 900.0),
            ("stereo", 0.25),
        ],
    },
    Preset {
        name: "Wide Autopan",
        tags: &["autopan", "wide", "pad", "keys"],
        params: &[("mode", 1.0), ("rate", 0.5), ("depth", 0.8)],
    },
    Preset {
        name: "Synced Pan Eighths",
        tags: &["autopan", "sync", "rhythmic", "edm"],
        params: &[
            ("mode", 1.0),
            ("sync", 1.0),
            ("division", 7.0),
            ("shape", 1.0),
            ("depth", 1.0),
        ],
    },
    Preset {
        name: "Sixteenth Chop",
        tags: &["chop", "gate", "sync", "square", "trance"],
        params: &[
            ("sync", 1.0),
            ("division", 10.0),
            ("shape", 2.0),
            ("smooth", 0.15),
            ("depth", 1.0),
        ],
    },
    Preset {
        name: "Triplet Pulse",
        tags: &["triplet", "sync", "pulse", "keys"],
        params: &[
            ("sync", 1.0),
            ("division", 9.0),
            ("shape", 4.0),
            ("smooth", 0.4),
            ("depth", 0.8),
        ],
    },
    Preset {
        name: "Sidechain Pump",
        tags: &["pump", "sidechain", "sync", "edm"],
        params: &[
            ("sync", 1.0),
            ("division", 4.0),
            ("shape", 3.0),
            ("smooth", 0.2),
            ("depth", 0.85),
        ],
    },
    Preset {
        name: "Random Steps",
        tags: &["random", "glitch", "sample and hold"],
        params: &[
            ("shape", 5.0),
            ("sync", 1.0),
            ("division", 10.0),
            ("smooth", 0.3),
            ("depth", 0.8),
            ("stereo", 0.5),
        ],
    },
    Preset {
        name: "Helicopter",
        tags: &["fast", "extreme", "fx"],
        params: &[
            ("rate", 16.0),
            ("shape", 2.0),
            ("smooth", 0.5),
            ("depth", 1.0),
        ],
    },
    Preset {
        name: "Ping-Pong Tremolo",
        tags: &["stereo", "ping-pong", "wide", "rhodes"],
        params: &[("rate", 4.0), ("depth", 0.7), ("stereo", 0.5)],
    },
];

/// Shortest edge smoothing (a click guard), in seconds, and the longest as a fraction of a
/// cycle.
const MIN_SMOOTH: f32 = 0.000_5;
const MAX_SMOOTH: f32 = 0.15;

pub struct Tremolo {
    sr: f32,
    mode: usize,
    rate: f32,
    sync: bool,
    division: usize,
    bpm: f32,
    smooth: f32,
    stereo: f32,
    lfo: ShapedLfo,
    /// Edge-smoothing coefficient and the smoothed LFO per channel.
    slew: f32,
    shaped: [f32; 2],
    depth: Smoother,
    mix: Smoother,
    bands: [Crossover2; 2],
}

impl Tremolo {
    pub fn new(sample_rate: f32) -> Self {
        let mut t = Self {
            sr: sample_rate,
            mode: 0,
            rate: 5.0,
            sync: false,
            division: 7,
            bpm: 120.0,
            smooth: 0.3,
            stereo: 0.0,
            lfo: ShapedLfo::new(LfoWave::Sine, 0x1234_5678),
            slew: 0.0,
            shaped: [0.0; 2],
            depth: Smoother::new(0.6, 10.0, sample_rate),
            mix: Smoother::new(1.0, 20.0, sample_rate),
            bands: [
                Crossover2::new(650.0, sample_rate),
                Crossover2::new(650.0, sample_rate),
            ],
        };
        t.update();
        t.reset();
        t
    }

    /// The LFO rate in Hz from the rate or the tempo.
    pub fn rate_hz(&self) -> f32 {
        if self.sync {
            (self.bpm / 60.0 / DIVISION_BEATS[self.division]).clamp(0.01, 40.0)
        } else {
            self.rate
        }
    }

    fn update(&mut self) {
        let hz = self.rate_hz();
        self.lfo.set_rate(hz, self.sr);
        let seconds = if self.lfo.wave.has_edges() {
            MIN_SMOOTH + self.smooth * MAX_SMOOTH / hz
        } else {
            0.0
        };
        self.slew = if seconds > 0.0 {
            (-1.0 / (seconds * self.sr)).exp()
        } else {
            0.0
        };
    }
}

impl Effect for Tremolo {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_param(&mut self, id: &str, value: f32) {
        match id {
            "mode" => self.mode = value.round().clamp(0.0, 2.0) as usize,
            "shape" => self.lfo.wave = WAVES[value.round().clamp(0.0, 5.0) as usize],
            "rate" => self.rate = value.clamp(0.1, 20.0),
            "sync" => self.sync = value >= 0.5,
            "division" => {
                self.division = value.round().clamp(0.0, (DIVISIONS.len() - 1) as f32) as usize
            }
            "depth" => self.depth.target = value.clamp(0.0, 1.0),
            "smooth" => self.smooth = value.clamp(0.0, 1.0),
            "stereo" => self.stereo = value.clamp(0.0, 1.0),
            "split" => {
                for b in &mut self.bands {
                    b.set(value.clamp(200.0, 2_000.0), self.sr);
                }
            }
            "mix" => self.mix.target = value.clamp(0.0, 1.0),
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
        let raw = self.bpm / 60.0 / DIVISION_BEATS[self.division];
        if self.sync && (0.01..=40.0).contains(&raw) {
            self.lfo
                .set_position(beats / DIVISION_BEATS[self.division] as f64);
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let k = self.slew;
        // Autopan is stereo by nature: both sides read the same LFO.
        let offset = if self.mode == 1 { 0.0 } else { self.stereo };
        let [bl, br] = &mut self.bands;
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            self.lfo.advance();
            let raw = [self.lfo.value_at(0.0), self.lfo.value_at(offset)];
            for (s, x) in self.shaped.iter_mut().zip(raw) {
                *s = x + (*s - x) * k;
            }
            let depth = self.depth.next();
            let (dl, dr) = (*l, *r);
            // Unipolar 0..1: 1 at the LFO's top, where the level is full.
            let ul = 0.5 + 0.5 * self.shaped[0];
            let ur = 0.5 + 0.5 * self.shaped[1];
            let (wl, wr) = match self.mode {
                0 => (
                    dl * (1.0 - depth * (1.0 - ul)),
                    dr * (1.0 - depth * (1.0 - ur)),
                ),
                1 => {
                    // Equal power, unity in the centre: gl² + gr² = 2 everywhere.
                    let angle = (1.0 + depth * self.shaped[0]) * std::f32::consts::FRAC_PI_4;
                    let (s, c) = angle.sin_cos();
                    let g = std::f32::consts::SQRT_2;
                    (dl * c * g, dr * s * g)
                }
                _ => {
                    // Brownface: the lows swell while the highs dip, and back.
                    let (ll, lh) = bl.process(dl);
                    let (rl, rh) = br.process(dr);
                    (
                        ll * (1.0 - depth * (1.0 - ul)) + lh * (1.0 - depth * ul),
                        rl * (1.0 - depth * (1.0 - ur)) + rh * (1.0 - depth * ur),
                    )
                }
            };
            let mix = self.mix.next();
            *l = dl + (wl - dl) * mix;
            *r = dr + (wr - dr) * mix;
        }
    }

    fn reset(&mut self) {
        self.lfo.reset(0.0);
        let v = self.lfo.value_at(0.0);
        self.shaped = [v, self.lfo.value_at(self.stereo)];
        for b in &mut self.bands {
            b.reset();
        }
        self.depth.snap();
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

    #[test]
    fn presets_in_range_bounded_and_tail_dies() {
        for p in PRESETS {
            for (id, v) in p.params {
                let info = INFO.params.iter().find(|i| i.id == *id).expect(id);
                assert!(*v >= info.min && *v <= info.max, "{} {id}", p.name);
            }
        }
        for mode in 0..3 {
            for shape in 0..6 {
                let mut fx = Tremolo::new(SR);
                fx.set_param("mode", mode as f32);
                fx.set_param("shape", shape as f32);
                fx.set_param("rate", 20.0);
                fx.set_param("depth", 1.0);
                fx.set_param("smooth", 0.0);
                fx.set_param("stereo", 1.0);
                fx.reset();
                let mut l: Vec<f32> = (0..9_600)
                    .map(|i| ((i * 7919) % 200) as f32 / 100.0 - 1.0)
                    .collect();
                let mut r = l.clone();
                fx.process(&mut l, &mut r);
                assert!(l.iter().chain(&r).all(|x| x.is_finite() && x.abs() <= 2.0));
                let mut l = vec![0.0; 4_800];
                let mut r = vec![0.0; 4_800];
                fx.process(&mut l, &mut r);
                let tail = l[480..]
                    .iter()
                    .chain(&r[480..])
                    .fold(0f32, |m, x| m.max(x.abs()));
                assert!(tail < 1e-3, "mode {mode} shape {shape} tail {tail}");
            }
        }
    }

    #[test]
    fn synced_period_matches_the_tempo() {
        // Quarter notes at 120 BPM: 2 Hz, one cycle per 24 000 samples. Dotted eighths at
        // 160 BPM: 0.28125 s, 13 500 samples.
        for (bpm, division, period) in [(120.0, 4.0, 24_000), (160.0, 8.0, 13_500)] {
            let mut fx = Tremolo::new(SR);
            fx.set_param("sync", 1.0);
            fx.set_param("division", division);
            fx.set_param("depth", 1.0);
            fx.set_param("shape", 2.0);
            fx.set_param("smooth", 0.0);
            fx.set_tempo(bpm);
            fx.reset();
            let mut l = vec![1.0; 2 * period + 100];
            let mut r = l.clone();
            fx.process(&mut l, &mut r);
            // The square drops to silence half way through each cycle.
            let falls: Vec<usize> = (1..l.len())
                .filter(|&i| l[i - 1] >= 0.5 && l[i] < 0.5)
                .collect();
            assert_eq!(falls.len(), 2, "{falls:?}");
            assert!(falls[0].abs_diff(period / 2) <= 30, "{falls:?}");
            assert!(
                (falls[1] - falls[0]).abs_diff(period) <= 1,
                "{falls:?} {period}"
            );
            assert!(l[falls[0] + 480] < 1e-3);
        }
    }

    #[test]
    fn autopan_is_equal_power() {
        let mut fx = Tremolo::new(SR);
        fx.set_param("mode", 1.0);
        fx.set_param("depth", 1.0);
        fx.set_param("rate", 3.0);
        fx.reset();
        let mut l = vec![0.5; 24_000];
        let mut r = l.clone();
        fx.process(&mut l, &mut r);
        for (a, b) in l.iter().zip(&r) {
            assert!((a * a + b * b - 0.5).abs() < 1e-4, "{a} {b}");
        }
        let swing = l
            .iter()
            .zip(&r)
            .fold(0f32, |m, (a, b)| m.max((a - b).abs()));
        assert!(swing > 0.69, "pans hard left and right: {swing}");
    }

    #[test]
    fn synced_lfo_locks_to_the_song_position() {
        let setup = |fx: &mut Tremolo| {
            for (id, v) in [
                ("sync", 1.0),
                ("division", 4.0),
                ("shape", 5.0),
                ("depth", 1.0),
            ] {
                fx.set_param(id, v);
            }
            fx.set_tempo(120.0);
            fx.reset();
        };
        // One instance plays from the top; at 120 BPM a beat is 24 000 samples.
        let mut a = Tremolo::new(SR);
        setup(&mut a);
        let mut out_a = Vec::new();
        for n in 0..400 {
            let (mut l, mut r) = (vec![1.0; 256], vec![1.0; 256]);
            a.set_position(n as f64 * 256.0 / 24_000.0);
            a.process(&mut l, &mut r);
            out_a.extend(l);
        }
        // Another starts at beat 2.56 (sample 61 440, on a block boundary), as after a seek,
        // after having played elsewhere.
        let mut b = Tremolo::new(SR);
        setup(&mut b);
        let (mut l, mut r) = (vec![1.0; 10_000], vec![1.0; 10_000]);
        b.set_position(7.3);
        b.process(&mut l, &mut r);
        b.reset();
        let mut out_b = Vec::new();
        for n in 240..400 {
            let (mut l, mut r) = (vec![1.0; 256], vec![1.0; 256]);
            b.set_position(n as f64 * 256.0 / 24_000.0);
            b.process(&mut l, &mut r);
            out_b.extend(l);
        }
        // Once its edge smoothing has settled, it plays what the first plays there: the same
        // phase and the same random steps.
        let tail_a = &out_a[240 * 256 + 12_000..];
        let tail_b = &out_b[12_000..];
        let diff = tail_a
            .iter()
            .zip(tail_b)
            .fold(0f32, |m, (x, y)| m.max((x - y).abs()));
        assert!(diff < 1e-3, "{diff}");
        assert!(tail_a.iter().any(|x| *x < 0.5), "the steps move the level");
    }
}
