//! Tape echo in the style of the Roland RE-201 Space Echo: one tape loop passing three
//! playback heads (1 : 2 : 3), a mode selector choosing which heads sound, repeat rate (tape
//! speed) or tempo sync, intensity that runs away into self-oscillation, record saturation,
//! wow and flutter, the loop's head bump and limited bandwidth, bass/treble and hiss.

use studio_device::{DeviceInfo, DeviceRole, Effect, ParamInfo, Preset, Unit};
use studio_dsp::biquad::Biquad;
use studio_dsp::saturate::tanh_fast;
use studio_dsp::{DelayLine, Drift, Lfo, LfoShape, OnePole, PinkNoise, Smoother, Svf};

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "fx.tape_echo",
    name: "Tape Echo",
    role: DeviceRole::Effect,
    category: "Delay",
    description: "Space Echo-style tape loop with three playback heads and a mode selector, \
                  free repeat rate or tempo sync, saturated runaway feedback, wow, flutter, \
                  dark repeats and hiss: slapback to dub.",
    params: &[
        ParamInfo::choice("mode", "Mode", MODES, 0).group("Heads"),
        ParamInfo::new("time", "Repeat Rate", 50.0, 200.0, 110.0, Unit::Ms).group("Time"),
        ParamInfo::new("sync", "Sync", 0.0, 1.0, 0.0, Unit::Toggle).group("Time"),
        ParamInfo::choice("division", "Division", DIVISIONS, 4).group("Time"),
        ParamInfo::new("intensity", "Intensity", 0.0, 1.0, 0.4, Unit::Normal).group("Feedback"),
        ParamInfo::new("saturation", "Saturation", 0.0, 1.0, 0.3, Unit::Normal).group("Feedback"),
        ParamInfo::new("bass", "Bass", -12.0, 12.0, 0.0, Unit::Db).group("Tone"),
        ParamInfo::new("treble", "Treble", -12.0, 12.0, 0.0, Unit::Db).group("Tone"),
        ParamInfo::new("wow", "Wow", 0.0, 1.0, 0.25, Unit::Normal).group("Tape"),
        ParamInfo::new("flutter", "Flutter", 0.0, 1.0, 0.25, Unit::Normal).group("Tape"),
        ParamInfo::new("hiss", "Hiss", 0.0, 1.0, 0.0, Unit::Normal).group("Tape"),
        ParamInfo::new("width", "Width", 0.0, 1.0, 0.6, Unit::Normal),
        ParamInfo::new("mix", "Mix", 0.0, 1.0, 0.35, Unit::Normal),
    ],
};

/// Head combinations, numbered like the RE-201's echo-only modes 1-4 and then the rest.
const MODES: &[&str] = &["1", "2", "3", "2+3", "1+2", "1+3", "1+2+3"];
/// Bit `h` set: head `h` plays, per mode.
const MODE_HEADS: [u8; 7] = [0b001, 0b010, 0b100, 0b110, 0b011, 0b101, 0b111];
/// Head distances from the record head, in units of head 1.
const RATIOS: [f32; 3] = [1.0, 2.0, 3.0];

const DIVISIONS: &[&str] = &[
    "1/1", "1/2", "1/2.", "1/2T", "1/4", "1/4.", "1/4T", "1/8", "1/8.", "1/8T", "1/16", "1/16.",
    "1/16T", "1/32",
];
/// Beats (quarter notes) per division.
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
        name: "Slapback",
        tags: &["slapback", "rockabilly", "vocal", "short"],
        params: &[
            ("mode", 0.0),
            ("time", 95.0),
            ("intensity", 0.0),
            ("wow", 0.1),
            ("flutter", 0.15),
            ("mix", 0.35),
        ],
    },
    Preset {
        name: "RE-201 Mode 4",
        tags: &["re-201", "mode 4", "classic", "multi-head", "space echo"],
        params: &[
            ("mode", 3.0),
            ("time", 120.0),
            ("intensity", 0.45),
            ("saturation", 0.35),
            ("mix", 0.35),
        ],
    },
    Preset {
        name: "Dub Echo",
        tags: &["dub", "reggae", "dark", "feedback"],
        params: &[
            ("mode", 2.0),
            ("time", 170.0),
            ("intensity", 0.72),
            ("saturation", 0.5),
            ("bass", 3.0),
            ("treble", -5.0),
            ("mix", 0.4),
        ],
    },
    Preset {
        name: "Runaway Oscillation",
        tags: &[
            "self-oscillation",
            "runaway",
            "feedback",
            "noise",
            "dub siren",
        ],
        params: &[
            ("mode", 4.0),
            ("time", 80.0),
            ("intensity", 0.96),
            ("saturation", 0.7),
            ("treble", -3.0),
            ("mix", 0.45),
        ],
    },
    Preset {
        name: "Lofi Wobble",
        tags: &["lofi", "wobble", "warped", "worn tape"],
        params: &[
            ("mode", 1.0),
            ("time", 140.0),
            ("intensity", 0.35),
            ("wow", 0.9),
            ("flutter", 0.6),
            ("hiss", 0.45),
            ("treble", -6.0),
            ("mix", 0.4),
        ],
    },
    Preset {
        name: "Synced Dotted Eighth",
        tags: &["synced", "dotted", "rhythmic", "guitar"],
        params: &[
            ("mode", 2.0),
            ("sync", 1.0),
            ("division", 8.0),
            ("intensity", 0.4),
            ("mix", 0.3),
        ],
    },
    Preset {
        name: "Triplet Gallop",
        tags: &["synced", "triplet", "multi-head", "rhythmic"],
        params: &[
            ("mode", 6.0),
            ("sync", 1.0),
            ("division", 4.0),
            ("intensity", 0.3),
            ("width", 0.9),
            ("mix", 0.3),
        ],
    },
    Preset {
        name: "Ambient Wash",
        tags: &["ambient", "pad", "wide", "feedback"],
        params: &[
            ("mode", 5.0),
            ("time", 190.0),
            ("intensity", 0.68),
            ("treble", -6.0),
            ("wow", 0.4),
            ("width", 1.0),
            ("mix", 0.45),
        ],
    },
];

/// Longest delay of the longest head, in seconds (also caps synced times at slow tempos).
const MAX_SECONDS: f32 = 6.0;
/// Glide time of tape-speed changes.
const GLIDE_MS: f32 = 150.0;
/// The longest head moves by at most this many samples per sample while the speed glides,
/// so the tape never runs backwards.
const MAX_SLEW: f32 = 0.9;
/// Wow and flutter sweep of head 1 at full depth, ±ms (longer heads scale with distance).
const WOW_MS: f32 = 0.8;
const FLUTTER_MS: f32 = 0.04;
/// Intensity 1 is this much loop gain: past unity, so the loop runs away into the saturation.
const FEEDBACK_GAIN: f32 = 1.3;
/// Hiss level at full amount.
const HISS: f32 = 0.02;
/// Level at which the wet output rounds off.
const OUT_CEIL: f32 = 1.5;

/// The playback EQ of one channel: head highpass, head bump, bass/treble and bandwidth.
struct Tone {
    hp: OnePole,
    bump: Biquad,
    bass: Biquad,
    treble: Biquad,
    lp: Svf,
}

impl Tone {
    fn new(sr: f32) -> Self {
        let mut t = Self {
            hp: OnePole::new(45.0, sr),
            bump: Biquad::new(),
            bass: Biquad::new(),
            treble: Biquad::new(),
            lp: Svf::default(),
        };
        t.bump.set_peak(100.0, 1.0, 2.0, sr);
        t.lp.set(6_000.0, 0.1, sr);
        t.set(0.0, 0.0, sr);
        t
    }

    fn set(&mut self, bass_db: f32, treble_db: f32, sr: f32) {
        self.bass.set_low_shelf(250.0, 0.7, bass_db, sr);
        self.treble.set_high_shelf(2_500.0, 0.7, treble_db, sr);
    }

    fn reset(&mut self) {
        self.hp.reset();
        self.bump.reset();
        self.bass.reset();
        self.treble.reset();
        self.lp.reset();
    }

    #[inline]
    fn process(&mut self, x: f32) -> f32 {
        let y = self.hp.highpass(x);
        let y = self.bump.process(y);
        let y = self.bass.process(y);
        let y = self.treble.process(y);
        self.lp.process(y).low
    }
}

pub struct TapeEcho {
    sr: f32,
    mode: usize,
    sync: bool,
    division: usize,
    time_ms: f32,
    bpm: f32,
    intensity: f32,
    saturation: f32,
    bass: f32,
    treble: f32,
    wow: f32,
    flutter: f32,
    hiss: f32,
    width: f32,
    mix: f32,
    /// Per head: its gain into the left and right outputs (0 when the mode mutes it).
    gain_l: [f32; 3],
    gain_r: [f32; 3],
    /// Head 1's delay in samples: smoothed target, then slew-limited current value.
    time: Smoother,
    head1: f32,
    tape: DelayLine,
    wow_drift: [Drift; 2],
    wow_lfo: Lfo,
    flutter_lfo: Lfo,
    flutter_drift: Drift,
    hiss_noise: [PinkNoise; 2],
    tone: [Tone; 2],
}

impl TapeEcho {
    pub fn new(sample_rate: f32) -> Self {
        let sr = sample_rate;
        let mut e = Self {
            sr,
            mode: 0,
            sync: false,
            division: 4,
            time_ms: 110.0,
            bpm: 120.0,
            intensity: 0.4,
            saturation: 0.3,
            bass: 0.0,
            treble: 0.0,
            wow: 0.25,
            flutter: 0.25,
            hiss: 0.0,
            width: 0.6,
            mix: 0.35,
            gain_l: [0.0; 3],
            gain_r: [0.0; 3],
            time: Smoother::new(0.11 * sr, GLIDE_MS, sr),
            head1: 0.11 * sr,
            tape: DelayLine::with_seconds(MAX_SECONDS + 0.05, sr),
            wow_drift: [Drift::new(0x7a9e), Drift::new(0x51ec)],
            wow_lfo: Lfo::new(LfoShape::Sine),
            flutter_lfo: Lfo::new(LfoShape::Sine),
            flutter_drift: Drift::new(0x3f1d),
            hiss_noise: [PinkNoise::new(0x1234), PinkNoise::new(0x9876)],
            tone: [Tone::new(sr), Tone::new(sr)],
        };
        for d in &mut e.wow_drift {
            d.set_rate(0.7, sr);
        }
        e.wow_lfo.set_rate(0.45, sr);
        e.flutter_lfo.set_rate(6.5, sr);
        e.flutter_drift.set_rate(18.0, sr);
        e.update_heads();
        e.update_time();
        e.reset();
        e
    }

    /// The longest playing head's distance, in units of head 1.
    fn longest_ratio(&self) -> f32 {
        let heads = MODE_HEADS[self.mode];
        (0..3)
            .rev()
            .find(|h| heads & (1 << h) != 0)
            .map_or(1.0, |h| RATIOS[h])
    }

    fn update_time(&mut self) {
        let head1_ms = if self.sync {
            60_000.0 / self.bpm * DIVISION_BEATS[self.division] / self.longest_ratio()
        } else {
            self.time_ms
        };
        let max = MAX_SECONDS * self.sr / RATIOS[2];
        self.time.target = (head1_ms * 0.001 * self.sr).clamp(2.0, max);
    }

    /// Spreads the playing heads across the stereo field (one: centre; two: left/right;
    /// three: left/centre/right), at a gain that keeps the loop level independent of the mode.
    fn update_heads(&mut self) {
        let heads = MODE_HEADS[self.mode];
        let n = heads.count_ones();
        let pans: &[f32] = match n {
            1 => &[0.0],
            2 => &[-0.7, 0.7],
            _ => &[-0.8, 0.0, 0.8],
        };
        let g = 1.0 / n as f32;
        let mut i = 0;
        for h in 0..3 {
            if heads & (1 << h) != 0 {
                let p = pans[i] * self.width;
                self.gain_l[h] = g * (1.0 - p);
                self.gain_r[h] = g * (1.0 + p);
                i += 1;
            } else {
                self.gain_l[h] = 0.0;
                self.gain_r[h] = 0.0;
            }
        }
    }
}

impl Effect for TapeEcho {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_param(&mut self, id: &str, value: f32) {
        match id {
            "mode" => self.mode = value.round().clamp(0.0, (MODES.len() - 1) as f32) as usize,
            "time" => self.time_ms = value.clamp(50.0, 200.0),
            "sync" => self.sync = value >= 0.5,
            "division" => {
                self.division = value.round().clamp(0.0, (DIVISIONS.len() - 1) as f32) as usize
            }
            "intensity" => self.intensity = value.clamp(0.0, 1.0),
            "saturation" => self.saturation = value.clamp(0.0, 1.0),
            "bass" | "treble" => {
                let v = value.clamp(-12.0, 12.0);
                if id == "bass" {
                    self.bass = v;
                } else {
                    self.treble = v;
                }
                for t in &mut self.tone {
                    t.set(self.bass, self.treble, self.sr);
                }
            }
            "wow" => self.wow = value.clamp(0.0, 1.0),
            "flutter" => self.flutter = value.clamp(0.0, 1.0),
            "hiss" => self.hiss = value.clamp(0.0, 1.0),
            "width" => self.width = value.clamp(0.0, 1.0),
            "mix" => self.mix = value.clamp(0.0, 1.0),
            _ => return,
        }
        self.update_heads();
        self.update_time();
    }

    fn set_tempo(&mut self, bpm: f32) {
        self.bpm = bpm.clamp(20.0, 999.0);
        self.update_time();
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let ms = 0.001 * self.sr;
        let wow_amt = self.wow * WOW_MS * ms;
        let flutter_amt = self.flutter * FLUTTER_MS * ms;
        let w = self.width;
        let fb = self.intensity * FEEDBACK_GAIN;
        // Record drive: unity at low level, saturating earlier as it rises.
        let drive = 1.0 + 4.0 * self.saturation;
        let hiss = self.hiss * self.hiss * HISS;
        let slew = MAX_SLEW / RATIOS[2];
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let target = self.time.next();
            self.head1 += (target - self.head1).clamp(-slew, slew);

            // Tape speed wobble: slow wow and fast flutter, slightly different per side.
            let wl = 0.6 * self.wow_drift[0].next() + 0.4 * self.wow_lfo.next();
            let wr = 0.6 * self.wow_drift[1].next() + 0.4 * self.wow_lfo.value_at(0.2);
            let fd = self.flutter_drift.next();
            let fl = 0.7 * self.flutter_lfo.next() + 0.3 * fd;
            let fr = 0.7 * self.flutter_lfo.value_at(0.3) + 0.3 * fd;
            let ml = wl * wow_amt + fl * flutter_amt;
            let mr = ml + w * ((wr - wl) * wow_amt + (fr - fl) * flutter_amt);

            let (mut yl, mut yr) = (0.0, 0.0);
            let heads = RATIOS.iter().zip(self.gain_l.iter().zip(&self.gain_r));
            for (&k, (&gl, &gr)) in heads {
                if gl == 0.0 && gr == 0.0 {
                    continue;
                }
                let d = self.head1 * k - 1.0;
                yl += gl * self.tape.read_cubic((d + ml * k).max(1.0));
                yr += gr * self.tape.read_cubic((d + mr * k).max(1.0));
            }
            yl += hiss * self.hiss_noise[0].next();
            yr += hiss * self.hiss_noise[1].next();
            let el = self.tone[0].process(yl);
            let er = self.tone[1].process(yr);

            let (dl, dr) = (*l, *r);
            let rec = 0.5 * (dl + dr) + fb * 0.5 * (el + er);
            self.tape.write(tanh_fast(rec * drive) / drive);

            let wet_l = OUT_CEIL * tanh_fast(el / OUT_CEIL);
            let wet_r = OUT_CEIL * tanh_fast(er / OUT_CEIL);
            *l = dl * (1.0 - self.mix) + wet_l * self.mix;
            *r = dr * (1.0 - self.mix) + wet_r * self.mix;
        }
    }

    fn reset(&mut self) {
        self.tape.clear();
        for t in &mut self.tone {
            t.reset();
        }
        for n in &mut self.hiss_noise {
            n.reset();
        }
        for d in &mut self.wow_drift {
            d.reset();
        }
        self.flutter_drift.reset();
        self.wow_lfo.set_phase(0.0);
        self.flutter_lfo.set_phase(0.0);
        self.time.snap();
        self.head1 = self.time.value;
    }

    fn presets(&self) -> &'static [Preset] {
        PRESETS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    /// A clean echo: no wobble, hiss or feedback, all wet.
    fn clean() -> TapeEcho {
        let mut e = TapeEcho::new(SR);
        for (id, v) in [
            ("wow", 0.0),
            ("flutter", 0.0),
            ("hiss", 0.0),
            ("intensity", 0.0),
            ("mix", 1.0),
        ] {
            e.set_param(id, v);
        }
        e
    }

    /// Renders an impulse and returns the output's left channel.
    fn impulse(e: &mut TapeEcho, n: usize) -> Vec<f32> {
        e.reset();
        let mut l = vec![0.0; n];
        let mut r = vec![0.0; n];
        l[0] = 1.0;
        r[0] = 1.0;
        e.process(&mut l, &mut r);
        l
    }

    /// Index of the loudest sample in `from..to`.
    fn peak_in(x: &[f32], from: usize, to: usize) -> usize {
        (from..to)
            .max_by(|a, b| x[*a].abs().total_cmp(&x[*b].abs()))
            .unwrap()
    }

    #[test]
    fn presets_in_range() {
        assert_eq!(MODES.len(), MODE_HEADS.len());
        assert_eq!(DIVISIONS.len(), DIVISION_BEATS.len());
        for p in PRESETS {
            for (id, v) in p.params {
                let info = INFO.params.iter().find(|i| i.id == *id).expect(id);
                assert!(*v >= info.min && *v <= info.max, "{} {id}", p.name);
            }
            // Every preset makes a bounded, audible echo.
            let mut e = TapeEcho::new(SR);
            for (id, v) in p.params {
                e.set_param(id, *v);
            }
            let mut l: Vec<f32> = (0..36_000usize)
                .map(|i| {
                    if i < 2_400 {
                        ((i * 7919) % 200) as f32 / 100.0 - 1.0
                    } else {
                        0.0
                    }
                })
                .collect();
            let mut r = l.clone();
            e.process(&mut l, &mut r);
            assert!(
                l.iter().chain(&r).all(|x| x.is_finite() && x.abs() <= 2.0),
                "{}",
                p.name
            );
            let late = l[3_000..].iter().fold(0f32, |m, x| m.max(x.abs()));
            assert!(late > 1e-3, "{} is silent", p.name);
        }
    }

    #[test]
    fn heads_and_sync_timing() {
        // Free: heads 1+2+3 at 100 ms land at 100, 200 and 300 ms.
        let mut e = clean();
        e.set_param("time", 100.0);
        e.set_param("mode", 6.0);
        let y = impulse(&mut e, 16_000);
        for want in [4_800, 9_600, 14_400] {
            let got = peak_in(&y, want - 2_000, want + 1_000);
            assert!(got.abs_diff(want) <= 2, "head at {got}, want {want}");
        }

        // Synced: the longest playing head lands on the division. A quarter note at 120 BPM is
        // 500 ms (head 3 alone); a dotted eighth at 150 BPM is 300 ms (heads 1+2, so head 2).
        e.set_param("sync", 1.0);
        e.set_param("mode", 2.0);
        e.set_param("division", 4.0);
        e.set_tempo(120.0);
        let y = impulse(&mut e, 30_000);
        assert!(peak_in(&y, 1, 30_000).abs_diff(24_000) <= 2);
        e.set_param("mode", 4.0);
        e.set_param("division", 8.0);
        e.set_tempo(150.0);
        let y = impulse(&mut e, 20_000);
        assert!(peak_in(&y, 1, 10_000).abs_diff(7_200) <= 2);
        assert!(peak_in(&y, 10_000, 20_000).abs_diff(14_400) <= 2);
    }

    #[test]
    fn hot_settings_stay_bounded_and_moderate_feedback_decays() {
        let noise: Vec<f32> = (0..4_800)
            .map(|i| ((i * 7919) % 200) as f32 / 100.0 - 1.0)
            .collect();
        // Runaway: everything up, with a tape-speed jump half way.
        let mut e = TapeEcho::new(SR);
        for (id, v) in [
            ("mode", 6.0),
            ("time", 50.0),
            ("intensity", 1.0),
            ("saturation", 1.0),
            ("bass", 12.0),
            ("treble", 12.0),
            ("wow", 1.0),
            ("flutter", 1.0),
            ("hiss", 1.0),
            ("mix", 1.0),
        ] {
            e.set_param(id, v);
        }
        let (mut l, mut r) = (noise.clone(), noise.clone());
        e.process(&mut l, &mut r);
        let mut out = Vec::new();
        for block in 0..9 {
            if block == 4 {
                e.set_param("time", 200.0);
            }
            let (mut l, mut r) = (vec![0.0; 4_800], vec![0.0; 4_800]);
            e.process(&mut l, &mut r);
            out.extend(l.into_iter().chain(r));
        }
        assert!(out.iter().all(|x| x.is_finite() && x.abs() <= 2.0));
        // Past unity loop gain it keeps going on its own.
        let rms = (out[out.len() - 9_600..].iter().map(|x| x * x).sum::<f32>() / 9_600.0).sqrt();
        assert!(rms > 0.05, "self-oscillation rms {rms}");

        // Moderate intensity dies away, in any mode.
        for mode in [0.0, 3.0, 6.0] {
            let mut e = clean();
            e.set_param("mode", mode);
            e.set_param("intensity", 0.5);
            e.set_param("wow", 0.5);
            e.set_param("flutter", 0.5);
            let (mut l, mut r) = (noise.clone(), noise.clone());
            e.process(&mut l, &mut r);
            let (mut l, mut r) = (vec![0.0; 43_200], vec![0.0; 43_200]);
            e.process(&mut l, &mut r);
            assert!(l.iter().chain(&r).all(|x| x.is_finite() && x.abs() <= 2.0));
            let tail = l[38_400..]
                .iter()
                .chain(&r[38_400..])
                .fold(0f32, |m, x| m.max(x.abs()));
            assert!(tail < 1e-2, "mode {mode} tail {tail}");
        }
    }

    #[test]
    fn reset_clears_the_loop() {
        let mut e = clean();
        e.set_param("intensity", 0.8);
        let (mut l, mut r) = (vec![0.5; 2_000], vec![0.5; 2_000]);
        e.process(&mut l, &mut r);
        e.reset();
        let (mut l, mut r) = (vec![0.0; 12_000], vec![0.0; 12_000]);
        e.process(&mut l, &mut r);
        assert!(l.iter().chain(&r).all(|x| x.abs() < 1e-6));
    }
}
