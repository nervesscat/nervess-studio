//! Drum machine: 16 pads on GM drum notes 36..51, each a sample or a synthesised 808/909 voice,
//! with its own tune, decay, filter, pan, level, choke group and velocity response; and a
//! built-in pattern sequencer (eight patterns A..H, chained) that plays while the transport runs.
//!
//! Each pad plays what its `p<n>_source` picks: one of the factory drum samples or one of the
//! `synth.drums` voices (808 or 909 kick, snare, clap, rim, hats, toms, cowbell, crash). Data
//! `pad.<n>` (1..16) = a WAV path or `factory:<name>`, or `kit` = a folder of WAVs (laid out as
//! `synth.drumsampler` does), puts a sample on the pad instead; `pad.<n>` wins over `kit`.
//!
//! The sequencer reads data `pattern.A` .. `pattern.H` (or `pattern.1` .. `pattern.8`) and
//! `chain`, in the text format [`pattern`] documents. Hits land on their exact frame: a block is
//! rendered in pieces between them. Probabilities come from a seeded hash of the step's place in
//! the song, so a render is the same every time. MIDI notes 36..51 play the pads live on top.

pub mod pattern;

use std::sync::Arc;

use studio_device::{db_to_gain, DeviceInfo, DeviceRole, Instrument, ParamInfo, Preset, Unit};
use studio_dsp::Svf;

use crate::drums::{self, Drums};
use crate::factory::{self, Kind};
use crate::sampler::{load_source, Interp, SampleBuf, Sampler};
use pattern::{Pattern, Trigger, MAX_CHAIN, PADS, PATTERNS};

/// The note of pad 1; pad `n` plays on `FIRST_NOTE + n - 1`.
pub const FIRST_NOTE: u8 = 36;
/// Sample voices shared by the pads (a synth pad is its own single voice).
const VOICES: usize = 32;
/// Choke and voice-steal fade, in seconds.
const FADE: f32 = 0.004;
/// Frames rendered between looks at the sequencer; bounds the hits one look can find.
const CHUNK: usize = 64;
const MAX_TRIGGERS: usize = 128;

static CHOKES: &[&str] = &["None", "1", "2", "3", "4", "5", "6", "7", "8"];
static FILTERS: &[&str] = &["Off", "Low-pass", "High-pass", "Band-pass"];
static PATTERN_NAMES: &[&str] = &["A", "B", "C", "D", "E", "F", "G", "H"];

/// Pad sources: the factory drum samples, then the synth voices (808, then 909, in
/// `synth.drums` order).
pub static SOURCES: &[&str] = &[
    "Kick",
    "Snare",
    "Clap",
    "Closed Hat",
    "Open Hat",
    "Low Tom",
    "Mid Tom",
    "High Tom",
    "Rim",
    "Cowbell",
    "Crash",
    "Ride",
    "Shaker",
    "Conga",
    "Zap",
    "808 Boom",
    "808 Kick",
    "808 Snare",
    "808 Clap",
    "808 Rim",
    "808 Closed Hat",
    "808 Open Hat",
    "808 Low Tom",
    "808 Mid Tom",
    "808 High Tom",
    "808 Cowbell",
    "808 Crash",
    "909 Kick",
    "909 Snare",
    "909 Clap",
    "909 Rim",
    "909 Closed Hat",
    "909 Open Hat",
    "909 Low Tom",
    "909 Mid Tom",
    "909 High Tom",
    "909 Cowbell",
    "909 Crash",
];
const SAMPLES: usize = 16;
const SYNTHS: usize = drums::VOICES;
const S808: usize = SAMPLES;
const S909: usize = SAMPLES + SYNTHS;

macro_rules! params {
    ($(($n:literal, $source:expr, $tune:expr, $decay:expr, $pan:expr, $choke:expr)),* ; $($g:expr),* $(,)?) => {
        [
            $(
                ParamInfo::choice(concat!("p", $n, "_source"), "Source", SOURCES, $source)
                    .group(concat!("Pad ", $n)),
                ParamInfo::new(concat!("p", $n, "_tune"), "Tune", -24.0, 24.0, $tune, Unit::Semitones)
                    .group(concat!("Pad ", $n)),
                ParamInfo::new(concat!("p", $n, "_decay"), "Decay", 0.05, 4.0, $decay, Unit::Ratio)
                    .group(concat!("Pad ", $n)),
                ParamInfo::choice(concat!("p", $n, "_filter"), "Filter", FILTERS, 0)
                    .group(concat!("Pad ", $n)),
                ParamInfo::new(concat!("p", $n, "_cutoff"), "Cutoff", 20.0, 20_000.0, 2_000.0, Unit::Hz)
                    .group(concat!("Pad ", $n)),
                ParamInfo::new(concat!("p", $n, "_res"), "Resonance", 0.0, 1.0, 0.2, Unit::Normal)
                    .group(concat!("Pad ", $n)),
                ParamInfo::new(concat!("p", $n, "_pan"), "Pan", -1.0, 1.0, $pan, Unit::Generic)
                    .group(concat!("Pad ", $n)),
                ParamInfo::new(concat!("p", $n, "_level"), "Level", -48.0, 12.0, 0.0, Unit::Db)
                    .group(concat!("Pad ", $n)),
                ParamInfo::choice(concat!("p", $n, "_choke"), "Choke", CHOKES, $choke)
                    .group(concat!("Pad ", $n)),
                ParamInfo::new(concat!("p", $n, "_vel"), "Velocity", 0.0, 1.0, 0.7, Unit::Normal)
                    .group(concat!("Pad ", $n)),
            )*
            $($g),*
        ]
    };
}

const PER_PAD: usize = 10;
const GLOBALS: usize = 5;

/// GM layout: kick 36, rim 37, snare 38, clap 39, hats 42/44/46 in choke group 1, toms
/// 41..50, crash 49, ride 51; 808 voices, a 909 snare on 40 and the factory ride.
static PARAMS: [ParamInfo; PADS * PER_PAD + GLOBALS] = params![
    (1, S808, 0.0, 1.0, 0.0, 0),
    (2, S808 + 3, 0.0, 1.0, -0.2, 0),
    (3, S808 + 1, 0.0, 1.0, 0.0, 0),
    (4, S808 + 2, 0.0, 1.0, 0.05, 0),
    (5, S909 + 1, 0.0, 1.0, -0.05, 0),
    (6, S808 + 6, -3.0, 1.0, -0.35, 0),
    (7, S808 + 4, 0.0, 1.0, 0.3, 1),
    (8, S808 + 6, 0.0, 1.0, -0.25, 0),
    (9, S808 + 4, -1.0, 0.5, 0.3, 1),
    (10, S808 + 7, -2.0, 1.0, -0.05, 0),
    (11, S808 + 5, 0.0, 1.0, 0.3, 1),
    (12, S808 + 7, 1.0, 1.0, 0.05, 0),
    (13, S808 + 8, -1.0, 1.0, 0.2, 0),
    (14, S808 + 10, 0.0, 1.0, -0.3, 0),
    (15, S808 + 8, 2.0, 1.0, 0.35, 0),
    (16, 11, 0.0, 1.0, 0.35, 0);
    ParamInfo::choice("pattern", "Pattern", PATTERN_NAMES, 0).group("Sequencer"),
    ParamInfo::new("seq", "Sequencer", 0.0, 1.0, 1.0, Unit::Toggle).group("Sequencer"),
    ParamInfo::new("seed", "Seed", 0.0, 999.0, 0.0, Unit::Generic).group("Sequencer"),
    ParamInfo::new("tune", "Tune", -24.0, 24.0, 0.0, Unit::Semitones).group("Kit"),
    ParamInfo::new("gain", "Gain", -48.0, 12.0, -6.0, Unit::Db),
];

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "synth.drummachine",
    name: "Drum Machine (sequenced)",
    role: DeviceRole::Instrument,
    category: "Drums",
    description: "16-pad drum machine with a built-in 16-step pattern sequencer that plays \
                  while the transport runs. Pads on GM drum notes 36..51 (kick 36, rim 37, \
                  snare 38, clap 39, hats 42/44/46, toms 41..50, crash 49, ride 51); each plays \
                  a factory sample or an 808/909 synth voice (Source), with Tune, Decay, a \
                  low/high/band-pass Filter, Pan, Level, Choke group and Velocity. Data \
                  `pad.<n>` = a WAV path or factory:<name>, `kit` = a folder of WAVs. Patterns \
                  in data `pattern.A`..`pattern.H`, one line per pad: `<pad>:<steps>` with . \
                  rest, x hit, X accent, f flam, r ratchet, 1-9 = 10..90 % chance, plus settings \
                  `length=1..64 rate=1/8|1/16|1/32 (t = triplet) swing=50..75 accent=0..100 \
                  flam=ms`, lines split by newlines or `;`. Data `chain` = `A A B C` plays \
                  patterns in turn; empty plays the Pattern param's.",
    params: &PARAMS,
};

#[derive(Clone, Copy)]
struct Pad {
    source: usize,
    tune: f32,
    decay: f32,
    filter: u8,
    cutoff: f32,
    res: f32,
    pan: (f32, f32),
    level: f32,
    choke: u8,
    vel_sens: f32,
}

impl Default for Pad {
    fn default() -> Self {
        Self {
            source: 0,
            tune: 0.0,
            decay: 1.0,
            filter: 0,
            cutoff: 2_000.0,
            res: 0.2,
            pan: (
                std::f32::consts::FRAC_1_SQRT_2,
                std::f32::consts::FRAC_1_SQRT_2,
            ),
            level: 1.0,
            choke: 0,
            vel_sens: 0.7,
        }
    }
}

#[derive(Clone, Default)]
struct Filter {
    mode: u8,
    svf: [Svf; 2],
}

impl Filter {
    fn new(pad: &Pad, sr: f32) -> Self {
        let mut f = Self {
            mode: pad.filter,
            svf: [Svf::default(), Svf::default()],
        };
        for s in &mut f.svf {
            s.set(pad.cutoff, pad.res, sr);
        }
        f
    }

    #[inline]
    fn run(&mut self, ch: usize, x: f32) -> f32 {
        match self.mode {
            0 => x,
            1 => self.svf[ch].process(x).low,
            2 => self.svf[ch].process(x).high,
            _ => self.svf[ch].process(x).band,
        }
    }
}

/// A sample playing on a pad.
#[derive(Clone, Default)]
struct Voice {
    active: bool,
    pad: usize,
    pos: f64,
    inc: f64,
    gain: f32,
    /// Per-sample decay multiplier.
    k: f32,
    env: f32,
    /// Fading out (choked or stolen): per-sample fade step, 0 when not fading.
    fade: f32,
    fade_env: f32,
    age: u64,
    filter: Filter,
}

/// A pad's synth voice: one sound of a `synth.drums` engine.
struct SynthVoice {
    engine: Drums,
    sound: usize,
    active: bool,
    gain: f32,
    fade: f32,
    fade_env: f32,
    filter: Filter,
}

pub struct DrumMachine {
    sr: f32,
    pads: [Pad; PADS],
    /// Samples set through data, per pad.
    loaded: [Option<Arc<SampleBuf>>; PADS],
    /// Samples from the `kit` folder, per pad.
    kit: [Option<Arc<SampleBuf>>; PADS],
    /// The factory drums, made up front so picking one never allocates.
    drums: Vec<Arc<SampleBuf>>,
    voices: [Voice; VOICES],
    synths: Vec<SynthVoice>,
    clock: u64,
    tune: f32,
    gain: f32,
    // Sequencer.
    patterns: Box<[Pattern; PATTERNS]>,
    chain: [u8; MAX_CHAIN],
    chain_len: usize,
    current: usize,
    seq_on: bool,
    /// Whether any pattern has a step that may play.
    has_hits: bool,
    seed: u32,
    bpm: f64,
    /// Where the transport is, in beats, at the next frame to render; `None` when stopped.
    beats: Option<f64>,
    found: [Trigger; MAX_TRIGGERS],
}

impl DrumMachine {
    pub fn new(sample_rate: f32) -> Self {
        let mut s = Self {
            sr: sample_rate,
            pads: [Pad::default(); PADS],
            loaded: Default::default(),
            kit: Default::default(),
            drums: factory::all(Kind::Drum),
            voices: std::array::from_fn(|_| Voice::default()),
            synths: (0..PADS)
                .map(|_| SynthVoice {
                    engine: Drums::new(sample_rate),
                    sound: 0,
                    active: false,
                    gain: 0.0,
                    fade: 0.0,
                    fade_env: 1.0,
                    filter: Filter::default(),
                })
                .collect(),
            clock: 0,
            tune: 0.0,
            gain: db_to_gain(-6.0),
            patterns: Box::default(),
            chain: [0; MAX_CHAIN],
            chain_len: 0,
            current: 0,
            seq_on: true,
            has_hits: false,
            seed: 0,
            bpm: 120.0,
            beats: None,
            found: [Trigger::default(); MAX_TRIGGERS],
        };
        for p in INFO.params {
            s.set_param(p.id, p.default);
        }
        s
    }

    /// The sample pad `pad` plays, if it plays one (data first, then the kit, then a factory
    /// source); `None` for a synth voice.
    fn sample_of(&self, pad: usize) -> Option<&SampleBuf> {
        sample_of(&self.loaded, &self.kit, &self.drums, &self.pads[pad], pad)
    }

    fn fade_step(&self) -> f32 {
        1.0 / (FADE * self.sr)
    }

    fn stop_pad(&mut self, pad: usize) {
        for v in self.voices.iter_mut().filter(|v| v.pad == pad) {
            v.active = false;
        }
        self.synths[pad].active = false;
    }

    /// Plays pad `pad` now: `velocity` 0..1, `gain` an extra factor (an accent's).
    fn hit(&mut self, pad: usize, velocity: f32, gain: f32) {
        let velocity = velocity.clamp(0.0, 1.0);
        let p = self.pads[pad];
        let step = self.fade_step();
        if p.choke > 0 {
            for v in self.voices.iter_mut() {
                if v.active && v.fade == 0.0 && self.pads[v.pad].choke == p.choke {
                    v.fade = step;
                    v.fade_env = 1.0;
                }
            }
            for (q, s) in self.synths.iter_mut().enumerate() {
                if q != pad && s.active && s.fade == 0.0 && self.pads[q].choke == p.choke {
                    s.fade = step;
                    s.fade_env = 1.0;
                }
            }
        }
        let vel_gain = 1.0 - p.vel_sens + p.vel_sens * velocity * velocity;
        let gain = vel_gain * p.level * self.gain * gain;
        let semis = p.tune + self.tune;
        let filter = Filter::new(&p, self.sr);
        let Some((rate, len)) = self.sample_of(pad).map(|b| (b.rate, b.len())) else {
            let s = p.source - SAMPLES;
            let (is_909, sound) = (s >= SYNTHS, s % SYNTHS);
            let v = &mut self.synths[pad];
            v.engine.play(sound, is_909, semis, p.decay);
            v.sound = sound;
            v.active = true;
            v.gain = gain;
            v.fade = 0.0;
            v.fade_env = 1.0;
            v.filter = filter;
            return;
        };
        // A free voice, else the oldest (usually the quietest), which simply stops.
        let i = self
            .voices
            .iter()
            .position(|v| !v.active)
            .unwrap_or_else(|| (0..VOICES).min_by_key(|&i| self.voices[i].age).unwrap_or(0));
        self.clock += 1;
        let inc = rate as f64 / self.sr as f64 * 2f64.powf(semis as f64 / 12.0);
        // Below 1 the decay fades the sample out over that share of its length.
        let k = if p.decay >= 0.999 {
            1.0
        } else {
            let frames = (p.decay as f64 * len as f64 / inc).max(1.0) as f32;
            0.001f32.powf(1.0 / frames)
        };
        self.voices[i] = Voice {
            active: true,
            pad,
            pos: 0.0,
            inc,
            gain,
            k,
            env: 1.0,
            fade: 0.0,
            fade_env: 1.0,
            age: self.clock,
            filter,
        };
    }

    fn render_voices(&mut self, left: &mut [f32], right: &mut [f32]) {
        let n = left.len().min(right.len());
        for vi in 0..VOICES {
            if !self.voices[vi].active {
                continue;
            }
            let pi = self.voices[vi].pad;
            let (pl, pr) = self.pads[pi].pan;
            let Some(buf) = sample_of(&self.loaded, &self.kit, &self.drums, &self.pads[pi], pi)
            else {
                self.voices[vi].active = false;
                continue;
            };
            let (bl, br) = (&buf.left[..], &buf.right[..]);
            let stereo = !br.is_empty();
            let len = bl.len() as f64;
            let v = &mut self.voices[vi];
            for j in 0..n {
                let l = Sampler::read(bl, v.pos, false, Interp::Cubic);
                let r = if stereo {
                    Sampler::read(br, v.pos, false, Interp::Cubic)
                } else {
                    l
                };
                let (l, r) = (v.filter.run(0, l), v.filter.run(1, r));
                let mut g = v.gain * v.env;
                if v.fade > 0.0 {
                    g *= v.fade_env;
                    v.fade_env -= v.fade;
                }
                left[j] += l * g * pl;
                right[j] += r * g * pr;
                v.env *= v.k;
                v.pos += v.inc;
                if v.pos >= len || v.env < 1e-4 || (v.fade > 0.0 && v.fade_env <= 0.0) {
                    v.active = false;
                    break;
                }
            }
        }
        for (pi, v) in self.synths.iter_mut().enumerate() {
            if !v.active {
                continue;
            }
            let (pl, pr) = self.pads[pi].pan;
            for j in 0..n {
                let Some(x) = v.engine.voice_sample(v.sound) else {
                    v.active = false;
                    break;
                };
                let (l, r) = (v.filter.run(0, x), v.filter.run(1, x));
                let mut g = v.gain;
                if v.fade > 0.0 {
                    g *= v.fade_env;
                    v.fade_env -= v.fade;
                    if v.fade_env <= 0.0 {
                        v.active = false;
                        break;
                    }
                }
                left[j] += l * g * pl;
                right[j] += r * g * pr;
            }
        }
    }

    /// Renders `n` frames while the transport plays from `beats`, hitting pads on the frames
    /// the sequencer's steps fall on.
    fn render_playing(&mut self, beats: f64, left: &mut [f32], right: &mut [f32]) {
        let n = left.len().min(right.len());
        let bpf = self.bpm / 60.0 / self.sr as f64;
        let half = 0.5 * bpf;
        let mut done = 0;
        while done < n {
            let m = (n - done).min(CHUNK);
            let cur = beats + done as f64 * bpf;
            // Hits whose nearest frame is in this chunk, as the engine schedules notes.
            let mut count = 0;
            let found = &mut self.found;
            pattern::triggers(
                &self.patterns,
                &self.chain[..self.chain_len],
                self.current,
                self.seed,
                self.bpm,
                cur - half,
                cur + m as f64 * bpf - half,
                |t| {
                    if count < MAX_TRIGGERS {
                        found[count] = t;
                        count += 1;
                    }
                },
            );
            self.found[..count].sort_unstable_by(|a, b| a.at.total_cmp(&b.at));
            let mut at = 0;
            for i in 0..count {
                let t = self.found[i];
                let f = (((t.at - cur) / bpf).round().max(0.0) as usize).min(m - 1);
                if f > at {
                    self.render_voices(
                        &mut left[done + at..done + f],
                        &mut right[done + at..done + f],
                    );
                    at = f;
                }
                self.hit(t.pad as usize, t.velocity, t.gain);
            }
            self.render_voices(
                &mut left[done + at..done + m],
                &mut right[done + at..done + m],
            );
            done += m;
        }
    }
}

/// The sample a pad plays (see [`DrumMachine::sample_of`]), by field so a voice can borrow it.
fn sample_of<'a>(
    loaded: &'a [Option<Arc<SampleBuf>>; PADS],
    kit: &'a [Option<Arc<SampleBuf>>; PADS],
    drums: &'a [Arc<SampleBuf>],
    p: &Pad,
    pad: usize,
) -> Option<&'a SampleBuf> {
    match loaded[pad].as_ref().or(kit[pad].as_ref()) {
        Some(b) => Some(b),
        None => (p.source < SAMPLES).then(|| &*drums[p.source.min(drums.len() - 1)]),
    }
}

/// `p<n>_<field>` → (pad index, field).
fn pad_param(id: &str) -> Option<(usize, &str)> {
    let (n, field) = id.strip_prefix('p')?.split_once('_')?;
    let n: usize = n.parse().ok()?;
    (1..=PADS).contains(&n).then_some((n - 1, field))
}

impl Instrument for DrumMachine {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_param(&mut self, id: &str, value: f32) {
        if let Some((i, field)) = pad_param(id) {
            let p = &mut self.pads[i];
            match field {
                "source" => {
                    let s = (value.round().max(0.0) as usize).min(SOURCES.len() - 1);
                    if s != p.source {
                        p.source = s;
                        self.stop_pad(i);
                    }
                }
                "tune" => p.tune = value.clamp(-24.0, 24.0),
                "decay" => p.decay = value.clamp(0.05, 4.0),
                "filter" => p.filter = value.round().clamp(0.0, 3.0) as u8,
                "cutoff" => p.cutoff = value.clamp(20.0, 20_000.0),
                "res" => p.res = value.clamp(0.0, 1.0),
                "pan" => {
                    let a = (value.clamp(-1.0, 1.0) + 1.0) * std::f32::consts::FRAC_PI_4;
                    p.pan = (a.cos(), a.sin());
                }
                "level" => p.level = db_to_gain(value.clamp(-48.0, 12.0)),
                "choke" => p.choke = value.round().clamp(0.0, 8.0) as u8,
                "vel" => p.vel_sens = value.clamp(0.0, 1.0),
                _ => {}
            }
            return;
        }
        match id {
            "pattern" => self.current = value.round().clamp(0.0, (PATTERNS - 1) as f32) as usize,
            "seq" => self.seq_on = value >= 0.5,
            "seed" => self.seed = value.round().clamp(0.0, 999.0) as u32,
            "tune" => self.tune = value.clamp(-24.0, 24.0),
            "gain" => self.gain = db_to_gain(value.clamp(-48.0, 12.0)),
            _ => {}
        }
    }

    fn note_on(&mut self, pitch: u8, velocity: f32) {
        let Some(pad) = pitch.checked_sub(FIRST_NOTE).map(usize::from) else {
            return;
        };
        if pad < PADS {
            self.hit(pad, velocity, 1.0);
        }
    }

    /// Pads are one-shots: a note's end does not stop them.
    fn note_off(&mut self, _pitch: u8) {}

    fn all_notes_off(&mut self) {
        let step = self.fade_step();
        for v in self.voices.iter_mut().filter(|v| v.active) {
            v.fade = step;
            v.fade_env = 1.0;
        }
        for v in self.synths.iter_mut().filter(|v| v.active) {
            v.fade = step;
            v.fade_env = 1.0;
        }
    }

    fn set_tempo(&mut self, bpm: f32) {
        if bpm > 0.0 && bpm.is_finite() {
            self.bpm = bpm as f64;
        }
    }

    fn set_position(&mut self, beats: Option<f64>) {
        self.beats = beats.filter(|b| b.is_finite());
    }

    fn sequences(&self) -> bool {
        self.seq_on && self.has_hits
    }

    fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        let n = left.len().min(right.len());
        match self.beats {
            Some(beats) if self.seq_on => {
                self.render_playing(beats, &mut left[..n], &mut right[..n]);
            }
            _ => self.render_voices(&mut left[..n], &mut right[..n]),
        }
        // The engine may render a block in several calls: carry on from where this one ends.
        if let Some(b) = &mut self.beats {
            *b += n as f64 * self.bpm / 60.0 / self.sr as f64;
        }
    }

    fn presets(&self) -> &'static [Preset] {
        PRESETS
    }

    fn set_data(&mut self, key: &str, value: &str) {
        if key == "kit" {
            for v in &mut self.voices {
                v.active = false;
            }
            self.kit = Default::default();
            if !value.trim().is_empty() {
                match crate::drumsampler::load_kit(value.trim(), INFO.kind) {
                    Ok(kit) => self.kit = kit,
                    Err(e) => eprintln!("{}: kit: {e}", INFO.kind),
                }
            }
            return;
        }
        if key == "chain" {
            self.chain_len = 0;
            match pattern::parse_chain(value) {
                Ok(chain) => {
                    self.chain[..chain.len()].copy_from_slice(&chain);
                    self.chain_len = chain.len();
                }
                Err(e) => eprintln!("{}: chain: {e}", INFO.kind),
            }
            return;
        }
        if let Some(name) = key.strip_prefix("pattern.") {
            let Some(i) = pattern::pattern_index(name) else {
                return;
            };
            self.patterns[i] = match pattern::parse(value) {
                Ok(p) => p,
                Err(e) => {
                    eprintln!("{}: {key}: {e}", INFO.kind);
                    Pattern::default()
                }
            };
            self.has_hits = self.patterns.iter().any(Pattern::has_hits);
            return;
        }
        let Some(n) = key
            .strip_prefix("pad.")
            .and_then(|n| n.parse::<usize>().ok())
        else {
            return;
        };
        if !(1..=PADS).contains(&n) {
            return;
        }
        let i = n - 1;
        self.stop_pad(i);
        self.loaded[i] = None;
        let value = value.trim();
        if value.is_empty() {
            return;
        }
        match load_source(value) {
            Ok(buf) => self.loaded[i] = Some(buf),
            Err(e) => eprintln!("{}: {key}: {e}", INFO.kind),
        }
    }
}

/// Every pad's source set to `$base + <its sound>`: kick, rim, snare, clap, ... in GM order.
macro_rules! kit_sources {
    ($base:expr, $($extra:expr),* $(,)?) => {
        &[
            ("p1_source", ($base) as f32),
            ("p2_source", ($base + 3) as f32),
            ("p3_source", ($base + 1) as f32),
            ("p4_source", ($base + 2) as f32),
            ("p5_source", ($base + 1) as f32),
            ("p6_source", ($base + 6) as f32),
            ("p7_source", ($base + 4) as f32),
            ("p8_source", ($base + 6) as f32),
            ("p9_source", ($base + 4) as f32),
            ("p10_source", ($base + 7) as f32),
            ("p11_source", ($base + 5) as f32),
            ("p12_source", ($base + 7) as f32),
            ("p13_source", ($base + 8) as f32),
            ("p14_source", ($base + 10) as f32),
            ("p15_source", ($base + 8) as f32),
            $($extra),*
        ]
    };
}

static PRESETS: &[Preset] = &[
    Preset {
        name: "808 Machine",
        tags: &["808", "kit", "electro", "hip-hop", "classic", "analog"],
        params: &[],
    },
    Preset {
        name: "909 Machine",
        tags: &["909", "kit", "house", "techno", "punchy", "analog"],
        params: kit_sources!(S909, ("p16_source", 11.0), ("p7_decay", 0.8)),
    },
    Preset {
        name: "Factory Samples",
        tags: &["kit", "samples", "clean", "acoustic-ish"],
        params: &[
            ("p1_source", 0.0),
            ("p2_source", 8.0),
            ("p3_source", 1.0),
            ("p4_source", 2.0),
            ("p5_source", 1.0),
            ("p5_tune", 2.0),
            ("p6_source", 5.0),
            ("p7_source", 3.0),
            ("p8_source", 5.0),
            ("p9_source", 3.0),
            ("p10_source", 6.0),
            ("p11_source", 4.0),
            ("p12_source", 6.0),
            ("p13_source", 7.0),
            ("p14_source", 10.0),
            ("p15_source", 7.0),
            ("p16_source", 11.0),
        ],
    },
    Preset {
        name: "Trap Hybrid",
        tags: &["trap", "808", "boom", "hybrid", "hip-hop", "kit"],
        params: &[
            ("p1_source", 15.0),
            ("p1_level", 2.0),
            ("p3_source", (S909 + 1) as f32),
            ("p4_source", 2.0),
            ("p7_source", (S909 + 4) as f32),
            ("p7_decay", 0.5),
            ("p11_source", (S909 + 5) as f32),
            ("p13_source", 12.0),
        ],
    },
    Preset {
        name: "Minimal Techno",
        tags: &["909", "techno", "minimal", "tight", "kit", "club"],
        params: kit_sources!(
            S909,
            ("p16_source", 11.0),
            ("p1_decay", 0.7),
            ("p3_decay", 0.6),
            ("p7_decay", 0.4),
            ("p7_filter", 2.0),
            ("p7_cutoff", 6_000.0),
            ("p11_decay", 0.6),
            ("p11_filter", 2.0),
            ("p11_cutoff", 5_000.0),
            ("p2_level", -3.0),
        ),
    },
    Preset {
        name: "Boom Bap Samples",
        tags: &["boom-bap", "hip-hop", "samples", "dusty", "kit", "swing"],
        params: &[
            ("p1_source", 0.0),
            ("p1_tune", -3.0),
            ("p1_filter", 1.0),
            ("p1_cutoff", 2_500.0),
            ("p3_source", 1.0),
            ("p3_tune", -3.0),
            ("p3_decay", 0.6),
            ("p4_source", 2.0),
            ("p7_source", 12.0),
            ("p9_source", 3.0),
            ("p11_source", 4.0),
            ("p11_decay", 0.5),
            ("p16_source", 11.0),
            ("p16_level", -4.0),
        ],
    },
    Preset {
        name: "Electro Tight",
        tags: &["808", "electro", "tight", "short", "kit", "80s"],
        params: &[
            ("p1_decay", 0.5),
            ("p3_decay", 0.7),
            ("p4_level", 2.0),
            ("p7_decay", 0.6),
            ("p11_decay", 0.5),
            ("p6_decay", 0.6),
            ("p10_decay", 0.6),
            ("p13_decay", 0.6),
            ("p16_source", (S808 + 9) as f32),
        ],
    },
    Preset {
        name: "Lo-Fi Filtered",
        tags: &["lofi", "dusty", "filtered", "chill", "kit", "warm"],
        params: &[
            ("p1_filter", 1.0),
            ("p1_cutoff", 900.0),
            ("p3_filter", 1.0),
            ("p3_cutoff", 2_500.0),
            ("p4_filter", 1.0),
            ("p4_cutoff", 2_500.0),
            ("p7_filter", 1.0),
            ("p7_cutoff", 5_000.0),
            ("p11_filter", 1.0),
            ("p11_cutoff", 5_000.0),
            ("p3_tune", -2.0),
            ("tune", -1.0),
        ],
    },
];

#[cfg(test)]
mod tests;
