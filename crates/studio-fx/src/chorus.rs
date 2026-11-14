//! Bucket-brigade chorus in the manner of the Roland Juno-60/106: a mono feed into two BBD
//! lines swept in anti-phase by a triangle LFO, band-limited and a little hissy. Modes I, II
//! and I+II reproduce the panel buttons; Free opens rate, depth and delay up.

use studio_device::{DeviceInfo, DeviceRole, Effect, ParamInfo, Preset, Unit};
use studio_dsp::{DelayLine, Lfo, LfoShape, OnePole, Smoother};

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "fx.chorus",
    name: "BBD Chorus",
    role: DeviceRole::Effect,
    category: "Modulation",
    description: "Juno-style bucket-brigade chorus: modes I, II and I+II, warm, wide and slightly \
                  hissy; Free mode for custom rate (free or tempo-synced) and depth.",
    params: &[
        ParamInfo::choice("mode", "Mode", &["I", "II", "I+II", "Free"], 0),
        ParamInfo::new("rate", "Rate", 0.05, 10.0, 0.5, Unit::Hz).group("Free"),
        ParamInfo::new("depth", "Depth", 0.0, 1.0, 0.5, Unit::Normal).group("Free"),
        ParamInfo::new("delay", "Delay", 1.0, 20.0, 3.5, Unit::Ms).group("Free"),
        ParamInfo::new("sync", "Sync", 0.0, 1.0, 0.0, Unit::Toggle).group("Free"),
        ParamInfo::choice("division", "Division", DIVISIONS, 3).group("Free"),
        ParamInfo::new("tone", "Tone", 2_000.0, 16_000.0, 9_000.0, Unit::Hz).group("BBD"),
        ParamInfo::new("noise", "Noise", 0.0, 1.0, 0.15, Unit::Normal).group("BBD"),
        ParamInfo::new("width", "Width", 0.0, 1.0, 1.0, Unit::Normal),
        ParamInfo::new("mix", "Mix", 0.0, 1.0, 0.5, Unit::Normal),
    ],
};

static PRESETS: &[Preset] = &[
    Preset {
        name: "Juno I",
        tags: &["juno", "80s", "classic", "pad"],
        params: &[("mode", 0.0), ("mix", 0.5), ("noise", 0.15)],
    },
    Preset {
        name: "Juno II",
        tags: &["juno", "80s", "wide", "pad"],
        params: &[("mode", 1.0), ("mix", 0.5), ("noise", 0.15)],
    },
    Preset {
        name: "Juno I+II",
        tags: &["juno", "vibrato", "shimmer"],
        params: &[("mode", 2.0), ("mix", 0.5), ("noise", 0.15)],
    },
    Preset {
        name: "Juno I Clean",
        tags: &["juno", "clean", "modern"],
        params: &[
            ("mode", 0.0),
            ("mix", 0.5),
            ("noise", 0.0),
            ("tone", 12_000.0),
        ],
    },
    Preset {
        name: "Subtle Width",
        tags: &["subtle", "mix", "wide"],
        params: &[
            ("mode", 3.0),
            ("rate", 0.3),
            ("depth", 0.2),
            ("delay", 4.0),
            ("noise", 0.0),
            ("mix", 0.3),
        ],
    },
    Preset {
        name: "Clean Guitar Chorus",
        tags: &["guitar", "clean", "wide"],
        params: &[
            ("mode", 3.0),
            ("rate", 0.8),
            ("depth", 0.45),
            ("delay", 6.0),
            ("tone", 7_000.0),
            ("noise", 0.05),
            ("mix", 0.5),
        ],
    },
    Preset {
        name: "Bass Chorus",
        tags: &["bass", "subtle"],
        params: &[
            ("mode", 3.0),
            ("rate", 0.6),
            ("depth", 0.4),
            ("delay", 5.0),
            ("width", 0.5),
            ("noise", 0.0),
            ("mix", 0.35),
        ],
    },
    Preset {
        name: "Seasick",
        tags: &["wobbly", "lofi", "extreme"],
        params: &[
            ("mode", 3.0),
            ("rate", 2.5),
            ("depth", 1.0),
            ("delay", 8.0),
            ("tone", 5_000.0),
            ("noise", 0.4),
            ("mix", 0.6),
        ],
    },
    Preset {
        name: "Synced Quarter Swirl",
        tags: &["sync", "tempo", "rhythmic", "synth"],
        params: &[
            ("mode", 3.0),
            ("sync", 1.0),
            ("division", 3.0),
            ("depth", 0.6),
            ("delay", 5.0),
            ("mix", 0.5),
        ],
    },
];

const DIVISIONS: &[&str] = &[
    "2 bars", "1 bar", "1/2", "1/4", "1/8", "1/16", "1/4T", "1/8T",
];
/// Beats (quarter notes) per LFO cycle for each division.
const DIVISION_BEATS: [f32; 8] = [8.0, 4.0, 2.0, 1.0, 0.5, 0.25, 2.0 / 3.0, 1.0 / 3.0];

/// Fixed settings of the Juno panel buttons: (LFO Hz, centre ms, sweep ±ms).
const MODES: [(f32, f32, f32); 3] = [(0.513, 3.5, 1.85), (0.863, 3.5, 1.85), (9.75, 3.5, 0.2)];
const MAX_DELAY_MS: f32 = 42.0;
/// Seed of the BBD noise, restarted on reset so renders repeat exactly.
const RNG_SEED: u32 = 0x1234_5678;
/// BBD hiss at full noise, about -54 dBFS.
const NOISE_LEVEL: f32 = 0.002;

/// One BBD line: input anti-alias filter, mild saturation, delay, output reconstruction filter.
struct Bbd {
    line: DelayLine,
    pre: [OnePole; 2],
    post: [OnePole; 2],
}

impl Bbd {
    fn new(sr: f32) -> Self {
        Self {
            line: DelayLine::with_seconds(MAX_DELAY_MS * 0.001, sr),
            pre: Default::default(),
            post: Default::default(),
        }
    }

    fn set_tone(&mut self, hz: f32, sr: f32) {
        for f in self.pre.iter_mut().chain(self.post.iter_mut()) {
            f.set(hz, sr);
        }
    }

    fn clear(&mut self) {
        self.line.clear();
        for f in self.pre.iter_mut().chain(self.post.iter_mut()) {
            f.reset();
        }
    }

    #[inline]
    fn process(&mut self, x: f32, delay: f32, noise: f32) -> f32 {
        let x = self.pre[0].lowpass(x);
        let x = self.pre[1].lowpass(x);
        self.line.write(soft_clip(x));
        let y = self.line.read_cubic(delay) + noise;
        let y = self.post[0].lowpass(y);
        self.post[1].lowpass(y)
    }
}

/// Gentle saturation: unity at low level, rounds off above about 0.8.
#[inline]
fn soft_clip(x: f32) -> f32 {
    let x = x.clamp(-3.0, 3.0);
    x * (27.0 + x * x) / (27.0 + 9.0 * x * x)
}

/// How long the noise takes to fade in or out when the transport starts or stops, in seconds.
const NOISE_FADE_SECONDS: f32 = 0.05;

pub struct Chorus {
    sr: f32,
    /// The noise's level, 0..1, glided towards `noise_target` (see [`Effect::set_noise_gate`]).
    noise_gain: f32,
    noise_target: f32,
    mode: usize,
    rate: f32,
    depth: f32,
    delay_ms: f32,
    sync: bool,
    division: usize,
    bpm: f32,
    noise: f32,
    width: f32,
    mix: f32,
    lfo: Lfo,
    centre: Smoother,
    sweep: Smoother,
    a: Bbd,
    b: Bbd,
    rng: u32,
}

impl Chorus {
    pub fn new(sample_rate: f32) -> Self {
        let mut c = Self {
            sr: sample_rate,
            noise_gain: 1.0,
            noise_target: 1.0,
            mode: 0,
            rate: 0.5,
            depth: 0.5,
            delay_ms: 3.5,
            sync: false,
            division: 3,
            bpm: 120.0,
            noise: 0.15,
            width: 1.0,
            mix: 0.5,
            lfo: Lfo::new(LfoShape::Triangle),
            centre: Smoother::new(3.5, 30.0, sample_rate),
            sweep: Smoother::new(1.85, 30.0, sample_rate),
            a: Bbd::new(sample_rate),
            b: Bbd::new(sample_rate),
            rng: RNG_SEED,
        };
        c.set_tone(9_000.0);
        c.update_mod();
        c.centre.snap();
        c.sweep.snap();
        c
    }

    fn set_tone(&mut self, hz: f32) {
        self.a.set_tone(hz, self.sr);
        self.b.set_tone(hz, self.sr);
    }

    fn update_mod(&mut self) {
        let (rate, centre, sweep) = match self.mode {
            m @ 0..=2 => MODES[m],
            _ => {
                let rate = if self.sync {
                    (self.bpm / 60.0 / DIVISION_BEATS[self.division]).min(10.0)
                } else {
                    self.rate
                };
                (rate, self.delay_ms, self.depth * (self.delay_ms - 0.5))
            }
        };
        self.lfo.set_rate(rate, self.sr);
        self.centre.target = centre;
        self.sweep.target = sweep;
    }

    #[inline]
    fn noise(&mut self) -> f32 {
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng = x;
        (x as f32 / u32::MAX as f32) * 2.0 - 1.0
    }
}

impl Effect for Chorus {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_noise_gate(&mut self, on: bool) {
        self.noise_target = if on { 1.0 } else { 0.0 };
    }

    fn set_param(&mut self, id: &str, value: f32) {
        match id {
            "mode" => self.mode = value.round().clamp(0.0, 3.0) as usize,
            "rate" => self.rate = value.clamp(0.05, 10.0),
            "depth" => self.depth = value.clamp(0.0, 1.0),
            "delay" => self.delay_ms = value.clamp(1.0, 20.0),
            "sync" => self.sync = value >= 0.5,
            "division" => {
                self.division = value.round().clamp(0.0, (DIVISIONS.len() - 1) as f32) as usize
            }
            "tone" => self.set_tone(value.clamp(2_000.0, 16_000.0)),
            "noise" => self.noise = value.clamp(0.0, 1.0),
            "width" => self.width = value.clamp(0.0, 1.0),
            "mix" => self.mix = value.clamp(0.0, 1.0),
            _ => return,
        }
        self.update_mod();
    }

    fn set_tempo(&mut self, bpm: f32) {
        self.bpm = bpm.clamp(20.0, 999.0);
        self.update_mod();
    }

    /// Synced, the LFO is locked to the song: a cycle starts on every division from the top,
    /// wherever playback starts or loops.
    fn set_position(&mut self, beats: f64) {
        if self.mode == 3 && self.sync && self.bpm / 60.0 / DIVISION_BEATS[self.division] <= 10.0 {
            let cycles = beats / DIVISION_BEATS[self.division] as f64;
            self.lfo.set_phase(cycles.rem_euclid(1.0) as f32);
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let k = 1.0 - (-(left.len() as f32) / (NOISE_FADE_SECONDS * self.sr)).exp();
        self.noise_gain += (self.noise_target - self.noise_gain) * k;
        let ms = self.sr * 0.001;
        let noise_amp = self.noise * NOISE_LEVEL * self.noise_gain;
        // Width blends the two anti-phase outputs towards each other.
        let keep = 0.5 + 0.5 * self.width;
        let cross = 1.0 - keep;
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let centre = self.centre.next();
            let sweep = self.sweep.next();
            let m = self.lfo.next() * sweep;
            let x = 0.5 * (*l + *r);
            let n = self.noise() * noise_amp;
            let wa = self.a.process(x, (centre + m) * ms, n);
            let wb = self.b.process(x, (centre - m) * ms, -n);
            let wl = wa * keep + wb * cross;
            let wr = wb * keep + wa * cross;
            *l += (wl - *l) * self.mix;
            *r += (wr - *r) * self.mix;
        }
    }

    fn reset(&mut self) {
        self.a.clear();
        self.b.clear();
        self.lfo.set_phase(0.0);
        self.rng = RNG_SEED;
        self.centre.snap();
        self.sweep.snap();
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
        for mode in 0..4 {
            let mut c = Chorus::new(sr);
            c.set_param("mode", mode as f32);
            c.set_param("depth", 1.0);
            c.set_param("noise", 0.0);
            c.set_param("mix", 1.0);
            let n = 24_000;
            let mut l: Vec<f32> = (0..n)
                .map(|i| (i as f32 * 440.0 * studio_dsp::TAU / sr).sin() * 0.9)
                .collect();
            let mut r = l.clone();
            c.process(&mut l, &mut r);
            let wet: f32 = l.iter().map(|x| x * x).sum::<f32>() / n as f32;
            assert!(wet > 0.1, "mode {mode} is silent: {wet}");
            assert!(l.iter().chain(&r).all(|x| x.is_finite() && x.abs() <= 1.5));
            let mut l = vec![0.0; 9_600];
            let mut r = vec![0.0; 9_600];
            c.process(&mut l, &mut r);
            let tail = l[4_800..]
                .iter()
                .chain(&r[4_800..])
                .fold(0f32, |m, x| m.max(x.abs()));
            assert!(tail < 1e-4, "mode {mode} tail {tail}");
        }
    }

    #[test]
    fn free_mode_rate_follows_the_tempo() {
        let sr = 48_000.0;
        let mut c = Chorus::new(sr);
        c.set_param("mode", 3.0);
        c.set_param("sync", 1.0);
        c.set_param("division", 3.0); // one cycle per quarter note
        for (bpm, expect) in [(120.0, 0.25), (90.0, 0.1875)] {
            c.set_tempo(bpm);
            c.reset();
            let start = c.lfo.phase();
            // A sixteenth of a second: 2 Hz turns a quarter cycle, 1.5 Hz 3/16.
            let mut l = vec![0.0; 3_000];
            let mut r = vec![0.0; 3_000];
            c.process(&mut l, &mut r);
            let turned = (c.lfo.phase() - start).rem_euclid(1.0);
            assert!(
                (turned - expect * 0.5).abs() < 1e-3,
                "{bpm} BPM turned {turned}"
            );
        }
        // The panel modes ignore sync.
        c.set_param("mode", 0.0);
        c.set_tempo(240.0);
        c.reset();
        let start = c.lfo.phase();
        let mut l = vec![0.0; 4_800];
        let mut r = vec![0.0; 4_800];
        c.process(&mut l, &mut r);
        let turned = (c.lfo.phase() - start).rem_euclid(1.0);
        assert!((turned - 0.0513).abs() < 1e-3, "mode I turned {turned}");
    }
}
