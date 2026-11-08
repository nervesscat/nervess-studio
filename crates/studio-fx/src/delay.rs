//! Studio delay: stereo, ping-pong or mono echoes, free or locked to the project tempo, with
//! filters, saturation and modulation in the feedback loop and ducking under the input.

use studio_device::{DeviceInfo, DeviceRole, Effect, ParamInfo, Preset, Unit};
use studio_dsp::{DelayLine, Lfo, LfoShape, Smoother, Svf};

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "fx.delay",
    name: "Delay",
    role: DeviceRole::Effect,
    category: "Delay",
    description: "Stereo / ping-pong delay with tempo sync (straight, dotted, triplet), \
                  filtered and saturated feedback, wobble, ducking and freeze: clean to dub.",
    params: &[
        ParamInfo::choice("mode", "Mode", &["Stereo", "Ping-Pong", "Mono"], 0),
        ParamInfo::new("sync", "Sync", 0.0, 1.0, 1.0, Unit::Toggle).group("Time"),
        ParamInfo::choice("division", "Division", DIVISIONS, 4).group("Time"),
        ParamInfo::new("time", "Time", 1.0, 4_000.0, 375.0, Unit::Ms).group("Time"),
        ParamInfo::new("offset", "R Offset", -0.5, 0.5, 0.0, Unit::Normal).group("Time"),
        ParamInfo::new("feedback", "Feedback", 0.0, 1.0, 0.4, Unit::Normal).group("Feedback"),
        ParamInfo::new("low_cut", "Low Cut", 20.0, 2_000.0, 80.0, Unit::Hz).group("Feedback"),
        ParamInfo::new("high_cut", "High Cut", 1_000.0, 20_000.0, 8_000.0, Unit::Hz)
            .group("Feedback"),
        ParamInfo::new("drive", "Drive", 0.0, 1.0, 0.0, Unit::Normal).group("Feedback"),
        ParamInfo::new("freeze", "Freeze", 0.0, 1.0, 0.0, Unit::Toggle).group("Feedback"),
        ParamInfo::new("mod_rate", "Mod Rate", 0.1, 5.0, 0.5, Unit::Hz).group("Mod"),
        ParamInfo::new("mod_depth", "Mod Depth", 0.0, 1.0, 0.0, Unit::Normal).group("Mod"),
        ParamInfo::new("duck", "Duck", 0.0, 1.0, 0.0, Unit::Normal),
        ParamInfo::new("width", "Width", 0.0, 1.0, 1.0, Unit::Normal),
        ParamInfo::new("mix", "Mix", 0.0, 1.0, 0.3, Unit::Normal),
    ],
};

const DIVISIONS: &[&str] = &[
    "1/1", "1/2", "1/2.", "1/2T", "1/4", "1/4.", "1/4T", "1/8", "1/8.", "1/8T", "1/16", "1/16.",
    "1/16T", "1/32", "1/64",
];
/// Beats (quarter notes) per division.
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
        name: "Quarter Note",
        tags: &["clean", "quarter", "vocal"],
        params: &[("division", 4.0), ("feedback", 0.35), ("mix", 0.25)],
    },
    Preset {
        name: "Dotted Eighth",
        tags: &["dotted", "guitar", "rhythmic"],
        params: &[("division", 8.0), ("feedback", 0.4), ("mix", 0.3)],
    },
    Preset {
        name: "Ping-Pong Eighths",
        tags: &["ping-pong", "wide", "synth"],
        params: &[
            ("mode", 1.0),
            ("division", 7.0),
            ("feedback", 0.45),
            ("mix", 0.3),
        ],
    },
    Preset {
        name: "Slapback",
        tags: &["slapback", "rockabilly", "vocal", "short"],
        params: &[
            ("mode", 2.0),
            ("sync", 0.0),
            ("time", 110.0),
            ("feedback", 0.05),
            ("high_cut", 6_000.0),
            ("mix", 0.3),
        ],
    },
    Preset {
        name: "Dub Siren",
        tags: &["dub", "dark", "feedback", "reggae"],
        params: &[
            ("division", 5.0),
            ("feedback", 0.75),
            ("drive", 0.5),
            ("low_cut", 200.0),
            ("high_cut", 3_000.0),
            ("mix", 0.4),
        ],
    },
    Preset {
        name: "Warm Wobble",
        tags: &["lofi", "tape", "warm"],
        params: &[
            ("division", 7.0),
            ("feedback", 0.45),
            ("mod_depth", 0.5),
            ("mod_rate", 0.7),
            ("drive", 0.3),
            ("high_cut", 5_000.0),
        ],
    },
    Preset {
        name: "Ducked Vocal",
        tags: &["vocal", "duck", "clean", "mix"],
        params: &[
            ("division", 4.0),
            ("feedback", 0.4),
            ("duck", 0.8),
            ("mix", 0.35),
        ],
    },
    Preset {
        name: "Wide Offset",
        tags: &["wide", "stereo", "pad"],
        params: &[
            ("division", 7.0),
            ("offset", 0.25),
            ("feedback", 0.3),
            ("mix", 0.3),
        ],
    },
    Preset {
        name: "Infinite Wash",
        tags: &["ambient", "infinite", "pad", "feedback"],
        params: &[
            ("division", 1.0),
            ("feedback", 0.98),
            ("high_cut", 4_000.0),
            ("mod_depth", 0.3),
            ("mix", 0.4),
        ],
    },
];

/// Longest delay a tap can reach, in seconds (also caps synced times at slow tempos).
const MAX_SECONDS: f32 = 6.0;
/// Modulation sweep at full depth, ±ms.
const MOD_MS: f32 = 2.0;
/// Time constant of engaging and releasing freeze, seconds: quick, but without a click.
const FREEZE_SECONDS: f32 = 0.015;

struct Line {
    line: DelayLine,
    low_cut: Svf,
    high_cut: Svf,
    time: Smoother,
}

impl Line {
    fn new(sr: f32) -> Self {
        Self {
            line: DelayLine::with_seconds(MAX_SECONDS + 0.01, sr),
            low_cut: Svf::default(),
            high_cut: Svf::default(),
            time: Smoother::new(sr * 0.375, 80.0, sr),
        }
    }

    fn clear(&mut self) {
        self.line.clear();
        self.low_cut.reset();
        self.high_cut.reset();
        self.time.snap();
    }

    /// The echo at the current delay, `m` samples of modulation added.
    #[inline]
    fn read(&mut self, m: f32) -> f32 {
        let t = self.time.next();
        self.line.read_cubic((t + m - 1.0).max(1.0))
    }

    /// Filters and saturates the feedback signal.
    #[inline]
    fn shape(&mut self, y: f32, drive: f32) -> f32 {
        let y = self.high_cut.process(y).low;
        let y = self.low_cut.process(y).high;
        soft_clip(y * drive) / drive
    }
}

/// Unity at low level, rounds off towards ±1.
#[inline]
fn soft_clip(x: f32) -> f32 {
    let x = x.clamp(-3.0, 3.0);
    x * (27.0 + x * x) / (27.0 + 9.0 * x * x)
}

pub struct Delay {
    sr: f32,
    mode: usize,
    sync: bool,
    division: usize,
    time_ms: f32,
    offset: f32,
    bpm: f32,
    feedback: f32,
    drive: f32,
    mod_depth: f32,
    duck: f32,
    width: f32,
    mix: f32,
    /// Freeze on; `hold` follows it smoothly, 0 (loop as set) to 1 (frozen).
    freeze: bool,
    hold: f32,
    hold_coef: f32,
    lfo: Lfo,
    env: f32,
    env_release: f32,
    lines: [Line; 2],
}

impl Delay {
    pub fn new(sample_rate: f32) -> Self {
        let mut d = Self {
            sr: sample_rate,
            mode: 0,
            sync: true,
            division: 4,
            time_ms: 375.0,
            offset: 0.0,
            bpm: 120.0,
            feedback: 0.4,
            drive: 0.0,
            mod_depth: 0.0,
            duck: 0.0,
            width: 1.0,
            mix: 0.3,
            freeze: false,
            hold: 0.0,
            hold_coef: 1.0 - (-1.0 / (FREEZE_SECONDS * sample_rate)).exp(),
            lfo: Lfo::new(LfoShape::Sine),
            env: 0.0,
            env_release: (-1.0 / (0.25 * sample_rate)).exp(),
            lines: [Line::new(sample_rate), Line::new(sample_rate)],
        };
        d.lfo.set_rate(0.5, sample_rate);
        d.set_filters(80.0, 8_000.0);
        d.update_time();
        d.reset();
        d
    }

    fn set_filters(&mut self, low: f32, high: f32) {
        for l in &mut self.lines {
            if low > 0.0 {
                l.low_cut.set(low, 0.0, self.sr);
            }
            if high > 0.0 {
                l.high_cut.set(high, 0.0, self.sr);
            }
        }
    }

    /// The base delay in ms from the time or the tempo.
    fn base_ms(&self) -> f32 {
        if self.sync {
            60_000.0 / self.bpm * DIVISION_BEATS[self.division]
        } else {
            self.time_ms
        }
    }

    fn update_time(&mut self) {
        let base = self.base_ms() * 0.001 * self.sr;
        let max = MAX_SECONDS * self.sr;
        self.lines[0].time.target = base.clamp(1.0, max);
        self.lines[1].time.target = (base * (1.0 + self.offset)).clamp(1.0, max);
    }
}

impl Effect for Delay {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_param(&mut self, id: &str, value: f32) {
        match id {
            "mode" => self.mode = value.round().clamp(0.0, 2.0) as usize,
            "sync" => self.sync = value >= 0.5,
            "division" => {
                self.division = value.round().clamp(0.0, (DIVISIONS.len() - 1) as f32) as usize
            }
            "time" => self.time_ms = value.clamp(1.0, 4_000.0),
            "offset" => self.offset = value.clamp(-0.5, 0.5),
            "feedback" => self.feedback = value.clamp(0.0, 1.0),
            "low_cut" => self.set_filters(value.clamp(20.0, 2_000.0), 0.0),
            "high_cut" => self.set_filters(0.0, value.clamp(1_000.0, 20_000.0)),
            "drive" => self.drive = value.clamp(0.0, 1.0),
            "mod_rate" => self.lfo.set_rate(value.clamp(0.1, 5.0), self.sr),
            "mod_depth" => self.mod_depth = value.clamp(0.0, 1.0),
            "duck" => self.duck = value.clamp(0.0, 1.0),
            "width" => self.width = value.clamp(0.0, 1.0),
            "mix" => self.mix = value.clamp(0.0, 1.0),
            "freeze" => self.freeze = value >= 0.5,
            _ => return,
        }
        self.update_time();
    }

    fn set_tempo(&mut self, bpm: f32) {
        self.bpm = bpm.clamp(20.0, 999.0);
        self.update_time();
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let mod_amt = self.mod_depth * MOD_MS * 0.001 * self.sr;
        // Saturation: unity gain at low level, clipping from about 1/drive. At drive 0 the clip
        // only catches runaway feedback.
        let drive = 1.0 + 2.0 * self.drive;
        let hold_target = if self.freeze { 1.0 } else { 0.0 };
        let [a, b] = &mut self.lines;
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            // Frozen, the loop keeps what it holds: no new input, unity feedback, and the
            // filters, saturation and modulation crossfaded out so the repeats do not wear away.
            self.hold += (hold_target - self.hold) * self.hold_coef;
            let h = self.hold;
            let fb = self.feedback + (1.0 - self.feedback) * h;
            let input = 1.0 - h;
            let shape = |line: &mut Line, y: f32| {
                let s = line.shape(y, drive);
                s + (y - s) * h
            };
            self.lfo.advance();
            // No modulation (the usual case): the reads add exactly nothing, so skip the sines.
            let (ml, mr) = if mod_amt == 0.0 {
                (0.0, 0.0)
            } else {
                (
                    self.lfo.value_at(0.0) * mod_amt * input,
                    self.lfo.value_at(0.25) * mod_amt * input,
                )
            };
            let (dl, dr) = (*l, *r);
            let (il, ir) = (dl * input, dr * input);
            let mono = 0.5 * (il + ir);

            let peak = mono.abs();
            self.env = if peak > self.env {
                peak
            } else {
                peak + (self.env - peak) * self.env_release
            };
            let duck = 1.0 - self.duck * (self.env * 2.0).min(1.0);

            let ya = a.read(ml);
            let (wl, wr) = match self.mode {
                // Stereo: two independent loops.
                0 => {
                    let yb = b.read(mr);
                    let fa = shape(a, ya);
                    let fbb = shape(b, yb);
                    a.line.write(il + fa * fb);
                    b.line.write(ir + fbb * fb);
                    (ya, yb)
                }
                // Ping-pong: the input enters left, each echo crosses to the other side.
                1 => {
                    let yb = b.read(mr);
                    let fa = shape(a, ya);
                    let fbb = shape(b, yb);
                    a.line.write(mono + fbb * fb);
                    b.line.write(fa * fb);
                    (ya, yb)
                }
                _ => {
                    let fa = shape(a, ya);
                    a.line.write(mono + fa * fb);
                    (ya, ya)
                }
            };
            let mid = 0.5 * (wl + wr);
            let side = 0.5 * (wl - wr) * self.width;
            let g = self.mix * duck;
            *l = dl * (1.0 - self.mix) + (mid + side) * g;
            *r = dr * (1.0 - self.mix) + (mid - side) * g;
        }
    }

    fn reset(&mut self) {
        for l in &mut self.lines {
            l.clear();
        }
        self.lfo.set_phase(0.0);
        self.env = 0.0;
        self.hold = if self.freeze { 1.0 } else { 0.0 };
    }

    fn presets(&self) -> &'static [Preset] {
        PRESETS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn first_echo(d: &mut Delay, n: usize) -> usize {
        d.reset();
        let mut l = vec![0.0; n];
        let mut r = vec![0.0; n];
        l[0] = 1.0;
        r[0] = 1.0;
        d.process(&mut l, &mut r);
        l.iter()
            .enumerate()
            .skip(1)
            .max_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))
            .unwrap()
            .0
    }

    #[test]
    fn echo_timing_sync_and_tail() {
        for p in PRESETS {
            for (id, v) in p.params {
                let info = INFO.params.iter().find(|i| i.id == *id).expect(id);
                assert!(*v >= info.min && *v <= info.max, "{} {id}", p.name);
            }
        }
        let sr = 48_000.0;
        let mut d = Delay::new(sr);
        d.set_param("mix", 1.0);
        d.set_param("feedback", 0.0);
        d.set_param("low_cut", 20.0);
        d.set_param("sync", 0.0);
        d.set_param("time", 100.0);
        assert_eq!(first_echo(&mut d, 6_000), 4_800);

        // A quarter note at 120 BPM is 500 ms; at 240 BPM, 250 ms.
        d.set_param("sync", 1.0);
        d.set_param("division", 4.0);
        d.set_tempo(120.0);
        assert_eq!(first_echo(&mut d, 30_000), 24_000);
        d.set_tempo(240.0);
        assert_eq!(first_echo(&mut d, 30_000), 12_000);

        // Hot feedback stays bounded; moderate feedback dies away.
        for (mode, fb) in [(0.0, 1.0), (1.0, 1.0), (2.0, 0.4)] {
            let mut d = Delay::new(sr);
            d.set_param("mode", mode);
            d.set_param("feedback", fb);
            d.set_param("drive", 1.0);
            d.set_param("sync", 0.0);
            d.set_param("time", 100.0);
            d.set_param("mod_depth", 1.0);
            d.reset();
            let mut l: Vec<f32> = (0..4_800)
                .map(|i| ((i * 7919) % 200) as f32 / 100.0 - 1.0)
                .collect();
            let mut r = l.clone();
            d.process(&mut l, &mut r);
            let mut l = vec![0.0; 43_200];
            let mut r = vec![0.0; 43_200];
            d.process(&mut l, &mut r);
            assert!(l.iter().chain(&r).all(|x| x.is_finite() && x.abs() <= 2.0));
            if fb < 1.0 {
                let tail = l[38_400..]
                    .iter()
                    .chain(&r[38_400..])
                    .fold(0f32, |m, x| m.max(x.abs()));
                assert!(tail < 5e-3, "mode {mode} tail {tail}");
            }
        }
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
    }

    #[test]
    fn freeze_holds_the_repeats_and_shuts_out_the_input() {
        let sr = 48_000.0;
        let block = |d: &mut Delay, n: usize, sig: &dyn Fn(usize) -> f32| {
            let mut l: Vec<f32> = (0..n).map(sig).collect();
            let mut r = l.clone();
            for (cl, cr) in l.chunks_mut(256).zip(r.chunks_mut(256)) {
                d.process(cl, cr);
            }
            (l, r)
        };
        let noise = |i: usize| ((i * 7919 % 1000) as f32 / 500.0 - 1.0) * 0.5;
        let sine = |i: usize| 0.8 * (i as f32 * 0.05).sin();
        for mode in [0.0, 1.0, 2.0] {
            let mut d = Delay::new(sr);
            for (id, v) in [
                ("mode", mode),
                ("sync", 0.0),
                ("time", 100.0),
                ("feedback", 0.3),
                ("high_cut", 3_000.0),
                ("drive", 0.5),
                ("mod_depth", 0.5),
                ("mix", 1.0),
            ] {
                d.set_param(id, v);
            }
            // 100 ms of noise fills the line, then freeze.
            block(&mut d, 4_800, &noise);
            d.set_param("freeze", 1.0);
            let (early, _) = block(&mut d, 24_000, &|_| 0.0);
            // Still frozen after 3 s, while a loud tone plays into it.
            let (_, _) = block(&mut d, 120_000, &sine);
            let (late, _) = block(&mut d, 24_000, &|_| 0.0);
            let (e, l) = (rms(&early[4_800..]), rms(&late));
            assert!(e > 0.02, "mode {mode}: nothing frozen ({e})");
            assert!((0.8..1.25).contains(&(l / e)), "mode {mode}: {e} -> {l}");
            assert!(late.iter().all(|x| x.is_finite() && x.abs() <= 2.0));
            // Released, the repeats die away again.
            d.set_param("freeze", 0.0);
            block(&mut d, 48_000, &|_| 0.0);
            let (tail, _) = block(&mut d, 4_800, &|_| 0.0);
            assert!(
                rms(&tail) < 1e-3,
                "mode {mode}: {} after release",
                rms(&tail)
            );
        }
    }
}
