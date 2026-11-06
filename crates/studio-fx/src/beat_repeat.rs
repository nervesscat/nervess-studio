//! Beat repeat: a tempo-synced stutter in the manner of the classic DAW device. Every
//! `interval` (shifted by `offset` sixteenths) it rolls `chance`; on a hit it records one `grid`
//! slice of the input and then loops it until `gate` sixteenths have passed since the trigger.
//! Each repeat can drop in pitch (resampled, so the slice keeps its length and stays on the grid),
//! lose level, and go through a band-pass.
//!
//! The device does not see the transport position: it counts beats from [`Effect::reset`], which
//! the engine calls when playback starts, so the bar grid lines up when playing from a bar line
//! and is shifted when playing from elsewhere. Tempo changes are followed from
//! [`Effect::set_tempo`], so the grid stays in time once running.
//!
//! Modes: Mix keeps the dry signal under the repeats; Insert mutes the dry while repeats play;
//! Gate mutes the dry always, so only the repeats are heard.

use studio_device::{db_to_gain, DeviceInfo, DeviceRole, Effect, ParamInfo, Preset, Unit};
use studio_dsp::{Rng, Svf};

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "fx.beat_repeat",
    name: "Beat Repeat",
    role: DeviceRole::Effect,
    category: "Glitch",
    description: "Tempo-synced beat repeat: grabs a slice on the beat grid and stutters it, with \
                  chance, gate length, falling pitch, fading level and a band-pass on the \
                  repeats. Rolls, glitches and tape-stop stutters.",
    params: &[
        ParamInfo::choice("interval", "Interval", INTERVALS, 2),
        ParamInfo::new("offset", "Offset", 0.0, 15.0, 8.0, Unit::Generic),
        ParamInfo::choice("grid", "Grid", GRIDS, 4),
        ParamInfo::new("chance", "Chance", 0.0, 1.0, 1.0, Unit::Normal),
        ParamInfo::new("gate", "Gate", 1.0, 32.0, 4.0, Unit::Generic),
        ParamInfo::new("pitch", "Pitch", -24.0, 0.0, 0.0, Unit::Semitones).group("Repeats"),
        ParamInfo::new(
            "pitch_decay",
            "Pitch Decay",
            0.0,
            12.0,
            0.0,
            Unit::Semitones,
        )
        .group("Repeats"),
        ParamInfo::new("decay", "Decay", 0.0, 1.0, 0.0, Unit::Normal).group("Repeats"),
        ParamInfo::new("volume", "Volume", -36.0, 6.0, 0.0, Unit::Db).group("Repeats"),
        ParamInfo::new("filter", "Filter", 0.0, 1.0, 0.0, Unit::Toggle).group("Filter"),
        ParamInfo::new("freq", "Frequency", 50.0, 18_000.0, 1_000.0, Unit::Hz).group("Filter"),
        ParamInfo::new("width", "Width", 0.0, 1.0, 0.5, Unit::Normal).group("Filter"),
        ParamInfo::choice("mode", "Mode", MODES, 1),
    ],
};

const INTERVALS: &[&str] = &["1/4", "1/2", "1 bar", "2 bars", "4 bars"];
const INTERVAL_BEATS: [f64; 5] = [1.0, 2.0, 4.0, 8.0, 16.0];
const GRIDS: &[&str] = &[
    "1/4", "1/4T", "1/8", "1/8T", "1/16", "1/16T", "1/32", "1/32T",
];
const GRID_BEATS: [f64; 8] = [
    1.0,
    2.0 / 3.0,
    0.5,
    1.0 / 3.0,
    0.25,
    1.0 / 6.0,
    0.125,
    1.0 / 12.0,
];
const MODES: &[&str] = &["Mix", "Insert", "Gate"];

static PRESETS: &[Preset] = &[
    Preset {
        name: "Classic Stutter",
        tags: &["stutter", "classic", "drums", "edm"],
        params: &[("grid", 4.0), ("gate", 4.0), ("offset", 12.0)],
    },
    Preset {
        name: "Snare Roll",
        tags: &["roll", "snare", "build", "drums"],
        params: &[
            ("grid", 6.0),
            ("gate", 4.0),
            ("offset", 12.0),
            ("decay", 0.1),
        ],
    },
    Preset {
        name: "Triplet Roll",
        tags: &["triplet", "roll", "swing", "hiphop"],
        params: &[("grid", 5.0), ("gate", 6.0), ("offset", 10.0)],
    },
    Preset {
        name: "Random Glitch",
        tags: &["glitch", "random", "idm", "chance"],
        params: &[
            ("interval", 0.0),
            ("offset", 0.0),
            ("chance", 0.3),
            ("grid", 6.0),
            ("gate", 2.0),
        ],
    },
    Preset {
        name: "Tape Stop Stutter",
        tags: &["tape stop", "pitch", "down", "fx"],
        params: &[
            ("grid", 2.0),
            ("gate", 8.0),
            ("pitch_decay", 3.0),
            ("decay", 0.15),
        ],
    },
    Preset {
        name: "Telephone Repeats",
        tags: &["filter", "telephone", "lofi", "vocal"],
        params: &[
            ("filter", 1.0),
            ("freq", 1_500.0),
            ("width", 0.3),
            ("mode", 0.0),
            ("decay", 0.25),
            ("gate", 8.0),
        ],
    },
    Preset {
        name: "Echo Fade",
        tags: &["echo", "fade", "mix", "dub"],
        params: &[
            ("mode", 0.0),
            ("grid", 2.0),
            ("gate", 12.0),
            ("decay", 0.35),
            ("volume", -6.0),
        ],
    },
    Preset {
        name: "Half-Bar Grab",
        tags: &["loop", "half bar", "breakdown", "drums"],
        params: &[
            ("interval", 3.0),
            ("offset", 0.0),
            ("grid", 0.0),
            ("gate", 16.0),
            ("chance", 0.5),
        ],
    },
    Preset {
        name: "Gated Buzz",
        tags: &["gate", "buzz", "extreme", "glitch"],
        params: &[
            ("mode", 2.0),
            ("interval", 0.0),
            ("offset", 0.0),
            ("grid", 7.0),
            ("gate", 3.0),
            ("pitch", -5.0),
        ],
    },
];

/// The longest slice: one beat at the slowest tempo.
const MIN_BPM: f32 = 20.0;
/// Fade at each end of a repeated slice and on dry mutes, in seconds.
const FADE_S: f32 = 0.002;

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Mix,
    Insert,
    Gate,
}

pub struct BeatRepeat {
    sr: f32,
    bpm: f32,
    interval: usize,
    offset: f32,
    grid: usize,
    chance: f32,
    gate: f32,
    pitch: f32,
    pitch_decay: f32,
    decay: f32,
    volume: f32,
    filter_on: bool,
    freq: f32,
    width: f32,
    /// Band-pass gain makeup (the SVF's damping), so the peak of the band is at unity.
    filter_k: f32,
    mode: Mode,

    buf: [Vec<f32>; 2],
    filt: [Svf; 2],
    rng: Rng,
    /// Beats since reset.
    beat: f64,
    next_trigger: f64,
    active: bool,
    end_beat: f64,
    slice_len: usize,
    slice_pos: usize,
    /// Slices played since the trigger; 0 is the one being recorded.
    repeat: u32,
    rate: f32,
    gain: f32,
    fade: usize,
    dry_gain: f32,
}

impl BeatRepeat {
    pub fn new(sample_rate: f32) -> Self {
        let cap = (60.0 / MIN_BPM * sample_rate).ceil() as usize + 2;
        let mut b = Self {
            sr: sample_rate,
            bpm: 120.0,
            interval: 2,
            offset: 8.0,
            grid: 4,
            chance: 1.0,
            gate: 4.0,
            pitch: 0.0,
            pitch_decay: 0.0,
            decay: 0.0,
            volume: 1.0,
            filter_on: false,
            freq: 1_000.0,
            width: 0.5,
            filter_k: 1.0,
            mode: Mode::Insert,
            buf: [vec![0.0; cap], vec![0.0; cap]],
            filt: [Svf::default(), Svf::default()],
            rng: Rng::new(0x5eed),
            beat: 0.0,
            next_trigger: 0.0,
            active: false,
            end_beat: 0.0,
            slice_len: 1,
            slice_pos: 0,
            repeat: 0,
            rate: 1.0,
            gain: 1.0,
            fade: ((FADE_S * sample_rate) as usize).max(1),
            dry_gain: 1.0,
        };
        b.update_filter();
        b.reset();
        b
    }

    fn update_filter(&mut self) {
        let res = 0.9 * (1.0 - self.width);
        self.filter_k = 2.0 - 1.98 * res;
        for f in &mut self.filt {
            f.set(self.freq, res, self.sr);
        }
    }

    /// The first trigger beat after the current position on the interval/offset grid.
    fn schedule(&mut self) {
        let every = INTERVAL_BEATS[self.interval];
        let off = (self.offset as f64 * 0.25) % every;
        let k = ((self.beat - off) / every).ceil().max(0.0);
        self.next_trigger = off + k * every;
    }

    fn start_repeat(&mut self) {
        let spb = 60.0 / self.bpm as f64 * self.sr as f64;
        let len = (GRID_BEATS[self.grid] * spb).round() as usize;
        self.slice_len = len.clamp(16, self.buf[0].len());
        self.slice_pos = 0;
        self.repeat = 0;
        self.end_beat = self.beat + self.gate as f64 * 0.25;
        self.active = true;
    }

    fn next_slice(&mut self) {
        self.repeat += 1;
        let n = (self.repeat - 1) as f32;
        let semis = (self.pitch - self.pitch_decay * n).max(-48.0);
        self.rate = (semis / 12.0).exp2();
        self.gain = self.volume * (1.0 - self.decay).powi(n as i32);
    }

    fn choice(value: f32, n: usize) -> usize {
        value.round().clamp(0.0, (n - 1) as f32) as usize
    }
}

impl Effect for BeatRepeat {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_param(&mut self, id: &str, value: f32) {
        match id {
            "interval" => {
                self.interval = Self::choice(value, INTERVALS.len());
                self.schedule();
            }
            "offset" => {
                self.offset = value.round().clamp(0.0, 15.0);
                self.schedule();
            }
            "grid" => self.grid = Self::choice(value, GRIDS.len()),
            "chance" => self.chance = value.clamp(0.0, 1.0),
            "gate" => self.gate = value.round().clamp(1.0, 32.0),
            "pitch" => self.pitch = value.clamp(-24.0, 0.0),
            "pitch_decay" => self.pitch_decay = value.clamp(0.0, 12.0),
            "decay" => self.decay = value.clamp(0.0, 1.0),
            "volume" => self.volume = db_to_gain(value.clamp(-36.0, 6.0)),
            "filter" => self.filter_on = value >= 0.5,
            "freq" => {
                self.freq = value.clamp(50.0, 18_000.0);
                self.update_filter();
            }
            "width" => {
                self.width = value.clamp(0.0, 1.0);
                self.update_filter();
            }
            "mode" => {
                self.mode = match Self::choice(value, MODES.len()) {
                    0 => Mode::Mix,
                    1 => Mode::Insert,
                    _ => Mode::Gate,
                }
            }
            _ => {}
        }
    }

    fn set_tempo(&mut self, bpm: f32) {
        self.bpm = bpm.clamp(MIN_BPM, 999.0);
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let beat_step = self.bpm as f64 / 60.0 / self.sr as f64;
        let ramp = 1.0 / self.fade as f32;
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            if self.beat >= self.next_trigger {
                self.next_trigger += INTERVAL_BEATS[self.interval];
                if self.chance > 0.0 && self.rng.next_unit() < self.chance {
                    self.start_repeat();
                }
            }
            if self.active && self.beat >= self.end_beat {
                self.active = false;
            }

            let mut wet = [0.0f32; 2];
            if self.active {
                let pos = self.slice_pos;
                if self.repeat == 0 {
                    self.buf[0][pos] = *l;
                    self.buf[1][pos] = *r;
                } else {
                    let len = self.slice_len;
                    let read = pos as f32 * self.rate;
                    let i = (read as usize).min(len - 2);
                    let f = (read - i as f32).min(1.0);
                    let edge = pos.min(len - pos).min(self.fade) as f32 * ramp;
                    let g = self.gain * edge;
                    for (k, w) in wet.iter_mut().enumerate() {
                        let b = &self.buf[k];
                        let mut x = b[i] + (b[i + 1] - b[i]) * f;
                        if self.filter_on {
                            x = self.filt[k].process(x).band * self.filter_k;
                        }
                        *w = x * g;
                    }
                }
                self.slice_pos += 1;
                if self.slice_pos >= self.slice_len {
                    self.slice_pos = 0;
                    self.next_slice();
                }
            }

            let dry_target = match self.mode {
                Mode::Mix => 1.0,
                Mode::Insert if self.active && self.repeat > 0 => 0.0,
                Mode::Insert => 1.0,
                Mode::Gate => 0.0,
            };
            self.dry_gain += (dry_target - self.dry_gain).clamp(-ramp, ramp);
            *l = *l * self.dry_gain + wet[0];
            *r = *r * self.dry_gain + wet[1];
            self.beat += beat_step;
        }
    }

    fn reset(&mut self) {
        self.rng = Rng::new(0x5eed);
        self.beat = 0.0;
        self.active = false;
        self.repeat = 0;
        self.slice_pos = 0;
        self.rate = 1.0;
        self.gain = self.volume;
        self.dry_gain = if self.mode == Mode::Gate { 0.0 } else { 1.0 };
        for b in &mut self.buf {
            b.fill(0.0);
        }
        for f in &mut self.filt {
            f.reset();
        }
        self.schedule();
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
        let mut rng = Rng::new(7);
        (0..n).map(|_| rng.next_f32() * 0.5).collect()
    }

    /// At 120 bpm a 1/16 slice is 6000 samples; triggered on beat 0, held for one beat.
    fn stutter() -> BeatRepeat {
        let mut b = BeatRepeat::new(SR);
        b.set_tempo(120.0);
        b.set_param("interval", 0.0);
        b.set_param("offset", 0.0);
        b.set_param("grid", 4.0);
        b.set_param("gate", 4.0);
        b.reset();
        b
    }

    #[test]
    fn presets_in_range() {
        for p in PRESETS {
            for (id, v) in p.params {
                let info = INFO.params.iter().find(|i| i.id == *id).expect(id);
                assert!(*v >= info.min && *v <= info.max, "{} {id}", p.name);
            }
        }
    }

    #[test]
    fn repeats_the_captured_slice_on_the_grid() {
        let mut b = stutter();
        let input = noise(24_000);
        let mut l = input.clone();
        let mut r = input.clone();
        b.process(&mut l, &mut r);
        // The first slice passes through as it is recorded.
        assert_eq!(&l[..5_000], &input[..5_000]);
        // Then it loops, dry muted, three times over the rest of the beat.
        for rep in 1..4 {
            for i in 200..5_800 {
                let o = rep * 6_000 + i;
                assert!((l[o] - input[i]).abs() < 1e-6, "repeat {rep} sample {i}");
            }
        }
        // The gate closes after one beat: the dry is back.
        let mut l = noise(4_800);
        let mut r = l.clone();
        let want = l.clone();
        b.process(&mut l, &mut r);
        assert!((l[1_000] - want[1_000]).abs() < 1e-6);
    }

    #[test]
    fn tempo_sets_slice_length_and_chance_zero_is_transparent() {
        let mut b = stutter();
        b.set_tempo(240.0);
        b.reset();
        let input = noise(12_000);
        let mut l = input.clone();
        let mut r = input.clone();
        b.process(&mut l, &mut r);
        assert_eq!(b.slice_len, 3_000);
        assert!((l[3_000 + 1_000] - input[1_000]).abs() < 1e-6);

        b.set_param("chance", 0.0);
        b.reset();
        let mut l = input.clone();
        let mut r = input.clone();
        b.process(&mut l, &mut r);
        assert_eq!(l, input);
    }

    #[test]
    fn decay_pitch_filter_gate_mode_stay_in_range_and_reset_clears() {
        let mut b = stutter();
        b.set_param("interval", 4.0);
        b.set_param("gate", 32.0);
        b.set_param("grid", 7.0);
        b.set_param("pitch_decay", 12.0);
        b.set_param("pitch", -24.0);
        b.set_param("decay", 0.3);
        b.set_param("volume", 6.0);
        b.set_param("filter", 1.0);
        b.set_param("width", 0.0);
        b.set_param("mode", 2.0);
        b.reset();
        let mut l = noise(48_000);
        let mut r = l.clone();
        b.process(&mut l, &mut r);
        assert!(l.iter().chain(&r).all(|x| x.is_finite() && x.abs() < 4.0));
        // Gate mode: only repeats, and they fade by `decay` each time.
        let early = l[2_000..4_000].iter().fold(0f32, |m, x| m.max(x.abs()));
        let late = l[40_000..44_000].iter().fold(0f32, |m, x| m.max(x.abs()));
        assert!(early > 0.05 && late < early * 0.1, "{early} {late}");
        b.reset();
        let mut l = vec![0.0; 9_600];
        let mut r = vec![0.0; 9_600];
        b.process(&mut l, &mut r);
        assert!(l.iter().chain(&r).all(|x| *x == 0.0));
    }
}
