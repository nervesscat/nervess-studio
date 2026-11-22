//! Multisampler: a zone-based sampler for sampled instrument libraries, loaded from SFZ.
//!
//! Every zone (an SFZ region) carries its own key and velocity range, root key and pitch
//! tracking, tune, volume and pan, start offset and end, loop (continuous or while held, with
//! a crossfade), trigger (attack, release, first or legato), round-robin position, random
//! layer range, choke group (`group`/`off_by`), amp envelope (delay, attack, hold, decay,
//! sustain, release), filter (low/high/band-pass or notch, cutoff, resonance, key and velocity
//! tracking) with its own envelope, and amp, filter and pitch LFOs. See [`crate::sfz`] for the
//! opcodes read.
//!
//! Zones come from the project's `Device::data`:
//! - `sfz` = the path of an `.sfz` file (sample paths resolve against its folder);
//! - `region.<name>` = one zone as inline SFZ opcodes, e.g.
//!   `"sample=/kits/kick.wav key=36 loop_mode=one_shot"`; `sample` may be `factory:<name>`
//!   or a generator (`*sine`, `*saw`, `*square`, `*triangle`, `*noise`, `*silence`);
//! - `folder` = a directory of WAVs mapped by their names: note, velocity layer, round-robin
//!   take and release samples ([`crate::automap`]);
//! - `sf2` = the path of a SoundFont 2 file and `sf2_preset` = which preset (empty: the first;
//!   an index, `bank:program` or a name), read by [`crate::sf2`].
//!
//! `sf2`, `sfz` and `folder` may also be `soundbank:<id>/<file>`, a bank of the soundbank
//! library ([`crate::bankref`]).
//!
//! With no zones, the factory tone plays across the keyboard. Device params scale what every
//! zone does: the amp envelope and filter used by zones that set none of their own, a
//! brightness offset for every cutoff, the release-sample level, round-robin mode, tune, pitch
//! bend range, mod-wheel vibrato, interpolation and a vintage sampler character.
//!
//! Samples are decoded when the data is set (off the audio thread) and shared between zones
//! that use the same file; nothing on the audio thread allocates, locks or does I/O. WAVs
//! longer than 10 s (data `stream_over` = seconds, or `off`) keep only their first frames in
//! memory and stream the rest from disk ([`crate::stream`]), so large libraries load fast and
//! fit in memory.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use studio_device::{db_to_gain, DeviceInfo, DeviceRole, Instrument, ParamInfo, Preset, Unit};
use studio_dsp::Svf;

use crate::factory;
use crate::retro::{self, Retro};
use crate::sampler::{load_source, Interp, SampleBuf, Sampler};
use crate::sfz::{self, FilterType, LoopMode, Region, Trigger};
use crate::stream::{self, Request, Streamer};

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "synth.multisampler",
    name: "Multisampler",
    role: DeviceRole::Instrument,
    category: "Sampler",
    description: "Zone-based sampler for multisampled libraries. Data `sfz` = an .sfz file \
                  path; `sf2` = a SoundFont (.sf2) path with `sf2_preset` = index, bank:program or name; \
                  `folder` = a directory of WAVs auto-mapped by name (note, \
                  pp..ff or v1.. velocity layers, rr1.. round robins, rel release samples); \
                  `region.<name>` = one zone as SFZ opcodes (\"sample=<path|factory:name|\
                  *sine> lokey= hikey= pitch_keycenter= lovel= hivel= ...\"). Per zone: key/\
                  velocity ranges, round robin (seq_length/seq_position), random layers \
                  (lorand/hirand), loops with crossfade (loop_mode/loop_start/loop_end/\
                  loop_crossfade), release samples (trigger=release, rt_decay), choke groups \
                  (group/off_by), amp DAHDSR (ampeg_*), filter with envelope (fil_type, cutoff, \
                  resonance, fileg_*), amp/filter/pitch LFOs. Device params set the envelope and \
                  filter for zones without their own, brightness, release-sample level, \
                  round-robin mode, tune, bend range, mod-wheel vibrato and retro character. \
                  With no zones the factory tone plays.",
    params: &[
        ParamInfo::new("tune", "Tune", -24.0, 24.0, 0.0, Unit::Semitones).group("Pitch"),
        ParamInfo::new("fine", "Fine", -100.0, 100.0, 0.0, Unit::Cents).group("Pitch"),
        ParamInfo::new("bend", "Bend Range", 0.0, 24.0, 2.0, Unit::Semitones).group("Pitch"),
        ParamInfo::new("vibrato", "Mod Vibrato", 0.0, 100.0, 30.0, Unit::Cents).group("Pitch"),
        ParamInfo::new("attack", "Attack", 0.0, 10.0, 0.001, Unit::Seconds).group("Amp"),
        ParamInfo::new("decay", "Decay", 0.0, 20.0, 0.0, Unit::Seconds).group("Amp"),
        ParamInfo::new("sustain", "Sustain", 0.0, 1.0, 1.0, Unit::Normal).group("Amp"),
        ParamInfo::new("release", "Release", 0.001, 20.0, 0.15, Unit::Seconds).group("Amp"),
        ParamInfo::new("vel_sens", "Velocity", 0.0, 1.0, 1.0, Unit::Normal).group("Amp"),
        ParamInfo::choice(
            "filter",
            "Filter",
            &["Zones", "Low-pass", "Band-pass", "High-pass", "Off"],
            0,
        )
        .group("Filter"),
        ParamInfo::new("cutoff", "Cutoff", 20.0, 20_000.0, 20_000.0, Unit::Hz).group("Filter"),
        ParamInfo::new("resonance", "Resonance", 0.0, 1.0, 0.0, Unit::Normal).group("Filter"),
        ParamInfo::new("bright", "Brightness", -48.0, 48.0, 0.0, Unit::Semitones).group("Filter"),
        ParamInfo::choice("round_robin", "Round Robin", &["Zones", "Random", "Off"], 0)
            .group("Zones"),
        ParamInfo::new("rel_level", "Release Samples", -48.0, 12.0, 0.0, Unit::Db).group("Zones"),
        ParamInfo::choice("interp", "Interpolation", &["Cubic", "Linear", "Drop"], 0)
            .group("Sample"),
        ParamInfo::choice("retro", "Retro", retro::LABELS, 0).group("Character"),
        ParamInfo::new("gain", "Gain", -48.0, 12.0, -12.0, Unit::Db),
    ],
};

const VOICES: usize = 64;
/// Pitch, filter and LFOs are updated every this many samples.
const CONTROL: usize = 16;
/// Choke and voice-steal fade, in seconds.
const FADE: f32 = 0.005;
const CHUNK: usize = 1024;
/// The shortest amp attack and release, so the fastest settings do not click (seconds).
const MIN_ATTACK: f32 = 0.002;
const MIN_RELEASE: f32 = 0.02;
/// Time constant of the envelopes' declick smoother (seconds).
const DECLICK: f32 = 0.0007;
/// Frames of a streamed voice's read window (enough for 4 octaves up with cubic taps).
const WIN: usize = 64;
/// Samples longer than this (seconds) stream from disk unless data `stream_over` says else.
const STREAM_OVER: f32 = 10.0;

/// A zone, ready to play: its region and everything derived from it and its sample.
struct Zone {
    /// The data key it came from (`sfz` or `region.<name>`).
    key: String,
    region: Region,
    buf: Arc<SampleBuf>,
    root: f32,
    gain: f32,
    pan: (f32, f32),
    loop_mode: LoopMode,
    /// `[start, end)` in frames.
    lp: Option<(f64, f64)>,
    xfade: f64,
    /// Exclusive end of playback, frames.
    end: f64,
    /// Resonance as the state-variable filter's 0..1.
    res: f32,
    /// How many note-ons matched it, for round robin.
    seq_count: u32,
    /// The disk stream source, when only the sample's head is in memory.
    stream: Option<usize>,
    /// The sample's full length in frames.
    frames: usize,
    /// Octave mip-maps of an in-memory sample (half, quarter, ... rate, band-limited), read
    /// when a voice plays it pitched up so it does not alias.
    mips: Vec<SampleBuf>,
}

impl Zone {
    fn new(key: &str, region: Region, buf: Arc<SampleBuf>) -> Self {
        let len = buf.len();
        Self::with_len(key, region, buf, len, None)
    }

    /// A zone whose sample is `len` frames long, of which `buf` may hold only the head
    /// (`stream` then names the disk source of the rest).
    fn with_len(
        key: &str,
        region: Region,
        buf: Arc<SampleBuf>,
        frames: usize,
        stream: Option<usize>,
    ) -> Self {
        let len = frames as f64;
        let root = region.keycenter.or(buf.file_root).unwrap_or(60) as f32;
        let has_loop =
            buf.file_loop.is_some() || region.loop_start.is_some() || region.loop_end.is_some();
        let loop_mode = region.loop_mode.unwrap_or(if has_loop {
            LoopMode::Continuous
        } else {
            LoopMode::NoLoop
        });
        let (fs, fe) = buf.file_loop.unwrap_or((0, frames));
        let s = region.loop_start.map_or(fs, |s| s as usize) as f64;
        let e = region.loop_end.map_or(fe, |e| e as usize + 1) as f64;
        let e = e.min(len);
        let lp = (e > s + 1.0).then_some((s, e));
        let xfade = lp.map_or(0.0, |(s, e)| {
            (region.loop_crossfade as f64 * buf.rate as f64)
                .min(s)
                .min(e - s)
        });
        let end = region.end.map_or(len, |e| (e as f64 + 1.0).min(len));
        let p = region.pan / 100.0;
        // Resonance in dB as the filter's Q (0 dB = Butterworth).
        let q = std::f32::consts::FRAC_1_SQRT_2 * db_to_gain(region.resonance);
        let res = ((2.0 - 1.0 / q) / 1.98).clamp(0.0, 0.98);
        Self {
            key: key.to_string(),
            gain: db_to_gain(region.volume),
            pan: ((1.0 - p).min(1.0), (1.0 + p).min(1.0)),
            root,
            loop_mode,
            lp,
            xfade,
            end,
            res,
            seq_count: 0,
            stream,
            frames,
            mips: if stream.is_none() {
                mips(&buf)
            } else {
                Vec::new()
            },
            region,
            buf,
        }
    }

    fn matches(&self, note: u8, vel: u8) -> bool {
        let r = &self.region;
        (r.lokey..=r.hikey).contains(&note) && (r.lovel..=r.hivel).contains(&vel)
    }
}

/// Delay-attack-hold-decay-sustain-release envelope: linear attack, exponential decay and
/// release (to -80 dB in the given time).
#[derive(Debug, Clone, Copy, Default)]
struct Env {
    stage: Stage,
    value: f32,
    counter: u32,
    delay: u32,
    attack_step: f32,
    hold: u32,
    decay_k: f32,
    sustain: f32,
    release_k: f32,
    /// The output after the declick one-pole (`k` its coefficient), so stage corners and
    /// retriggers ramp instead of stepping, like an analog VCA's slew.
    out: f32,
    k: f32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Stage {
    #[default]
    Idle,
    Delay,
    Attack,
    Hold,
    Decay,
    Sustain,
    Release,
}

fn coef(seconds: f32, sr: f32) -> f32 {
    if seconds <= 0.0 {
        0.0
    } else {
        (-9.21 / (seconds * sr)).exp()
    }
}

impl Env {
    /// `[delay, attack, hold, decay, sustain 0..1, release]`, seconds.
    fn start(&mut self, t: [f32; 6], sr: f32) {
        self.delay = (t[0].max(0.0) * sr) as u32;
        // Floors keep the shortest settings from clicking: 2 ms attack, 20 ms release.
        self.attack_step = 1.0 / (t[1].max(MIN_ATTACK) * sr).max(1.0);
        self.hold = (t[2].max(0.0) * sr) as u32;
        self.decay_k = coef(t[3], sr);
        self.sustain = t[4].clamp(0.0, 1.0);
        self.release_k = coef(t[5].max(MIN_RELEASE), sr);
        self.value = 0.0;
        self.k = 1.0 - (-1.0 / (DECLICK * sr)).exp();
        self.counter = 0;
        self.stage = if self.delay > 0 {
            Stage::Delay
        } else {
            Stage::Attack
        };
    }

    fn release(&mut self) {
        if self.stage != Stage::Idle {
            self.stage = Stage::Release;
        }
    }

    fn active(&self) -> bool {
        self.stage != Stage::Idle
    }

    #[inline]
    fn next(&mut self) -> f32 {
        match self.stage {
            Stage::Idle => {}
            Stage::Delay => {
                self.counter += 1;
                if self.counter >= self.delay {
                    self.stage = Stage::Attack;
                }
            }
            Stage::Attack => {
                self.value += self.attack_step;
                if self.value >= 1.0 {
                    self.value = 1.0;
                    self.counter = 0;
                    self.stage = if self.hold > 0 {
                        Stage::Hold
                    } else {
                        Stage::Decay
                    };
                }
            }
            Stage::Hold => {
                self.counter += 1;
                if self.counter >= self.hold {
                    self.stage = Stage::Decay;
                }
            }
            Stage::Decay => {
                self.value = self.sustain + (self.value - self.sustain) * self.decay_k;
                if (self.value - self.sustain).abs() < 1e-4 {
                    self.value = self.sustain;
                    self.stage = Stage::Sustain;
                }
            }
            Stage::Sustain => self.value = self.sustain,
            Stage::Release => {
                self.value *= self.release_k;
                if self.value < 1e-4 {
                    self.value = 0.0;
                    if self.out < 1e-4 {
                        self.stage = Stage::Idle;
                    }
                }
            }
        }
        self.out += (self.value - self.out) * self.k;
        if self.stage == Stage::Idle {
            self.out = 0.0;
        }
        self.out
    }
}

#[derive(Clone)]
struct Voice {
    active: bool,
    note: u8,
    velocity: f32,
    zone: usize,
    age: u64,
    /// The key was let go (or the zone is a release sample).
    released: bool,
    pos: f64,
    inc: f64,
    /// Frames of silence before the sample starts (`delay`).
    wait: u32,
    /// Extra level: release samples' `rt_decay` and the release-sample level.
    level: f32,
    /// Choke/steal fade: 1 while playing, falling to 0 once `fading`.
    fade: f32,
    fading: bool,
    amp: Env,
    fenv: Env,
    svf: [Svf; 2],
    /// Amp, filter and pitch LFO phases, 0..1.
    lfo: [f32; 3],
    tick: usize,
    /// Control-rate values.
    cut: f32,
    lfo_gain: f32,
    /// Which mip-map level the voice reads (0 = the sample itself).
    mip: usize,
    /// The disk stream slot, for a streamed zone: frames past the head come from it into
    /// the window, `[win_start, win_end)` in playing order.
    slot: Option<usize>,
    win: Box<[[f32; 2]; WIN]>,
    win_start: usize,
    win_end: usize,
}

impl Voice {
    fn new() -> Self {
        Self {
            active: false,
            note: 0,
            velocity: 0.0,
            zone: 0,
            age: 0,
            released: false,
            pos: 0.0,
            inc: 1.0,
            wait: 0,
            level: 1.0,
            fade: 1.0,
            fading: false,
            amp: Env::default(),
            fenv: Env::default(),
            svf: [Svf::default(), Svf::default()],
            lfo: [0.0; 3],
            tick: 0,
            mip: 0,
            cut: 20_000.0,
            lfo_gain: 1.0,
            slot: None,
            win: Box::new([[0.0; 2]; WIN]),
            win_start: stream::HEAD,
            win_end: stream::HEAD,
        }
    }
}

pub struct Multisampler {
    sr: f32,
    zones: Vec<Zone>,
    /// The factory tone, played when there are no zones.
    fallback: Vec<Zone>,
    voices: Vec<Voice>,
    clock: u64,
    /// Frames rendered, for how long keys were held.
    frames: u64,
    rng: u32,
    /// Per key: when it went down (in frames) and its velocity, for release samples.
    key_down: [u64; 128],
    key_vel: [f32; 128],
    held: [bool; 128],
    held_count: usize,

    tune: f32,
    fine: f32,
    bend_range: f32,
    bend: f32,
    vibrato: f32,
    mod_wheel: f32,
    amp_env: [f32; 4],
    vel_sens: f32,
    filter: u8,
    cutoff: f32,
    resonance: f32,
    bright: f32,
    round_robin: u8,
    rel_level: f32,
    interp: Interp,
    gain: f32,
    retro: Retro,
    scratch: [Vec<f32>; 2],
    /// The `sf2` file and `sf2_preset` selector.
    sf2: (String, String),
    /// Disk streaming, started with the first long sample.
    streamer: Option<Streamer>,
    stream_over: f32,
    /// The `sfz` and `region.*` data, to load again when `stream_over` changes.
    data: Vec<(String, String)>,
}

impl Multisampler {
    pub fn new(sample_rate: f32) -> Self {
        let fallback = factory::get("tone")
            .map(|buf| {
                vec![Zone::new(
                    "",
                    Region {
                        sample: "factory:tone".into(),
                        ..Region::default()
                    },
                    buf,
                )]
            })
            .unwrap_or_default();
        let mut s = Self {
            sr: sample_rate,
            zones: Vec::new(),
            fallback,
            voices: (0..VOICES).map(|_| Voice::new()).collect(),
            clock: 0,
            frames: 0,
            rng: 0x2545_f491,
            key_down: [0; 128],
            key_vel: [0.0; 128],
            held: [false; 128],
            held_count: 0,
            tune: 0.0,
            fine: 0.0,
            bend_range: 2.0,
            bend: 0.0,
            vibrato: 30.0,
            mod_wheel: 0.0,
            amp_env: [0.001, 0.0, 1.0, 0.15],
            vel_sens: 1.0,
            filter: 0,
            cutoff: 20_000.0,
            resonance: 0.0,
            bright: 0.0,
            round_robin: 0,
            rel_level: 1.0,
            interp: Interp::Cubic,
            gain: db_to_gain(-12.0),
            retro: Retro::new(sample_rate),
            scratch: [vec![0.0; CHUNK], vec![0.0; CHUNK]],
            sf2: (String::new(), String::new()),
            streamer: None,
            stream_over: STREAM_OVER,
            data: Vec::new(),
        };
        for p in INFO.params {
            s.set_param(p.id, p.default);
        }
        s
    }

    /// How many zones are loaded.
    pub fn zone_count(&self) -> usize {
        self.zones.len()
    }

    fn zones(&self) -> &[Zone] {
        if self.zones.is_empty() {
            &self.fallback
        } else {
            &self.zones
        }
    }

    fn zones_mut(&mut self) -> &mut [Zone] {
        if self.zones.is_empty() {
            &mut self.fallback
        } else {
            &mut self.zones
        }
    }

    fn random(&mut self) -> f32 {
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng = x;
        (x >> 8) as f32 / (1u32 << 24) as f32
    }

    fn kill_all(&mut self) {
        for v in &mut self.voices {
            v.active = false;
            if let (Some(slot), Some(st)) = (v.slot.take(), self.streamer.as_mut()) {
                st.stop(slot);
            }
        }
    }

    /// How many zones stream from disk.
    pub fn streamed_zones(&self) -> usize {
        self.zones.iter().filter(|z| z.stream.is_some()).count()
    }

    /// Fades out every voice whose zone is cut off by a new note in `group`.
    fn choke(&mut self, group: i64) {
        let zones = if self.zones.is_empty() {
            &self.fallback
        } else {
            &self.zones
        };
        for v in self.voices.iter_mut().filter(|v| v.active) {
            if zones[v.zone].region.off_by == Some(group) {
                v.fading = true;
            }
        }
    }

    /// Round robin and random-layer selection for a zone that matched by key and velocity.
    fn passes(&mut self, zi: usize, rand: f32, rr_rand: f32) -> bool {
        let mode = self.round_robin;
        let z = &mut self.zones_mut()[zi];
        z.seq_count = z.seq_count.wrapping_add(1);
        let r = &z.region;
        let len = r.seq_length.max(1) as u32;
        let pos = r.seq_position.max(1) as u32 - 1;
        let seq_ok = len == 1
            || match mode {
                0 => (z.seq_count - 1) % len == pos,
                1 => ((rr_rand * len as f32) as u32).min(len - 1) == pos,
                _ => pos == 0,
            };
        let rand_ok = rand >= r.lorand && (rand < r.hirand || r.hirand >= 1.0);
        seq_ok && rand_ok
    }

    fn free_voice(&mut self) -> usize {
        if let Some(i) = self.voices.iter().position(|v| !v.active) {
            return i;
        }
        // Steal the oldest released voice, else the oldest.
        let oldest = |released: bool| {
            self.voices
                .iter()
                .enumerate()
                .filter(|(_, v)| v.released == released)
                .min_by_key(|(_, v)| v.age)
                .map(|(i, _)| i)
        };
        oldest(true).or_else(|| oldest(false)).unwrap_or(0)
    }

    fn start_voice(&mut self, zi: usize, note: u8, velocity: f32, level: f32, released: bool) {
        let vi = self.free_voice();
        self.clock += 1;
        let sr = self.sr;
        let (amp_t, fil_t, offset, wait) = {
            let z = &self.zones()[zi];
            let r = &z.region;
            let d = self.amp_env;
            let amp_t = [
                r.ampeg[0].unwrap_or(0.0),
                r.ampeg[1].unwrap_or(d[0]),
                r.ampeg[2].unwrap_or(0.0),
                r.ampeg[3].unwrap_or(d[1]),
                r.ampeg[4].map_or(d[2], |s| s / 100.0),
                r.ampeg[5].unwrap_or(d[3]),
            ];
            let f = r.fileg;
            let fil_t = [0.0, f[0], f[1], f[2], f[3] / 100.0, f[4]];
            let mut offset = (r.offset as f64).min((z.end - 1.0).max(0.0));
            if z.stream.is_some() {
                offset = offset.min(stream::HEAD as f64 / 2.0);
            }
            (amp_t, fil_t, offset, (r.delay * sr) as u32)
        };
        let req = {
            let z = &self.zones()[zi];
            z.stream.map(|source| {
                let loops = matches!(z.loop_mode, LoopMode::Continuous | LoopMode::Sustain);
                let lp =
                    z.lp.filter(|&(_, e)| loops && e > stream::HEAD as f64)
                        .map(|(s, e)| (s as usize, e as usize));
                Request {
                    source,
                    end: z.end as usize,
                    lp,
                    xfade: z.xfade as usize,
                }
            })
        };
        if let Some(old) = self.voices[vi].slot.take() {
            if let Some(st) = self.streamer.as_mut() {
                st.stop(old);
            }
        }
        let slot = match (req, self.streamer.as_mut()) {
            (Some(req), Some(st)) => st.start(req),
            _ => None,
        };
        let v = &mut self.voices[vi];
        v.slot = slot;
        v.win_start = stream::HEAD;
        v.win_end = stream::HEAD;
        v.active = true;
        v.note = note;
        v.velocity = velocity;
        v.zone = zi;
        v.age = self.clock;
        v.released = released;
        v.pos = offset;
        v.wait = wait;
        v.level = level;
        v.fade = 1.0;
        v.fading = false;
        v.amp.start(amp_t, sr);
        v.fenv.start(fil_t, sr);
        v.svf = [Svf::default(), Svf::default()];
        v.lfo = [0.0; 3];
        v.tick = 0;
    }

    /// Starts every zone `trigger`ing on this note: attack-type zones on note-on, release
    /// zones on note-off.
    fn trigger(&mut self, note: u8, velocity: f32, release: Option<f32>) {
        let vel = ((velocity * 127.0).round() as u8).clamp(1, 127);
        let rand = self.random();
        let rr_rand = self.random();
        let held_others = self.held_count > usize::from(self.held[note as usize]);
        let count = self.zones().len();
        // Chokes first, so this note's own zones are not cut by its group.
        if release.is_none() {
            for zi in 0..count {
                let z = &self.zones()[zi];
                if z.region.trigger != Trigger::Release && z.matches(note, vel) {
                    let g = z.region.group;
                    if self.voices.iter().any(|v| v.active) {
                        self.choke(g);
                    }
                }
            }
        }
        for zi in 0..count {
            let z = &self.zones()[zi];
            let wanted = match (z.region.trigger, release) {
                (Trigger::Release, Some(_)) => true,
                (Trigger::Release, None) | (_, Some(_)) => false,
                (Trigger::Attack, None) => true,
                (Trigger::First, None) => !held_others,
                (Trigger::Legato, None) => held_others,
            };
            if !wanted || !z.matches(note, vel) || !self.passes(zi, rand, rr_rand) {
                continue;
            }
            let level = match release {
                Some(held_secs) => {
                    let rt = self.zones()[zi].region.rt_decay;
                    db_to_gain(-rt * held_secs) * self.rel_level
                }
                None => 1.0,
            };
            self.start_voice(zi, note, velocity, level, release.is_some());
        }
    }

    /// Adds every voice into `left`/`right` (the same length).
    fn render_voices(&mut self, left: &mut [f32], right: &mut [f32]) {
        let n = left.len().min(right.len());
        let sr = self.sr;
        let interp = if self.retro.mode() == retro::Mode::Off {
            self.interp
        } else {
            Interp::Drop
        };
        let fade_step = 1.0 / (FADE * sr);
        let lfo_step = CONTROL as f32 / sr;
        let bend = self.bend * self.bend_range;
        let tune = self.tune + self.fine / 100.0 + bend;
        let vib_cents = self.vibrato * self.mod_wheel;
        let bright = 2f32.powf(self.bright / 12.0);
        let (forced, dev_cut, dev_res) = (self.filter, self.cutoff, self.resonance);
        let gain = self.gain;
        let vel_sens = self.vel_sens;
        let zones = if self.zones.is_empty() {
            &self.fallback
        } else {
            &self.zones
        };
        let mut streamer = self.streamer.as_mut();
        for v in self.voices.iter_mut().filter(|v| v.active) {
            let z = &zones[v.zone];
            let r = &z.region;
            let (buf_l, buf_r) = (&z.buf.left[..], &z.buf.right[..]);
            let stereo = !buf_r.is_empty();
            let head_len = buf_l.len();
            // Loops inside the memory wrap here; streamed ones past the head are unrolled by
            // the stream, so the voice reads on in playing order and ends with the stream.
            let mem_loop = z.stream.is_none() || z.lp.is_some_and(|(_, e)| e <= head_len as f64);
            let unrolled =
                !mem_loop && matches!(z.loop_mode, LoopMode::Continuous | LoopMode::Sustain);
            let ratio = z.buf.rate as f64 / sr as f64;
            let ftype = match forced {
                0 => r.fil_type.or(r.cutoff.map(|_| FilterType::LowPass)),
                1 => Some(FilterType::LowPass),
                2 => Some(FilterType::BandPass),
                3 => Some(FilterType::HighPass),
                _ => None,
            };
            let (base_cut, res) = match (forced, r.cutoff) {
                (0, Some(c)) => (c, z.res),
                _ => (dev_cut, dev_res),
            };
            let vt = r.amp_veltrack / 100.0 * vel_sens;
            let vel_curve = v.velocity * v.velocity;
            let vel_gain = if vt >= 0.0 {
                1.0 - vt + vt * vel_curve
            } else {
                1.0 + vt * vel_curve
            };
            let base = gain * z.gain * vel_gain * v.level;
            let (pl, pr) = z.pan;
            let key_cents = r.fil_keytrack * (v.note as f32 - r.fil_keycenter as f32)
                + r.fil_veltrack * v.velocity;
            for j in 0..n {
                if v.wait > 0 {
                    v.wait -= 1;
                    continue;
                }
                if v.tick == 0 {
                    let tri = |p: f32| (p * std::f32::consts::TAU).sin();
                    let plfo = tri(v.lfo[2]) * r.pitchlfo.1 + tri(v.lfo[2]) * vib_cents;
                    let semis = (v.note as f32 - z.root) * r.keytrack / 100.0
                        + r.tune
                        + tune
                        + plfo / 100.0;
                    v.inc = ratio * 2f64.powf(semis as f64 / 12.0);
                    // Pitched up, read the octave below the step so nothing folds over.
                    v.mip = if v.inc * MIP_HEADROOM > 1.0 {
                        ((v.inc * MIP_HEADROOM).log2().ceil() as usize).min(z.mips.len())
                    } else {
                        0
                    };
                    let fenv = v.fenv.value;
                    let cents = key_cents + r.fileg_depth * fenv + tri(v.lfo[1]) * r.fillfo.1;
                    v.cut = base_cut * bright * 2f32.powf(cents / 1200.0);
                    if ftype.is_some() {
                        v.svf[0].set(v.cut, res, sr);
                        v.svf[1].set(v.cut, res, sr);
                    }
                    v.lfo_gain = if r.amplfo.1 != 0.0 {
                        db_to_gain(tri(v.lfo[0]) * r.amplfo.1)
                    } else {
                        1.0
                    };
                    v.lfo[0] = (v.lfo[0] + r.amplfo.0 * lfo_step).fract();
                    v.lfo[1] = (v.lfo[1] + r.fillfo.0 * lfo_step).fract();
                    let pf = if r.pitchlfo.0 > 0.0 {
                        r.pitchlfo.0
                    } else {
                        5.5
                    };
                    v.lfo[2] = (v.lfo[2] + pf * lfo_step).fract();
                }
                v.tick = (v.tick + 1) % CONTROL;
                v.fenv.next();

                let (mut l, mut rr);
                if z.stream.is_some() && v.pos + 3.0 >= head_len as f64 {
                    let need = v.pos.floor() as usize + 2;
                    let mut starved = v.slot.is_none() && need >= v.win_end;
                    if let (Some(slot), Some(st)) = (v.slot, streamer.as_mut()) {
                        while v.win_end <= need {
                            let Some((a, b)) = st.pop(slot) else {
                                starved = true;
                                break;
                            };
                            v.win[v.win_end % WIN] = [a, b];
                            v.win_end += 1;
                            v.win_start = v.win_start.max(v.win_end.saturating_sub(WIN));
                        }
                    }
                    if starved {
                        let done = match (v.slot, streamer.as_ref()) {
                            (Some(slot), Some(st)) => st.finished(slot),
                            _ => true,
                        };
                        if done {
                            v.active = false;
                            break;
                        }
                        // The disk is behind: hold the position until it catches up.
                        continue;
                    }
                    let (win, ws, we) = (&v.win, v.win_start, v.win_end);
                    let tap = |i: isize, c: usize| -> f32 {
                        if i < 0 {
                            0.0
                        } else if (i as usize) < head_len {
                            if c == 1 && stereo {
                                buf_r[i as usize]
                            } else {
                                buf_l[i as usize]
                            }
                        } else if (ws..we).contains(&(i as usize)) {
                            win[i as usize % WIN][c]
                        } else {
                            0.0
                        }
                    };
                    l = interpolate(|i| tap(i, 0), v.pos, interp);
                    rr = interpolate(|i| tap(i, 1), v.pos, interp);
                } else {
                    let (ml, mr, at) = mip_of(z, v.mip, v.pos);
                    l = Sampler::read(ml, at, false, interp);
                    rr = if stereo {
                        Sampler::read(mr, at, false, interp)
                    } else {
                        l
                    };
                }
                let looping = mem_loop
                    && z.lp.is_some()
                    && match z.loop_mode {
                        LoopMode::Continuous => true,
                        LoopMode::Sustain => !v.released,
                        _ => false,
                    };
                if looping && z.xfade > 0.0 {
                    if let Some((s, e)) = z.lp {
                        let from = e - z.xfade;
                        if v.pos >= from {
                            let t = ((v.pos - from) / z.xfade) as f32;
                            let back = v.pos - (e - s);
                            let (ml, mr, at) = mip_of(z, v.mip, back);
                            let bl = Sampler::read(ml, at, false, interp);
                            let br = if stereo {
                                Sampler::read(mr, at, false, interp)
                            } else {
                                bl
                            };
                            l = l * (1.0 - t) + bl * t;
                            rr = rr * (1.0 - t) + br * t;
                        }
                    }
                }
                if let Some(ft) = ftype {
                    let (a, b) = (v.svf[0].process(l), v.svf[1].process(rr));
                    (l, rr) = match ft {
                        FilterType::LowPass => (a.low, b.low),
                        FilterType::BandPass => (a.band, b.band),
                        FilterType::HighPass => (a.high, b.high),
                        FilterType::Notch => (a.low + a.high, b.low + b.high),
                    };
                }
                if v.fading {
                    v.fade -= fade_step;
                }
                let amp = v.amp.next() * base * v.lfo_gain * v.fade.max(0.0);
                left[j] += l * amp * pl;
                right[j] += rr * amp * pr;

                v.pos += v.inc;
                if looping {
                    if let Some((s, e)) = z.lp {
                        if v.pos >= e {
                            v.pos = s + (v.pos - e) % (e - s);
                        }
                    }
                }
                if (!unrolled && v.pos >= z.end) || !v.amp.active() || v.fade <= 0.0 {
                    v.active = false;
                    break;
                }
            }
            if !v.active {
                if let (Some(slot), Some(st)) = (v.slot.take(), streamer.as_mut()) {
                    st.stop(slot);
                }
            }
        }
    }

    /// Loads zones for a data key, decoding each distinct sample once (reusing ones already
    /// loaded).
    fn load(&mut self, key: &str, regions: Vec<Region>) -> Result<(), String> {
        type Loaded = (Arc<SampleBuf>, usize, Option<usize>);
        let mut pool: HashMap<String, Loaded> = HashMap::new();
        for z in self.zones.iter().filter(|z| z.key != "sf2") {
            pool.entry(z.region.sample.clone())
                .or_insert_with(|| (Arc::clone(&z.buf), z.frames, z.stream));
        }
        let mut errors = Vec::new();
        for r in regions {
            let loaded = match pool.get(&r.sample) {
                Some(l) => Ok(l.clone()),
                None => self.open_sample(&r.sample),
            };
            match loaded {
                Ok(l) => {
                    pool.insert(r.sample.clone(), l.clone());
                    let (buf, frames, stream) = l;
                    self.zones.push(Zone::with_len(key, r, buf, frames, stream));
                }
                Err(e) => errors.push(format!("{}: {e}", r.sample)),
            }
        }
        match errors.len() {
            0 => Ok(()),
            n => Err(format!("{n} sample(s) not loaded, first: {}", errors[0])),
        }
    }

    /// Decodes a sample, or for a WAV longer than `stream_over` seconds, only its head, with
    /// the rest streamed from disk. Returns the buffer, the full length and the stream source.
    fn open_sample(
        &mut self,
        value: &str,
    ) -> Result<(Arc<SampleBuf>, usize, Option<usize>), String> {
        let is_file = !value.starts_with('*') && factory::parse(value).is_none();
        if is_file && self.stream_over > 0.0 {
            let path = Path::new(value.trim());
            if let Ok((frames, rate)) = stream::wav_length(path) {
                if frames > stream::HEAD && frames as f32 > self.stream_over * rate {
                    let (src, head) = stream::open(path)?;
                    let frames = src.frames;
                    let st = self.streamer.get_or_insert_with(Streamer::new);
                    let id = st.add(src);
                    return Ok((head, frames, Some(id)));
                }
            }
        }
        let buf = load_sample(value)?;
        let frames = buf.len();
        Ok((buf, frames, None))
    }
}

/// Most octaves of mip-map a sample gets.
const MIP_LEVELS: usize = 5;
/// Pitched up, a voice reads the mip level whose step is at most 1 / this: the top of the
/// band then stays clear of the cubic interpolation's images.
const MIP_HEADROOM: f64 = 1.0;

/// A zone's frames at mip level `level`: its left and right channels and where `pos` (in the
/// sample's own frames) falls in them.
#[inline]
fn mip_of(z: &Zone, level: usize, pos: f64) -> (&[f32], &[f32], f64) {
    match level.checked_sub(1).and_then(|i| z.mips.get(i)) {
        Some(m) => (&m.left, &m.right, pos / (1u32 << level) as f64),
        None => (&z.buf.left, &z.buf.right, pos),
    }
}

/// Low-pass (63-tap Blackman-windowed sinc, cut at 0.21 of the rate so the band above the
/// new Nyquist is well down) and decimation by two.
fn halve(x: &[f32]) -> Vec<f32> {
    const N: usize = 63;
    const C: isize = (N / 2) as isize;
    const FC: f32 = 0.21;
    let mut h: Vec<f32> = (0..N)
        .map(|k| {
            let t = k as f32 - C as f32;
            let sinc = if t == 0.0 {
                2.0 * FC
            } else {
                (std::f32::consts::TAU * FC * t).sin() / (std::f32::consts::PI * t)
            };
            let w = 0.42 - 0.5 * (std::f32::consts::TAU * k as f32 / (N - 1) as f32).cos()
                + 0.08 * (2.0 * std::f32::consts::TAU * k as f32 / (N - 1) as f32).cos();
            sinc * w
        })
        .collect();
    let sum: f32 = h.iter().sum();
    h.iter_mut().for_each(|v| *v /= sum);
    let n = x.len() as isize;
    (0..x.len().div_ceil(2))
        .map(|o| {
            let c = 2 * o as isize;
            h.iter()
                .enumerate()
                .map(|(k, hk)| {
                    let i = c + k as isize - C;
                    if (0..n).contains(&i) {
                        hk * x[i as usize]
                    } else {
                        0.0
                    }
                })
                .sum()
        })
        .collect()
}

/// Octave mip-maps of a sample, down to a few dozen frames. Built when the zone loads.
fn mips(buf: &SampleBuf) -> Vec<SampleBuf> {
    let mut out: Vec<SampleBuf> = Vec::new();
    for _ in 0..MIP_LEVELS {
        let src = out.last().unwrap_or(buf);
        if src.len() < 64 {
            break;
        }
        let next = SampleBuf {
            left: halve(&src.left),
            right: if src.right.is_empty() {
                Vec::new()
            } else {
                halve(&src.right)
            },
            rate: src.rate / 2.0,
            file_loop: None,
            file_root: src.file_root,
        };
        out.push(next);
    }
    out
}

/// Reads between frames with `tap(i)` giving frame `i`, as [`Sampler::read`] does.
#[inline]
fn interpolate(tap: impl Fn(isize) -> f32, pos: f64, interp: Interp) -> f32 {
    let i = pos.floor() as isize;
    let t = (pos - pos.floor()) as f32;
    match interp {
        Interp::Drop => tap(i),
        Interp::Linear => {
            let (a, b) = (tap(i), tap(i + 1));
            a + (b - a) * t
        }
        Interp::Cubic => {
            let (xm, x0, x1, x2) = (tap(i - 1), tap(i), tap(i + 1), tap(i + 2));
            let c1 = 0.5 * (x1 - xm);
            let c2 = xm - 2.5 * x0 + 2.0 * x1 - 0.5 * x2;
            let c3 = 0.5 * (x2 - xm) + 1.5 * (x0 - x1);
            ((c3 * t + c2) * t + c1) * t + x0
        }
    }
}

/// A sample path, `factory:<name>`, or an SFZ generator (`*sine`, `*saw`, `*square`,
/// `*triangle`, `*noise`, `*silence`), as a looping single cycle (or a second of noise) at C4.
pub fn load_sample(value: &str) -> Result<Arc<SampleBuf>, String> {
    let Some(gen) = value.strip_prefix('*') else {
        return load_source(value);
    };
    const CYCLE: usize = 1024;
    let f = |shape: fn(f32) -> f32| -> Vec<f32> {
        (0..CYCLE).map(|i| shape(i as f32 / CYCLE as f32)).collect()
    };
    let left = match gen {
        "sine" => f(|t| (t * std::f32::consts::TAU).sin()),
        "saw" => f(|t| 1.0 - 2.0 * t),
        "square" => f(|t| if t < 0.5 { 1.0 } else { -1.0 }),
        "triangle" => f(|t| 1.0 - 4.0 * (t - 0.5).abs()),
        "silence" => vec![0.0; CYCLE],
        "noise" => {
            let mut x = 0x1234_5678u32;
            (0..48_000)
                .map(|_| {
                    x ^= x << 13;
                    x ^= x >> 17;
                    x ^= x << 5;
                    (x as f32 / u32::MAX as f32) * 2.0 - 1.0
                })
                .collect()
        }
        other => return Err(format!("no generator *{other}")),
    };
    let len = left.len();
    let rate = if gen == "noise" {
        48_000.0
    } else {
        CYCLE as f32 * studio_device::midi_to_hz(60.0)
    };
    Ok(Arc::new(SampleBuf {
        left,
        right: Vec::new(),
        rate,
        file_loop: Some((0, len)),
        file_root: Some(60),
    }))
}

impl Instrument for Multisampler {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_param(&mut self, id: &str, value: f32) {
        match id {
            "tune" => self.tune = value.clamp(-48.0, 48.0),
            "fine" => self.fine = value.clamp(-100.0, 100.0),
            "bend" => self.bend_range = value.clamp(0.0, 48.0),
            "vibrato" => self.vibrato = value.clamp(0.0, 1200.0),
            "attack" => self.amp_env[0] = value.max(0.0),
            "decay" => self.amp_env[1] = value.max(0.0),
            "sustain" => self.amp_env[2] = value.clamp(0.0, 1.0),
            "release" => self.amp_env[3] = value.max(0.001),
            "vel_sens" => self.vel_sens = value.clamp(0.0, 1.0),
            "filter" => self.filter = value.round().clamp(0.0, 4.0) as u8,
            "cutoff" => self.cutoff = value.clamp(20.0, 20_000.0),
            "resonance" => self.resonance = value.clamp(0.0, 1.0),
            "bright" => self.bright = value.clamp(-48.0, 48.0),
            "round_robin" => self.round_robin = value.round().clamp(0.0, 2.0) as u8,
            "rel_level" => self.rel_level = db_to_gain(value),
            "interp" => {
                self.interp = match value.round() as i32 {
                    1 => Interp::Linear,
                    2 => Interp::Drop,
                    _ => Interp::Cubic,
                }
            }
            "retro" => {
                let mode = retro::Mode::from_param(value);
                if mode != self.retro.mode() {
                    self.retro.set_mode(mode);
                    self.retro.reset();
                }
            }
            "gain" => self.gain = db_to_gain(value),
            _ => {}
        }
    }

    fn note_on(&mut self, pitch: u8, velocity: f32) {
        let pitch = pitch.min(127);
        if velocity <= 0.0 {
            self.note_off(pitch);
            return;
        }
        let velocity = velocity.clamp(0.0, 1.0);
        self.trigger(pitch, velocity, None);
        let k = pitch as usize;
        if !self.held[k] {
            self.held[k] = true;
            self.held_count += 1;
        }
        self.key_down[k] = self.frames;
        self.key_vel[k] = velocity;
    }

    fn note_off(&mut self, pitch: u8) {
        let pitch = pitch.min(127);
        let k = pitch as usize;
        if !self.held[k] {
            return;
        }
        self.held[k] = false;
        self.held_count -= 1;
        let zones = if self.zones.is_empty() {
            &self.fallback
        } else {
            &self.zones
        };
        for v in self.voices.iter_mut() {
            if v.active && v.note == pitch && !v.released {
                v.released = true;
                if let (Some(slot), Some(st)) = (v.slot, self.streamer.as_ref()) {
                    if zones[v.zone].loop_mode == LoopMode::Sustain {
                        st.release_loop(slot);
                    }
                }
                if zones[v.zone].loop_mode != LoopMode::OneShot {
                    v.amp.release();
                    v.fenv.release();
                }
            }
        }
        let held_secs = (self.frames - self.key_down[k]) as f32 / self.sr;
        let vel = self.key_vel[k];
        self.trigger(pitch, vel, Some(held_secs));
    }

    fn all_notes_off(&mut self) {
        self.kill_all();
        self.held = [false; 128];
        self.held_count = 0;
    }

    fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        let n = left.len().min(right.len());
        self.frames += n as u64;
        if self.retro.mode() == retro::Mode::Off {
            self.render_voices(&mut left[..n], &mut right[..n]);
            return;
        }
        let [mut sl, mut sr] = std::mem::take(&mut self.scratch);
        for start in (0..n).step_by(CHUNK) {
            let m = (n - start).min(CHUNK);
            let (a, b) = (&mut sl[..m], &mut sr[..m]);
            a.fill(0.0);
            b.fill(0.0);
            self.render_voices(a, b);
            self.retro.process(a, b);
            for j in 0..m {
                left[start + j] += a[j];
                right[start + j] += b[j];
            }
        }
        self.scratch = [sl, sr];
    }

    fn presets(&self) -> &'static [Preset] {
        PRESETS
    }

    fn pitch_bend(&mut self, bend: f32) {
        self.bend = bend.clamp(-1.0, 1.0);
    }

    fn mod_wheel(&mut self, amount: f32) {
        self.mod_wheel = amount.clamp(0.0, 1.0);
    }

    fn set_data(&mut self, key: &str, value: &str) {
        if key == "sf2" || key == "sf2_preset" {
            self.kill_all();
            let value = value.trim().to_string();
            if key == "sf2" {
                self.sf2.0 = value;
            } else {
                self.sf2.1 = value;
            }
            self.zones.retain(|z| z.key != "sf2");
            if self.sf2.0.is_empty() {
                return;
            }
            let path = crate::bankref::resolve(&self.sf2.0);
            match crate::sf2::load(Path::new(&path), &self.sf2.1) {
                Ok(l) => {
                    for (r, buf) in l.zones {
                        self.zones.push(Zone::new("sf2", r, buf));
                    }
                }
                Err(e) => eprintln!("synth.multisampler: sf2: {e}"),
            }
            return;
        }
        if key == "stream_over" {
            // Seconds; 0 or "off" keeps every sample in memory. Applies to samples loaded
            // after it.
            self.stream_over = match value.trim() {
                "" => STREAM_OVER,
                "off" => 0.0,
                v => v.parse::<f32>().unwrap_or(STREAM_OVER).max(0.0),
            };
            // Load everything again under the new threshold.
            self.kill_all();
            self.zones.retain(|z| z.key == "sf2");
            for (k, v) in self.data.clone() {
                self.load_data(&k, &v);
            }
            return;
        }
        if key != "sfz" && key != "folder" && !key.starts_with("region.") {
            return;
        }
        self.kill_all();
        self.zones.retain(|z| z.key != key);
        self.data.retain(|(k, _)| k != key);
        let value = value.trim();
        if value.is_empty() {
            return;
        }
        self.data.push((key.to_string(), value.to_string()));
        self.load_data(key, value);
    }
}

impl Multisampler {
    /// Loads the zones of an `sfz` or `region.*` data entry.
    fn load_data(&mut self, key: &str, value: &str) {
        let regions = if key == "sfz" {
            sfz::load(Path::new(&crate::bankref::resolve(value))).map(|p| p.regions)
        } else if key == "folder" {
            crate::automap::map_folder(Path::new(&crate::bankref::resolve(value)))
        } else {
            let dir = std::env::current_dir().unwrap_or_default();
            sfz::parse_region(value, &dir).map(|r| vec![r])
        };
        let loaded = regions.and_then(|r| self.load(key, r));
        if let Err(e) = loaded {
            eprintln!("synth.multisampler: {key}: {e}");
        }
    }
}

static PRESETS: &[Preset] = &[
    Preset {
        name: "Init",
        tags: &["init", "clean"],
        params: &[],
    },
    Preset {
        name: "Soft Keys",
        tags: &["keys", "soft", "warm", "mellow"],
        params: &[
            ("filter", 1.0),
            ("cutoff", 3_000.0),
            ("vel_sens", 0.8),
            ("release", 0.6),
        ],
    },
    Preset {
        name: "Pad Swell",
        tags: &["pad", "slow", "ambient", "swell"],
        params: &[("attack", 0.8), ("release", 2.5), ("bright", -12.0)],
    },
    Preset {
        name: "Dry Staccato",
        tags: &["short", "staccato", "tight", "percussive"],
        params: &[
            ("decay", 0.3),
            ("sustain", 0.0),
            ("release", 0.05),
            ("rel_level", -12.0),
        ],
    },
    Preset {
        name: "Bright Keys",
        tags: &["keys", "bright", "open", "present"],
        params: &[("bright", 12.0), ("vel_sens", 0.6), ("release", 0.4)],
    },
    Preset {
        name: "Long Release",
        tags: &["sustain", "long", "release", "ambient"],
        params: &[("release", 3.0), ("vel_sens", 0.7)],
    },
    Preset {
        name: "Muted Felt",
        tags: &["muted", "felt", "dark", "soft", "intimate"],
        params: &[
            ("filter", 1.0),
            ("cutoff", 900.0),
            ("resonance", 0.1),
            ("vel_sens", 0.5),
            ("gain", -10.0),
        ],
    },
    Preset {
        name: "MPC Grit",
        tags: &["lofi", "retro", "mpc60", "gritty", "hip-hop"],
        params: &[("retro", 2.0), ("decay", 1.5), ("sustain", 0.6)],
    },
    Preset {
        name: "Dusty 12-bit",
        tags: &["lofi", "retro", "crunchy", "sp-1200", "dusty"],
        params: &[("retro", 1.0), ("bright", -6.0), ("gain", -8.0)],
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    fn render(s: &mut Multisampler, frames: usize) -> (Vec<f32>, Vec<f32>) {
        let (mut l, mut r) = (vec![0.0; frames], vec![0.0; frames]);
        for (a, b) in l.chunks_mut(256).zip(r.chunks_mut(256)) {
            s.render(a, b);
        }
        (l, r)
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
    }

    fn crossings(x: &[f32]) -> usize {
        x.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count()
    }

    fn with(regions: &[(&str, &str)]) -> Multisampler {
        let mut s = Multisampler::new(SR);
        for (k, v) in regions {
            s.set_data(&format!("region.{k}"), v);
        }
        s
    }

    #[test]
    fn plays_the_factory_tone_with_no_zones() {
        let mut s = Multisampler::new(SR);
        s.note_on(60, 0.8);
        let (l, r) = render(&mut s, 9_600);
        assert!(rms(&l) > 0.01 && rms(&r) > 0.01);
        assert!(l.iter().chain(&r).all(|x| x.is_finite()));
    }

    #[test]
    fn pitch_follows_the_key_centre() {
        let mut s = with(&[("a", "sample=*sine pitch_keycenter=60")]);
        s.note_on(60, 1.0);
        let (l, _) = render(&mut s, 48_000);
        let c = crossings(&l[4_800..]) as f32 / 0.9;
        assert!((c - 261.6).abs() < 3.0, "{c} Hz");
        s.all_notes_off();
        s.note_on(72, 1.0);
        let (l, _) = render(&mut s, 48_000);
        let c = crossings(&l[4_800..]) as f32 / 0.9;
        assert!((c - 523.3).abs() < 5.0, "{c} Hz");
    }

    #[test]
    fn key_and_velocity_zones() {
        let mut s = with(&[
            ("soft", "sample=*sine lokey=48 hikey=72 hivel=64 volume=-30"),
            ("hard", "sample=*sine lokey=48 hikey=72 lovel=65"),
        ]);
        s.note_on(60, 0.3);
        let soft = rms(&render(&mut s, 4_800).0);
        s.all_notes_off();
        s.note_on(60, 1.0);
        let hard = rms(&render(&mut s, 4_800).0);
        assert!(hard > soft * 5.0, "{hard} vs {soft}");
        s.all_notes_off();
        s.note_on(30, 1.0);
        assert_eq!(rms(&render(&mut s, 4_800).0), 0.0, "outside every zone");
    }

    #[test]
    fn round_robin_takes_turns() {
        let mut s = with(&[
            ("a", "sample=*sine seq_length=3 seq_position=1"),
            ("b", "sample=*sine seq_length=3 seq_position=2"),
            ("c", "sample=*sine seq_length=3 seq_position=3"),
        ]);
        let mut order = Vec::new();
        for _ in 0..6 {
            s.all_notes_off();
            s.note_on(60, 1.0);
            let v = s.voices.iter().find(|v| v.active).unwrap();
            order.push(s.zones[v.zone].key.clone());
            assert_eq!(s.voices.iter().filter(|v| v.active).count(), 1);
        }
        let keys: Vec<&str> = order.iter().map(|k| &k["region.".len()..]).collect();
        assert_eq!(keys, ["a", "b", "c", "a", "b", "c"]);
    }

    #[test]
    fn release_samples_play_on_note_off_and_decay_with_hold_time() {
        let mut s = with(&[
            ("body", "sample=*sine ampeg_release=0.01"),
            (
                "rel",
                "sample=*noise trigger=release rt_decay=20 loop_mode=no_loop end=4799 pitch_keytrack=0",
            ),
        ]);
        s.note_on(60, 1.0);
        assert_eq!(s.voices.iter().filter(|v| v.active).count(), 1);
        render(&mut s, 4_800);
        s.note_off(60);
        let rel = s.voices.iter().find(|v| v.active && v.zone == 1).unwrap();
        let short_level = rel.level;
        let (l, _) = render(&mut s, 4_800);
        assert!(rms(&l[1_000..]) > 0.01, "the release sample sounds");
        s.note_on(60, 1.0);
        render(&mut s, 48_000);
        s.note_off(60);
        let rel = s
            .voices
            .iter()
            .filter(|v| v.active && v.zone == 1)
            .last()
            .unwrap();
        assert!(rel.level < short_level * 0.2, "held 1 s: 20 dB quieter");
    }

    #[test]
    fn sustain_loops_hold_while_the_key_is_down() {
        // A 0.1 s burst of noise looping its middle while held.
        let mut s = with(&[(
            "a",
            "sample=*noise pitch_keytrack=0 end=4799 loop_mode=loop_sustain loop_start=1000 loop_end=3000 \
             loop_crossfade=0.005 ampeg_release=5",
        )]);
        s.note_on(60, 1.0);
        let (l, _) = render(&mut s, 24_000);
        assert!(rms(&l[19_200..]) > 0.05, "still sounding after 0.4 s");
        s.note_off(60);
        render(&mut s, 9_600);
        assert!(
            s.voices.iter().all(|v| !v.active),
            "plays out to the end, then stops"
        );
    }

    #[test]
    fn one_shots_ignore_note_off_and_end_with_the_sample() {
        let mut s = with(&[(
            "a",
            "sample=*noise end=9599 loop_mode=one_shot pitch_keytrack=0",
        )]);
        s.note_on(36, 1.0);
        s.note_off(36);
        let (l, _) = render(&mut s, 12_000);
        assert!(rms(&l[4_000..9_000]) > 0.05);
        assert_eq!(rms(&l[9_700..]), 0.0);
    }

    #[test]
    fn off_by_chokes_a_group() {
        let mut s = with(&[
            ("open", "sample=*noise key=46 group=1 off_by=2"),
            ("closed", "sample=*noise key=42 group=2"),
        ]);
        s.note_on(46, 1.0);
        render(&mut s, 2_400);
        s.note_on(42, 1.0);
        render(&mut s, 2_400);
        let open: Vec<_> = s
            .voices
            .iter()
            .filter(|v| v.active && v.note == 46)
            .collect();
        assert!(open.is_empty(), "the open hat was cut");
        assert!(s.voices.iter().any(|v| v.active && v.note == 42));
    }

    #[test]
    fn first_and_legato_triggers() {
        let mut s = with(&[
            ("first", "sample=*sine trigger=first"),
            ("legato", "sample=*saw trigger=legato"),
        ]);
        s.note_on(60, 1.0);
        s.note_on(64, 1.0);
        let zones: Vec<usize> = s
            .voices
            .iter()
            .filter(|v| v.active)
            .map(|v| v.zone)
            .collect();
        assert_eq!(zones.len(), 2);
        assert!(zones.contains(&0) && zones.contains(&1));
        let first = s.voices.iter().find(|v| v.active && v.zone == 0).unwrap();
        assert_eq!(first.note, 60);
    }

    #[test]
    fn zone_filters_darken() {
        let mut open = with(&[("a", "sample=*saw")]);
        let mut dark = with(&[("a", "sample=*saw fil_type=lpf_2p cutoff=300")]);
        let hf = |s: &mut Multisampler| {
            s.note_on(60, 1.0);
            let (l, _) = render(s, 9_600);
            let d: Vec<f32> = l.windows(2).map(|w| w[1] - w[0]).collect();
            rms(&d[2_400..]) / rms(&l[2_400..])
        };
        assert!(hf(&mut dark) < hf(&mut open) * 0.5);
    }

    #[test]
    fn loads_an_sfz_file_with_wavs() {
        let dir = std::env::temp_dir().join(format!("msamp-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("smp")).unwrap();
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 44_100,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut w = hound::WavWriter::create(dir.join("smp/a3.wav"), spec).unwrap();
        for i in 0..44_100 {
            let x = (i as f32 * 220.0 / 44_100.0 * std::f32::consts::TAU).sin();
            w.write_sample((x * 20_000.0) as i16).unwrap();
        }
        w.finalize().unwrap();
        std::fs::write(
            dir.join("inst.sfz"),
            "<control> default_path=smp/\n<group> ampeg_release=0.2\n\
             <region> sample=a3.wav lokey=40 hikey=60 pitch_keycenter=a3\n\
             <region> sample=a3.wav lokey=61 hikey=80 pitch_keycenter=a3 transpose=12\n\
             <region> sample=missing.wav key=100\n",
        )
        .unwrap();
        let mut s = Multisampler::new(SR);
        s.set_data("sfz", dir.join("inst.sfz").to_str().unwrap());
        assert_eq!(s.zone_count(), 2, "the missing sample is skipped");
        assert!(Arc::ptr_eq(&s.zones[0].buf, &s.zones[1].buf), "shared");
        s.note_on(57, 1.0);
        let (l, _) = render(&mut s, 24_000);
        let c = crossings(&l[2_400..]) as f32 / 0.45;
        assert!((c - 220.0).abs() < 4.0, "{c} Hz");
        s.set_data("sfz", "");
        assert_eq!(s.zone_count(), 0);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn plays_a_soundfont_preset() {
        let p = crate::sf2::tests::write_tiny("msamp-sf2");
        let mut s = Multisampler::new(SR);
        s.set_data("sf2", p.to_str().unwrap());
        assert_eq!(s.zone_count(), 2);
        // The sample is ten cycles in 1000 frames at 44.1 kHz (441 Hz) with root 69 (440 Hz).
        s.note_on(57, 1.0);
        let (l, _) = render(&mut s, 48_000);
        let c = crossings(&l[4_800..]) as f32 / 0.9;
        assert!(
            (c - 220.5).abs() < 3.0,
            "{c} Hz: loops, an octave under the root"
        );
        s.all_notes_off();
        // Upper zone: an octave higher and exclusive class 2 chokes itself.
        s.note_on(81, 1.0);
        s.note_on(81, 1.0);
        render(&mut s, 2_400);
        assert_eq!(s.voices.iter().filter(|v| v.active).count(), 1);
        s.set_data("sf2_preset", "nope");
        assert_eq!(s.zone_count(), 0);
        s.set_data("sf2_preset", "Test");
        assert_eq!(s.zone_count(), 2);
        s.set_data("sf2", "");
        assert_eq!(s.zone_count(), 0);
        std::fs::remove_file(p).ok();
    }

    /// Renders in blocks, giving the streaming thread time as a real-time callback would.
    fn render_paced(s: &mut Multisampler, frames: usize) -> Vec<f32> {
        let mut out = Vec::with_capacity(frames);
        let (mut l, mut r) = ([0.0f32; 256], [0.0f32; 256]);
        while out.len() < frames {
            l.fill(0.0);
            r.fill(0.0);
            s.render(&mut l, &mut r);
            out.extend_from_slice(&l);
            std::thread::sleep(std::time::Duration::from_micros(300));
        }
        out
    }

    #[test]
    fn streams_long_samples_from_disk() {
        let p = std::env::temp_dir().join(format!("msamp-long-{}.wav", std::process::id()));
        let frames = stream::HEAD + 96_000;
        crate::stream::tests::write_sine(&p, frames, 200.0, 48_000);
        let mut s = Multisampler::new(SR);
        s.set_data(
            "region.a",
            &format!("sample={} pitch_keycenter=60", p.display()),
        );
        assert_eq!(s.streamed_zones(), 0, "2.7 s is under the 10 s default");
        s.set_data("stream_over", "1");
        assert_eq!((s.zone_count(), s.streamed_zones()), (1, 1));
        assert_eq!(
            s.zones[0].buf.len(),
            stream::HEAD,
            "only the head is in memory"
        );
        s.note_on(60, 1.0);
        let l = render_paced(&mut s, frames + 4_800);
        let st = s.streamer.as_ref().unwrap();
        assert!(st.frames_read() >= 90_000, "read {}", st.frames_read());
        // Continuous across the head: a 200 Hz sine never jumps.
        let jump = l[1_000..frames - 1_000]
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0, f32::max);
        let peak = l.iter().fold(0.0f32, |m, x| m.max(x.abs()));
        assert!(jump < peak * 0.05, "jump {jump} vs peak {peak}");
        let tail = &l[stream::HEAD + 10_000..stream::HEAD + 58_000];
        let hz = crossings(tail) as f32;
        assert!((hz - 200.0).abs() < 3.0, "{hz} Hz past the head");
        assert!(s.voices.iter().all(|v| !v.active), "ends with the file");
        std::fs::remove_file(p).ok();
    }

    #[test]
    fn streamed_sustain_loops_reach_past_the_head() {
        let p = std::env::temp_dir().join(format!("msamp-loop-{}.wav", std::process::id()));
        let frames = stream::HEAD + 24_000;
        crate::stream::tests::write_sine(&p, frames, 100.0, 48_000);
        let mut s = Multisampler::new(SR);
        s.set_data("stream_over", "0.1");
        s.set_data(
            "region.a",
            &format!(
                "sample={} pitch_keycenter=60 loop_mode=loop_sustain loop_start={} \
                 loop_end={} ampeg_release=0.05",
                p.display(),
                stream::HEAD - 4_800,
                stream::HEAD + 4_799
            ),
        );
        assert_eq!(s.streamed_zones(), 1);
        s.note_on(60, 1.0);
        let l = render_paced(&mut s, frames + 24_000);
        assert!(
            rms(&l[frames..]) > 0.05,
            "still looping past the file's length"
        );
        s.note_off(60);
        render_paced(&mut s, 9_600);
        assert!(s.voices.iter().all(|v| !v.active));
        std::fs::remove_file(p).ok();
    }

    #[test]
    fn maps_a_folder_by_file_names() {
        let dir = std::env::temp_dir().join(format!("msamp-folder-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for (name, hz) in [
            ("Keys_C4_p.wav", 261.6),
            ("Keys_C4_f.wav", 523.3),
            ("Keys_C5_p.wav", 523.3),
        ] {
            crate::stream::tests::write_sine(&dir.join(name), 9_600, hz, 48_000);
        }
        let mut s = Multisampler::new(SR);
        s.set_data("folder", dir.to_str().unwrap());
        assert_eq!(s.zone_count(), 3);
        s.note_on(60, 0.2);
        let soft = crossings(&render(&mut s, 4_800).0[480..]) as f32 / 0.09;
        s.all_notes_off();
        s.note_on(60, 1.0);
        let loud = crossings(&render(&mut s, 4_800).0[480..]) as f32 / 0.09;
        assert!(
            (soft - 261.6).abs() < 15.0 && (loud - 523.3).abs() < 15.0,
            "{soft} {loud}"
        );
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn mip_maps_keep_high_notes_from_aliasing() {
        // A bright saw three octaves up: read straight, its harmonics fold back below the
        // 2093 Hz fundamental. Measured under 1.5 kHz with a steep-ish low-pass.
        let p = std::env::temp_dir().join(format!("msamp-saw-{}.wav", std::process::id()));
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 48_000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut w = hound::WavWriter::create(&p, spec).unwrap();
        for i in 0..48_000 {
            // A band-limited saw: harmonics up to 20 kHz.
            let ph = i as f32 * 261.6 / 48_000.0 * std::f32::consts::TAU;
            let x: f32 = (1..77).map(|h| (ph * h as f32).sin() / h as f32).sum();
            w.write_sample((x * 8_000.0) as i16).unwrap();
        }
        w.finalize().unwrap();
        let region = format!("sample={} pitch_keycenter=60", p.display());
        let low = |mips: bool| {
            let mut s = with(&[("a", region.as_str())]);
            if !mips {
                s.zones[0].mips.clear();
            }
            s.note_on(96, 1.0);
            let (l, _) = render(&mut s, 9_600);
            // Power below 1.5 kHz in a Hann-windowed DFT of 4096 frames.
            let x = &l[800..800 + 4_096];
            let n = x.len() as f32;
            (1..128)
                .map(|bin| {
                    let (mut re, mut im) = (0.0f32, 0.0f32);
                    for (i, v) in x.iter().enumerate() {
                        let w = 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / n).cos();
                        let ph = std::f32::consts::TAU * bin as f32 * i as f32 / n;
                        re += v * w * ph.cos();
                        im -= v * w * ph.sin();
                    }
                    re * re + im * im
                })
                .sum::<f32>()
        };
        let s = with(&[("a", region.as_str())]);
        assert!(s.zones[0].mips.len() >= 3);
        let (with_mips, without) = (low(true), low(false));
        assert!(with_mips < without * 0.1, "{with_mips} vs {without}");
        std::fs::remove_file(p).ok();
    }

    #[test]
    fn stays_finite_under_load_and_with_retro() {
        let mut s = with(&[(
            "a",
            "sample=*saw fil_type=lpf_2p cutoff=2000 resonance=20 fileg_depth=4800 \
             fileg_decay=0.2 amplfo_freq=6 amplfo_depth=3 pitchlfo_freq=5 pitchlfo_depth=50",
        )]);
        s.set_param("retro", 1.0);
        s.mod_wheel(1.0);
        s.pitch_bend(1.0);
        for n in 0..80 {
            s.note_on(20 + n, 1.0);
        }
        let (l, r) = render(&mut s, 9_600);
        assert!(l.iter().chain(&r).all(|x| x.is_finite() && x.abs() < 64.0));
        assert!(rms(&l) > 0.01);
    }
}
