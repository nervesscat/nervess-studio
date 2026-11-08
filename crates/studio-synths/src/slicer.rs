//! Slicer: one loop chopped into slices, slice k on MIDI note `base_note + k`, like chopping a
//! break on an MPC or in ReCycle.
//!
//! The loop comes from the device's data `sample` (a WAV path or `factory:<name>`); with none,
//! a built-in one-bar drum loop made from the factory hits plays. It is cut either at its
//! transients ([`detect_onsets`]: an energy-flux onset detector, thinned by `sensitivity` and a
//! minimum slice length), on a grid ([`grid_slices`]: 4..64 equal slices, or one per beat from
//! `bpm` or a bar count), or at the exact frames listed in data `slices` (space separated),
//! which win over both, so an agent or the UI can set every cut by hand.
//!
//! Re-slicing is real-time safe: the onset candidates and their strengths are found once, when
//! the sample is set (off the audio thread), and a slicing param change on the audio thread
//! only picks among them into storage allocated up front ([`MAX_SLICES`] slices).

use std::sync::Arc;

use studio_device::{db_to_gain, DeviceInfo, DeviceRole, Instrument, ParamInfo, Preset, Unit};
use studio_dsp::Svf;

use crate::factory;
use crate::retro::{self, Retro};
use crate::sampler::{load_source, Interp, SampleBuf, Sampler};

/// The most slices a loop is cut into.
pub const MAX_SLICES: usize = 128;
/// The most onset candidates kept per sample (the strongest).
const MAX_CANDIDATES: usize = 512;
const VOICES: usize = 16;
const CHUNK: usize = 1024;
/// Choke and voice-steal fade, in seconds.
const STEAL_FADE: f32 = 0.004;

static MODES: &[&str] = &["Transient", "Grid", "Manual"];
static GRIDS: &[&str] = &["4", "8", "16", "32", "64", "Beats"];
static PLAYBACK: &[&str] = &["One-shot", "Gate", "Loop"];
static CHOKE: &[&str] = &["Poly", "Mono"];

static PARAMS: [ParamInfo; 19] = [
    ParamInfo::choice("mode", "Mode", MODES, 0).group("Slicing"),
    ParamInfo::new("sensitivity", "Sensitivity", 0.0, 1.0, 0.5, Unit::Normal).group("Slicing"),
    ParamInfo::new("min_len", "Min Length", 10.0, 1_000.0, 60.0, Unit::Ms).group("Slicing"),
    ParamInfo::choice("grid", "Grid", GRIDS, 2).group("Slicing"),
    ParamInfo::new("bpm", "BPM", 40.0, 300.0, 120.0, Unit::Bpm).group("Slicing"),
    ParamInfo::new("bars", "Bars", 0.0, 16.0, 0.0, Unit::Generic).group("Slicing"),
    ParamInfo::new("base_note", "Base Note", 0.0, 127.0, 36.0, Unit::Generic).group("Keys"),
    ParamInfo::choice("playback", "Playback", PLAYBACK, 0).group("Playback"),
    ParamInfo::choice("choke", "Choke", CHOKE, 0).group("Playback"),
    ParamInfo::new("fade", "Fade", 0.0, 50.0, 2.0, Unit::Ms).group("Playback"),
    ParamInfo::new("reverse", "Reverse", 0.0, 1.0, 0.0, Unit::Toggle).group("Playback"),
    ParamInfo::new("tune", "Tune", -24.0, 24.0, 0.0, Unit::Semitones).group("Playback"),
    ParamInfo::new("attack", "Attack", 0.0, 2.0, 0.0, Unit::Seconds).group("Amp"),
    ParamInfo::new("release", "Release", 0.0, 5.0, 0.05, Unit::Seconds).group("Amp"),
    ParamInfo::new("vel_sens", "Velocity", 0.0, 1.0, 0.7, Unit::Normal).group("Amp"),
    ParamInfo::new("cutoff", "Cutoff", 20.0, 20_000.0, 20_000.0, Unit::Hz).group("Filter"),
    ParamInfo::new("res", "Resonance", 0.0, 1.0, 0.0, Unit::Normal).group("Filter"),
    ParamInfo::choice("retro", "Retro", retro::LABELS, 0).group("Character"),
    ParamInfo::new("gain", "Gain", -48.0, 12.0, -6.0, Unit::Db),
];

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "synth.slicer",
    name: "Slicer",
    role: DeviceRole::Instrument,
    category: "Drums",
    description:
        "Loop slicer: data `sample` = a WAV path or factory:<name> (with none, a built-in \
                  one-bar drum loop), chopped into up to 128 slices, slice k on note Base Note + k \
                  (default 36). Mode Transient cuts at the hits (Sensitivity: more or fewer cuts; \
                  Min Length between cuts), Grid in 4..64 equal slices or one per beat (Beats: \
                  from BPM, or Bars = the loop's length in 4/4 bars), Manual only at data \
                  `slices` = space-separated frame positions, which win in any mode. Playback: \
                  one-shot, gate (stops at note off) or loop the slice; Choke Mono: a new slice \
                  cuts the last, like chops on an MPC. Per-slice fades against clicks, tune, \
                  reverse, attack/release, low-pass filter, Retro: SP-1200, MPC60, 8-bit, S950 \
                  or Mirage character.",
    params: &PARAMS,
};

// ---------------------------------------------------------------------------------------------
// Slicing, shared with tools that want the same cut points.

/// The mono mix of `buf` at frame `i`.
fn mono(buf: &SampleBuf, i: usize) -> f32 {
    if buf.right.is_empty() {
        buf.left[i]
    } else {
        0.5 * (buf.left[i] + buf.right[i])
    }
}

/// Every place `buf` might be cut at a transient: (frame, strength 0..1, the strongest is 1),
/// in frame order, at most [`MAX_CANDIDATES`] of them. Strength weighs how sharply the energy
/// rises and how loud the hit is against the loudest part of the loop.
pub fn onset_candidates(buf: &SampleBuf) -> Vec<(usize, f32)> {
    let n = buf.len();
    let hop = ((buf.rate.max(1.0) * 0.003) as usize).max(16);
    let hops = n / hop;
    if hops < 2 {
        return Vec::new();
    }
    // Energy per hop, weighting the first difference so clicks and hats count as well as kicks.
    let mut energy = Vec::with_capacity(hops);
    let mut prev = 0.0f32;
    for h in 0..hops {
        let mut sum = 0.0f32;
        for i in h * hop..(h + 1) * hop {
            let x = mono(buf, i);
            let d = x - prev;
            prev = x;
            sum += x * x + 4.0 * d * d;
        }
        energy.push(sum / hop as f32);
    }
    // Smoothed over a ~30 ms window ending at each hop, so a low kick's cycles do not read as
    // rises and falls of their own.
    const W: usize = 10;
    let mut smooth = Vec::with_capacity(hops);
    let mut acc = 0.0f32;
    for h in 0..hops {
        acc += energy[h];
        if h >= W {
            acc -= energy[h - W];
        }
        smooth.push(acc.max(0.0) / W as f32);
    }
    let peak = smooth.iter().fold(0f32, |m, &e| m.max(e));
    if peak <= 1e-12 {
        return Vec::new();
    }
    let floor = peak * 1e-6;
    let level: Vec<f32> = smooth.iter().map(|&e| (e + floor).ln()).collect();
    let silent = floor.ln();
    let at = |h: isize| if h < 0 { silent } else { level[h as usize] };
    // How far each hop's window rises over the window just before it.
    let flux: Vec<f32> = (0..hops as isize)
        .map(|h| (at(h) - at(h - W as isize)).max(0.0))
        .collect();
    let peak_level = peak.ln();
    let mut out: Vec<(usize, f32)> = Vec::new();
    for h in 0..hops {
        let f = flux[h];
        // A rise of more than ~4 dB, no quieter than 40 dB under the loudest window...
        if f < 1.0 || level[h] < peak_level - 9.2 {
            continue;
        }
        // ... and the biggest rise around it (the earliest of equals).
        let lo = h.saturating_sub(W);
        let hi = (h + W + 1).min(hops);
        if (lo..hi).any(|j| flux[j] > f || (flux[j] == f && j < h)) {
            continue;
        }
        // The exact frame: the first sample in the rising window that stands out above what
        // was sounding before it.
        let w0 = (h + 1).saturating_sub(W) * hop;
        let w1 = ((h + 1) * hop).min(n);
        let top = (w0..w1).fold(0f32, |m, i| m.max(mono(buf, i).abs()));
        let before = (at(h as isize - W as isize).exp() - floor).max(0.0).sqrt();
        let thr = (0.2 * top).max(1.5 * before);
        let frame = (w0..w1).find(|&i| mono(buf, i).abs() >= thr).unwrap_or(w0);
        let loudness = ((level[h] - peak_level) / 9.2 + 1.0).clamp(0.0, 1.0);
        let strength = 0.5 * (f / 8.0).min(1.0) + 0.5 * loudness;
        if out.last().is_some_and(|&(p, _)| frame < p + hop) {
            continue;
        }
        out.push((frame, strength));
    }
    if out.len() > MAX_CANDIDATES {
        out.sort_by(|a, b| b.1.total_cmp(&a.1));
        out.truncate(MAX_CANDIDATES);
        out.sort_by_key(|&(p, _)| p);
    }
    let top = out.iter().fold(0f32, |m, &(_, s)| m.max(s));
    if top > 0.0 {
        for c in &mut out {
            c.1 /= top;
        }
    }
    out
}

/// Picks slice starts from `candidates` (as [`onset_candidates`] gives them) into `out`, which
/// it clears first: always frame 0, then each candidate at least as strong as `sensitivity`
/// asks (0: only the strongest, 1: all of them), at least `min_gap` frames after the last
/// start (of two closer than that, the stronger wins). Never grows `out` past its capacity or
/// [`MAX_SLICES`], so with capacity reserved it does not allocate.
pub fn select_onsets(
    candidates: &[(usize, f32)],
    sensitivity: f32,
    min_gap: usize,
    out: &mut Vec<usize>,
) {
    out.clear();
    let cap = out.capacity().clamp(1, MAX_SLICES);
    out.push(0);
    let s = 1.0 - sensitivity.clamp(0.0, 1.0);
    let thr = (s * s).min(0.999);
    let mut last_strength = f32::INFINITY;
    for &(frame, strength) in candidates {
        if strength < thr || frame == 0 {
            continue;
        }
        let last = *out.last().unwrap_or(&0);
        if frame < last + min_gap {
            if out.len() > 1 && strength > last_strength {
                *out.last_mut().unwrap() = frame;
                last_strength = strength;
            }
            continue;
        }
        if out.len() >= cap {
            break;
        }
        out.push(frame);
        last_strength = strength;
    }
}

/// Slice starts at the transients of `buf`, beginning with 0: see [`onset_candidates`] and
/// [`select_onsets`]. `min_gap_s` is the shortest slice in seconds.
pub fn detect_onsets(buf: &SampleBuf, sensitivity: f32, min_gap_s: f32) -> Vec<usize> {
    let cands = onset_candidates(buf);
    let mut out = Vec::with_capacity(MAX_SLICES);
    let gap = (min_gap_s.max(0.0) * buf.rate) as usize;
    select_onsets(&cands, sensitivity, gap.max(1), &mut out);
    out
}

/// The starts of `n` equal slices of `len` frames (none for an empty sample).
pub fn grid_slices(len: usize, n: usize) -> Vec<usize> {
    let mut out = Vec::with_capacity(n.min(MAX_SLICES));
    grid_into(len, n, &mut out);
    out
}

fn grid_into(len: usize, n: usize, out: &mut Vec<usize>) {
    out.clear();
    if len == 0 {
        return;
    }
    let n = n.clamp(1, out.capacity().clamp(1, MAX_SLICES)).min(len);
    out.extend((0..n).map(|k| k * len / n));
}

/// Slice starts every `step` frames (fractional, so beats do not drift).
fn step_into(len: usize, step: f64, out: &mut Vec<usize>) {
    out.clear();
    if len == 0 {
        return;
    }
    let cap = out.capacity().clamp(1, MAX_SLICES);
    let step = step.max(1.0);
    let mut k = 0usize;
    while out.len() < cap {
        let p = (k as f64 * step).round() as usize;
        if p >= len {
            break;
        }
        out.push(p);
        k += 1;
    }
}

/// Frame positions from data `slices`: numbers separated by spaces or commas, sorted, without
/// repeats, at most [`MAX_SLICES`].
pub fn parse_slices(value: &str) -> Vec<usize> {
    let mut v: Vec<usize> = value
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter_map(|t| t.trim().parse::<f64>().ok())
        .filter(|x| x.is_finite() && *x >= 0.0)
        .map(|x| x.round() as usize)
        .collect();
    v.sort_unstable();
    v.dedup();
    v.truncate(MAX_SLICES);
    v
}

/// The built-in loop: one bar of 4/4 at 120 BPM in eighths from the factory kick, hat and
/// snare (kick, hat, snare, hat, kick, kick, snare, hat).
fn default_loop() -> SampleBuf {
    let kick = factory::get("kick");
    let hat = factory::get("hat_closed");
    let snare = factory::get("snare");
    let rate = kick.as_ref().map_or(48_000.0, |k| k.rate);
    let len = (rate * 2.0) as usize;
    let mut left = vec![0.0f32; len];
    let pattern = [&kick, &hat, &snare, &hat, &kick, &kick, &snare, &hat];
    for (step, hit) in pattern.iter().enumerate() {
        let Some(hit) = hit.as_ref() else { continue };
        let start = step * len / 8;
        let gain = if Arc::ptr_eq(hit, hat.as_ref().unwrap_or(hit)) {
            0.5
        } else {
            0.8
        };
        for (i, x) in hit.left.iter().enumerate() {
            let Some(o) = left.get_mut(start + i) else {
                break;
            };
            *o += x * gain;
        }
    }
    SampleBuf {
        left,
        right: Vec::new(),
        rate,
        file_loop: None,
        file_root: None,
    }
}

// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Transient,
    Grid,
    Manual,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Playback {
    OneShot,
    Gate,
    Loop,
}

#[derive(Clone, Default)]
struct Voice {
    active: bool,
    note: u8,
    held: bool,
    start: usize,
    end: usize,
    /// Frames into the slice (in the sample's frames).
    pos: f64,
    inc: f64,
    reverse: bool,
    gain: f32,
    env: f32,
    attack_step: f32,
    releasing: bool,
    release_step: f32,
    /// Choked or stolen: per-sample fade step, 0 when not fading.
    fade: f32,
    fade_env: f32,
    age: u64,
    filter: bool,
    svf: [Svf; 2],
}

pub struct Slicer {
    sr: f32,
    buf: Arc<SampleBuf>,
    /// Onset candidates of `buf`, found when it was set.
    candidates: Vec<(usize, f32)>,
    /// Cut points from data `slices`.
    manual: Vec<usize>,
    /// The current slice starts; slice k runs to the next start or the sample's end.
    starts: Vec<usize>,
    mode: Mode,
    sensitivity: f32,
    min_len: f32,
    grid: usize,
    bpm: f32,
    bars: f32,
    base_note: u8,
    playback: Playback,
    mono: bool,
    fade: f32,
    reverse: bool,
    tune: f32,
    attack: f32,
    release: f32,
    vel_sens: f32,
    cutoff: f32,
    res: f32,
    gain: f32,
    retro: Retro,
    voices: [Voice; VOICES],
    clock: u64,
    scratch: [Vec<f32>; 2],
}

impl Slicer {
    pub fn new(sample_rate: f32) -> Self {
        let mut s = Self {
            sr: sample_rate,
            buf: Arc::new(SampleBuf::default()),
            candidates: Vec::new(),
            manual: Vec::new(),
            starts: Vec::with_capacity(MAX_SLICES),
            mode: Mode::Transient,
            sensitivity: 0.5,
            min_len: 0.06,
            grid: 2,
            bpm: 120.0,
            bars: 0.0,
            base_note: 36,
            playback: Playback::OneShot,
            mono: false,
            fade: 0.002,
            reverse: false,
            tune: 0.0,
            attack: 0.0,
            release: 0.05,
            vel_sens: 0.7,
            cutoff: 20_000.0,
            res: 0.0,
            gain: db_to_gain(-6.0),
            retro: Retro::new(sample_rate),
            voices: std::array::from_fn(|_| Voice::default()),
            clock: 0,
            scratch: [vec![0.0; CHUNK], vec![0.0; CHUNK]],
        };
        for p in INFO.params {
            s.set_param(p.id, p.default);
        }
        s.set_buffer(Arc::new(default_loop()));
        s
    }

    /// Plays `buf` from now on, finding its onset candidates. Off the audio thread.
    pub fn set_buffer(&mut self, buf: Arc<SampleBuf>) {
        for v in &mut self.voices {
            v.active = false;
        }
        self.candidates = onset_candidates(&buf);
        self.buf = buf;
        self.reslice();
    }

    /// The current slice starts, in the sample's frames.
    pub fn slice_starts(&self) -> &[usize] {
        &self.starts
    }

    /// Recomputes `starts` from the mode and the precomputed candidates. Never allocates.
    fn reslice(&mut self) {
        let len = self.buf.len();
        if !self.manual.is_empty() || self.mode == Mode::Manual {
            self.starts.clear();
            let cap = self.starts.capacity();
            for &p in self.manual.iter().filter(|&&p| p < len) {
                if self.starts.len() >= cap {
                    break;
                }
                self.starts.push(p);
            }
            if self.starts.is_empty() && len > 0 {
                self.starts.push(0);
            }
            return;
        }
        match self.mode {
            Mode::Transient => {
                if len == 0 {
                    self.starts.clear();
                    return;
                }
                let gap = ((self.min_len * self.buf.rate) as usize).max(1);
                select_onsets(&self.candidates, self.sensitivity, gap, &mut self.starts);
            }
            _ => match GRIDS.get(self.grid).and_then(|g| g.parse::<usize>().ok()) {
                Some(n) => grid_into(len, n, &mut self.starts),
                None if self.bars >= 1.0 => {
                    grid_into(len, self.bars.round() as usize * 4, &mut self.starts)
                }
                None => {
                    let step = self.buf.rate as f64 * 60.0 / self.bpm.max(1.0) as f64;
                    step_into(len, step, &mut self.starts)
                }
            },
        }
    }

    /// Slice `k` as frames `[start, end)`.
    fn slice(&self, k: usize) -> Option<(usize, usize)> {
        let start = *self.starts.get(k)?;
        let end = self
            .starts
            .get(k + 1)
            .copied()
            .unwrap_or(self.buf.len())
            .min(self.buf.len());
        (end > start).then_some((start, end))
    }

    fn steal_step(&self) -> f32 {
        1.0 / (STEAL_FADE * self.sr)
    }

    fn render_voices(&mut self, left: &mut [f32], right: &mut [f32]) {
        let n = left.len().min(right.len());
        let interp = if self.retro.mode() == retro::Mode::Off {
            Interp::Cubic
        } else {
            Interp::Drop
        };
        let buf: &SampleBuf = &self.buf;
        let (bl, br) = (&buf.left[..], &buf.right[..]);
        let stereo = !br.is_empty();
        let fade_frames = (self.fade * buf.rate) as f64;
        let looping = self.playback == Playback::Loop;
        for v in self.voices.iter_mut().filter(|v| v.active) {
            let len = (v.end - v.start) as f64;
            // Fades at both ends of the slice, at most a quarter of it each.
            let fade = fade_frames.min(len * 0.25);
            for j in 0..n {
                if v.pos >= len {
                    if looping && !v.releasing {
                        v.pos -= len;
                    } else {
                        v.active = false;
                        break;
                    }
                }
                let at = if v.reverse {
                    v.end as f64 - 1.0 - v.pos
                } else {
                    v.start as f64 + v.pos
                };
                let mut l = Sampler::read(bl, at, false, interp);
                let mut r = if stereo {
                    Sampler::read(br, at, false, interp)
                } else {
                    l
                };
                if v.filter {
                    l = v.svf[0].process(l).low;
                    r = v.svf[1].process(r).low;
                }
                let edge = if fade > 0.0 {
                    (v.pos / fade).min((len - v.pos) / fade).clamp(0.0, 1.0) as f32
                } else {
                    1.0
                };
                if v.releasing {
                    v.env -= v.release_step;
                    if v.env <= 0.0 {
                        v.active = false;
                        break;
                    }
                } else if v.env < 1.0 {
                    v.env = (v.env + v.attack_step).min(1.0);
                }
                let mut g = v.gain * v.env * edge;
                if v.fade > 0.0 {
                    v.fade_env -= v.fade;
                    if v.fade_env <= 0.0 {
                        v.active = false;
                        break;
                    }
                    g *= v.fade_env;
                }
                left[j] += l * g;
                right[j] += r * g;
                v.pos += v.inc;
            }
        }
    }
}

impl Instrument for Slicer {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_param(&mut self, id: &str, value: f32) {
        let choice = |n: usize| (value.round().max(0.0) as usize).min(n - 1);
        match id {
            "mode" => {
                self.mode = [Mode::Transient, Mode::Grid, Mode::Manual][choice(3)];
                self.reslice();
            }
            "sensitivity" => {
                self.sensitivity = value.clamp(0.0, 1.0);
                self.reslice();
            }
            "min_len" => {
                self.min_len = value.clamp(10.0, 1_000.0) / 1_000.0;
                self.reslice();
            }
            "grid" => {
                self.grid = choice(GRIDS.len());
                self.reslice();
            }
            "bpm" => {
                self.bpm = value.clamp(40.0, 300.0);
                self.reslice();
            }
            "bars" => {
                self.bars = value.clamp(0.0, 16.0);
                self.reslice();
            }
            "base_note" => self.base_note = value.round().clamp(0.0, 127.0) as u8,
            "playback" => {
                self.playback = [Playback::OneShot, Playback::Gate, Playback::Loop][choice(3)]
            }
            "choke" => self.mono = choice(2) == 1,
            "fade" => self.fade = value.clamp(0.0, 50.0) / 1_000.0,
            "reverse" => self.reverse = value >= 0.5,
            "tune" => self.tune = value.clamp(-24.0, 24.0),
            "attack" => self.attack = value.clamp(0.0, 2.0),
            "release" => self.release = value.clamp(0.0, 5.0),
            "vel_sens" => self.vel_sens = value.clamp(0.0, 1.0),
            "cutoff" => self.cutoff = value.clamp(20.0, 20_000.0),
            "res" => self.res = value.clamp(0.0, 1.0),
            "gain" => self.gain = db_to_gain(value.clamp(-48.0, 12.0)),
            "retro" => {
                let mode = retro::Mode::from_param(value);
                if mode != self.retro.mode() {
                    self.retro.set_mode(mode);
                    self.retro.reset();
                }
            }
            _ => {}
        }
    }

    fn note_on(&mut self, pitch: u8, velocity: f32) {
        let Some(k) = pitch.checked_sub(self.base_note).map(usize::from) else {
            return;
        };
        let Some((start, end)) = self.slice(k) else {
            return;
        };
        let velocity = velocity.clamp(0.0, 1.0);
        let step = self.steal_step();
        for v in self.voices.iter_mut().filter(|v| v.active && v.fade == 0.0) {
            // Mono: a new slice cuts the last; in either mode a slice retriggers itself.
            if self.mono || v.note == pitch {
                v.fade = step;
                v.fade_env = 1.0;
            }
        }
        let i = self
            .voices
            .iter()
            .position(|v| !v.active)
            .unwrap_or_else(|| (0..VOICES).min_by_key(|&i| self.voices[i].age).unwrap_or(0));
        self.clock += 1;
        let inc = self.buf.rate as f64 / self.sr as f64 * 2f64.powf(self.tune as f64 / 12.0);
        let vel_gain = 1.0 - self.vel_sens + self.vel_sens * velocity * velocity;
        let filter = self.cutoff < 19_999.0;
        let mut svf = [Svf::default(), Svf::default()];
        if filter {
            let cut = self.cutoff * 2f32.powf(velocity - 1.0);
            for f in &mut svf {
                f.set(cut, self.res, self.sr);
            }
        }
        let (env, attack_step) = if self.attack > 0.0 {
            (0.0, 1.0 / (self.attack * self.sr))
        } else {
            (1.0, 0.0)
        };
        self.voices[i] = Voice {
            active: true,
            note: pitch,
            held: true,
            start,
            end,
            pos: 0.0,
            inc,
            reverse: self.reverse,
            gain: vel_gain * self.gain,
            env,
            attack_step,
            releasing: false,
            release_step: 1.0 / (self.release.max(0.002) * self.sr),
            fade: 0.0,
            fade_env: 1.0,
            age: self.clock,
            filter,
            svf,
        };
    }

    /// One-shot slices play to their end; gated and looped ones release.
    fn note_off(&mut self, pitch: u8) {
        let oneshot = self.playback == Playback::OneShot;
        for v in self
            .voices
            .iter_mut()
            .filter(|v| v.active && v.held && v.note == pitch)
        {
            v.held = false;
            if !oneshot {
                v.releasing = true;
            }
        }
    }

    fn all_notes_off(&mut self) {
        let step = self.steal_step();
        for v in self.voices.iter_mut().filter(|v| v.active) {
            v.held = false;
            v.fade = step;
            v.fade_env = v.fade_env.min(1.0);
        }
    }

    fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        let n = left.len().min(right.len());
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

    fn set_data(&mut self, key: &str, value: &str) {
        match key {
            "sample" => {
                let value = value.trim();
                let buf = if value.is_empty() {
                    Arc::new(default_loop())
                } else {
                    match load_source(value) {
                        Ok(b) => b,
                        Err(e) => {
                            eprintln!("synth.slicer: sample: {e}");
                            Arc::new(default_loop())
                        }
                    }
                };
                self.set_buffer(buf);
            }
            "slices" => {
                self.manual = parse_slices(value);
                self.reslice();
            }
            _ => {}
        }
    }
}

static PRESETS: &[Preset] = &[
    Preset {
        name: "Break Chop",
        tags: &["break", "chop", "drums", "hip-hop", "transient"],
        params: &[("mode", 0.0), ("sensitivity", 0.5), ("choke", 1.0)],
    },
    Preset {
        name: "Grid 16 Gated",
        tags: &["grid", "gate", "chop", "loop", "tight"],
        params: &[
            ("mode", 1.0),
            ("grid", 2.0),
            ("playback", 1.0),
            ("release", 0.03),
        ],
    },
    Preset {
        name: "Beat Slices",
        tags: &["grid", "beats", "loop", "house", "chop"],
        params: &[("mode", 1.0), ("grid", 5.0), ("bpm", 120.0), ("choke", 1.0)],
    },
    Preset {
        name: "Stutter Loop",
        tags: &["stutter", "loop", "glitch", "edm", "repeat"],
        params: &[
            ("mode", 1.0),
            ("grid", 3.0),
            ("playback", 2.0),
            ("fade", 4.0),
            ("choke", 1.0),
        ],
    },
    Preset {
        name: "Reverse Chops",
        tags: &["reverse", "chop", "fx", "transition", "transient"],
        params: &[
            ("mode", 0.0),
            ("reverse", 1.0),
            ("fade", 6.0),
            ("attack", 0.02),
        ],
    },
    Preset {
        name: "Dusty MPC Chop",
        tags: &["retro", "mpc60", "lofi", "boom-bap", "chop", "dusty"],
        params: &[
            ("mode", 0.0),
            ("sensitivity", 0.6),
            ("choke", 1.0),
            ("retro", 2.0),
            ("tune", -2.0),
            ("cutoff", 7_000.0),
        ],
    },
    Preset {
        name: "Dark Gated Chops",
        tags: &["dark", "filter", "gate", "chop", "deep"],
        params: &[
            ("mode", 0.0),
            ("playback", 1.0),
            ("release", 0.12),
            ("cutoff", 2_500.0),
            ("res", 0.3),
            ("gain", -3.0),
        ],
    },
    Preset {
        name: "SP Crunch Chop",
        tags: &["retro", "sp-1200", "gritty", "chop", "hip-hop"],
        params: &[
            ("mode", 1.0),
            ("grid", 1.0),
            ("choke", 1.0),
            ("retro", 1.0),
            ("vel_sens", 0.4),
        ],
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    /// Deterministic white noise in -1..1.
    fn noise(seed: &mut u32) -> f32 {
        *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (*seed >> 8) as f32 / (1u32 << 23) as f32 - 1.0
    }

    /// A 1 s loop of decaying noise bursts at `hits` (frame, level), over a faint hiss.
    fn burst_loop(hits: &[(usize, f32)]) -> SampleBuf {
        let mut seed = 1u32;
        let mut left: Vec<f32> = (0..48_000).map(|_| noise(&mut seed) * 0.002).collect();
        for &(at, level) in hits {
            for i in 0..4_800usize {
                let Some(o) = left.get_mut(at + i) else { break };
                let env = (-(i as f32) / (0.02 * SR)).exp();
                *o += noise(&mut seed) * level * env;
            }
        }
        SampleBuf {
            left,
            rate: SR,
            ..Default::default()
        }
    }

    /// `n` equal segments, segment k a constant (k + 1) / 10.
    fn steps_loop(n: usize, seg: usize) -> SampleBuf {
        SampleBuf {
            left: (0..n * seg).map(|i| (i / seg + 1) as f32 * 0.1).collect(),
            rate: SR,
            ..Default::default()
        }
    }

    fn render(s: &mut Slicer, frames: usize) -> Vec<f32> {
        let (mut l, mut r) = (vec![0.0; frames], vec![0.0; frames]);
        for (a, b) in l.chunks_mut(256).zip(r.chunks_mut(256)) {
            s.render(a, b);
        }
        l
    }

    fn plain(buf: SampleBuf) -> Slicer {
        let mut s = Slicer::new(SR);
        for (id, v) in [("vel_sens", 0.0), ("gain", 0.0), ("fade", 0.0)] {
            s.set_param(id, v);
        }
        s.set_buffer(Arc::new(buf));
        s
    }

    #[test]
    fn transients_are_found_where_the_hits_are() {
        let hits = [(0, 0.9), (11_000, 0.6), (24_500, 0.8), (36_123, 0.5)];
        let buf = burst_loop(&hits);
        let found = detect_onsets(&buf, 0.6, 0.05);
        assert_eq!(found.len(), hits.len(), "{found:?}");
        for (f, (t, _)) in found.iter().zip(hits) {
            assert!(f.abs_diff(t) <= 144, "found {f}, hit at {t}: {found:?}");
        }
        // No sensitivity keeps only the start; a long minimum length merges hits.
        assert_eq!(detect_onsets(&buf, 0.0, 0.05), vec![0]);
        assert_eq!(detect_onsets(&buf, 0.6, 0.235).len(), 3);
        assert_eq!(detect_onsets(&buf, 0.6, 0.3).len(), 2);
        // Silence has nothing to cut.
        let silent = SampleBuf {
            left: vec![0.0; 4_800],
            rate: SR,
            ..Default::default()
        };
        assert_eq!(detect_onsets(&silent, 1.0, 0.01), vec![0]);
    }

    #[test]
    fn grids_are_equal_and_beats_follow_the_tempo() {
        assert_eq!(grid_slices(48_000, 4), vec![0, 12_000, 24_000, 36_000]);
        assert_eq!(grid_slices(0, 4), Vec::<usize>::new());
        let mut s = plain(steps_loop(4, 24_000));
        s.set_param("mode", 1.0);
        for (g, n) in [(0.0, 4), (1.0, 8), (2.0, 16), (3.0, 32), (4.0, 64)] {
            s.set_param("grid", g);
            assert_eq!(s.slice_starts().len(), n);
            assert_eq!(s.slice_starts()[1], 96_000 / n);
        }
        // Beats at 120 BPM: a slice every 0.5 s of the 2 s loop.
        s.set_param("grid", 5.0);
        assert_eq!(s.slice_starts(), &[0, 24_000, 48_000, 72_000]);
        // Or the loop is one bar: four beats whatever its tempo.
        s.set_param("bpm", 97.0);
        s.set_param("bars", 1.0);
        assert_eq!(s.slice_starts(), &[0, 24_000, 48_000, 72_000]);
    }

    #[test]
    fn manual_slices_win_and_parse_loosely() {
        assert_eq!(parse_slices("300, 100 x 200 100"), vec![100, 200, 300]);
        let mut s = plain(steps_loop(4, 12_000));
        s.set_data("slices", "0 5000 30000 99999999");
        assert_eq!(s.slice_starts(), &[0, 5_000, 30_000]);
        s.set_param("mode", 1.0);
        assert_eq!(s.slice_starts(), &[0, 5_000, 30_000]);
        s.set_data("slices", "");
        assert_eq!(s.slice_starts().len(), 16);
    }

    #[test]
    fn note_base_plus_k_plays_slice_k_and_others_are_silent() {
        let mut s = plain(steps_loop(4, 12_000));
        s.set_param("mode", 1.0);
        s.set_param("grid", 0.0);
        for k in 0..4u8 {
            s.all_notes_off();
            render(&mut s, 1_000);
            s.note_on(36 + k, 1.0);
            let out = render(&mut s, 2_000);
            let want = (k + 1) as f32 * 0.1;
            assert!((out[10] - want).abs() < 1e-4, "slice {k}: {}", out[10]);
            assert!(
                (out[1_999] - want).abs() < 1e-4,
                "slice {k}: {}",
                out[1_999]
            );
        }
        s.all_notes_off();
        render(&mut s, 1_000);
        for note in [35u8, 40, 100] {
            s.note_on(note, 1.0);
        }
        assert!(render(&mut s, 2_000).iter().all(|x| *x == 0.0));
        // A higher base note moves the slices up.
        s.set_param("base_note", 60.0);
        s.note_on(36, 1.0);
        assert!(render(&mut s, 500).iter().all(|x| *x == 0.0));
        s.note_on(61, 1.0);
        assert!((render(&mut s, 500)[100] - 0.2).abs() < 1e-4);
    }

    #[test]
    fn attack_and_release_take_their_time() {
        let mut s = plain(steps_loop(1, 96_000));
        s.set_param("mode", 2.0);
        s.set_param("playback", 1.0);
        s.set_param("attack", 0.1);
        s.set_param("release", 0.3);
        s.note_on(36, 1.0);
        let out = render(&mut s, 24_000);
        // Linear attack: half way at 50 ms, full at 100 ms.
        assert!((out[2_400] - 0.05).abs() < 0.002, "{}", out[2_400]);
        assert!((out[6_000] - 0.1).abs() < 1e-4, "{}", out[6_000]);
        s.note_off(36);
        let out = render(&mut s, 19_200);
        assert!((out[7_200] - 0.05).abs() < 0.002, "{}", out[7_200]);
        assert!(out[14_500..].iter().all(|x| *x == 0.0));
    }

    #[test]
    fn one_shot_plays_on_and_gate_stops_at_note_off() {
        let play = |playback: f32| {
            let mut s = plain(steps_loop(4, 12_000));
            s.set_param("mode", 1.0);
            s.set_param("grid", 0.0);
            s.set_param("playback", playback);
            s.set_param("release", 0.01);
            s.note_on(37, 1.0);
            render(&mut s, 1_000);
            s.note_off(37);
            let after = render(&mut s, 2_000);
            let tail = render(&mut s, 12_000);
            (after[1_999], tail)
        };
        let (one_shot, tail) = play(0.0);
        assert!((one_shot - 0.2).abs() < 1e-4, "{one_shot}");
        // ... until the slice ends.
        assert!(tail[11_000..].iter().all(|x| *x == 0.0));
        let (gate, _) = play(1.0);
        assert_eq!(gate, 0.0);
        // Loop keeps a held slice going past its end.
        let mut s = plain(steps_loop(4, 12_000));
        s.set_param("mode", 1.0);
        s.set_param("grid", 0.0);
        s.set_param("playback", 2.0);
        s.note_on(38, 1.0);
        let out = render(&mut s, 30_000);
        assert!((out[29_000] - 0.3).abs() < 1e-4, "{}", out[29_000]);
    }

    #[test]
    fn mono_choke_cuts_the_last_slice_and_reverse_reads_backwards() {
        let mut s = plain(steps_loop(4, 12_000));
        s.set_param("mode", 1.0);
        s.set_param("grid", 0.0);
        s.set_param("choke", 1.0);
        s.note_on(36, 1.0);
        render(&mut s, 500);
        s.note_on(39, 1.0);
        let out = render(&mut s, 1_000);
        assert!((out[999] - 0.4).abs() < 1e-4, "{}", out[999]);
        // A slice of a ramp, reversed, starts at its end.
        let ramp = SampleBuf {
            left: (0..48_000).map(|i| i as f32 / 48_000.0).collect(),
            rate: SR,
            ..Default::default()
        };
        let mut s = plain(ramp);
        s.set_param("mode", 1.0);
        s.set_param("grid", 0.0);
        s.set_param("reverse", 1.0);
        s.note_on(36, 1.0);
        let out = render(&mut s, 1_000);
        assert!(
            out[1] > 0.24 && out[1] > out[900],
            "{} {}",
            out[1],
            out[900]
        );
    }

    #[test]
    fn the_default_loop_slices_and_everything_stays_finite() {
        let mut s = Slicer::new(SR);
        // The built-in loop's eight hits come out as slices, on its eighths.
        let starts = s.slice_starts();
        assert_eq!(starts.len(), 8, "{starts:?}");
        for (k, p) in starts.iter().enumerate() {
            assert!(p.abs_diff(k * 12_000) <= 48, "{starts:?}");
        }
        for retro in [0.0, 1.0, 3.0, 4.0, 5.0] {
            for preset in PRESETS {
                let mut s = Slicer::new(SR);
                for &(id, v) in preset.params {
                    s.set_param(id, v);
                }
                s.set_param("retro", retro);
                s.set_param("res", 1.0);
                s.set_param("cutoff", 500.0);
                for n in 36..44 {
                    s.note_on(n, 0.9);
                }
                let out = render(&mut s, 24_000);
                let peak = out.iter().fold(0f32, |m, x| m.max(x.abs()));
                assert!(out.iter().all(|x| x.is_finite()), "{}", preset.name);
                assert!(peak > 0.01 && peak < 4.0, "{}: {peak}", preset.name);
            }
        }
        // Re-slicing on the audio thread does not grow the slice storage.
        let cap = s.starts.capacity();
        for v in 0..=10 {
            s.set_param("sensitivity", v as f32 / 10.0);
            s.set_param("min_len", 10.0);
        }
        s.set_param("mode", 1.0);
        s.set_param("grid", 4.0);
        assert_eq!(s.starts.capacity(), cap);
    }
}
