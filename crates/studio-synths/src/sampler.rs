//! Multisample sampler: WAV zones mapped by key and velocity, each with a root key; cubic,
//! linear or drop-sample interpolation; forward, ping-pong or the file's own (`smpl`) loop with
//! a crossfade; reverse and one-shot playback; amp and filter ADSRs; poly, mono and legato with
//! glide.
//!
//! Samples come from the project's `Device::data` (see [`Instrument::set_data`]):
//! - `sample` = a WAV path, played across the whole keyboard from the `root` param;
//! - `zone.<name>` = `"<root> <lo> <hi> [<vel_lo> <vel_hi>] [tune=<st>] [gain=<dB>]
//!   [pan=<-1..1>] <path>"`, one multisample zone (keys and velocities are MIDI 0..127,
//!   inclusive; the options fine-tune, level and place that zone's sample);
//! - `folder` = a directory of WAVs whose names end in a note (`Piano_C4.wav`, `bass-F#2.wav`,
//!   `60.wav`): each file becomes a zone at its note, split half-way to its neighbours.
//!
//! Wherever a path goes, `factory:<name>` names one of the synthesised [`crate::factory`]
//! samples instead (`factory:piano`, `factory:kick`).
//!
//! Zones from `zone.*` and `folder` win over `sample`; with neither, the factory sample picked
//! by the `builtin` param plays, so the instrument (and its presets) sound with no files. The
//! `retro` param gives the output an SP-1200, MPC60, 8-bit, S950 or Mirage sampler's character.

use std::path::Path;
use std::sync::Arc;

use crate::factory::{self, Kind};
use crate::retro::{self, Retro};

use studio_device::{db_to_gain, DeviceInfo, DeviceRole, Instrument, ParamInfo, Preset, Unit};
use studio_dsp::{Adsr, Glide, StealFade, Svf};

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "synth.sampler",
    name: "Sampler",
    role: DeviceRole::Instrument,
    category: "Sampler",
    description: "WAV multisample player: data `sample` = a WAV path (root key from Root), \
                  `zone.<name>` = \"root lo hi [vel_lo vel_hi] [tune=st] [gain=dB] [pan=-1..1] \
                  path\", or `folder` = a directory \
                  of note-named WAVs. Loops (forward, ping-pong, the file's own) with crossfade, \
                  reverse, one-shot, amp and filter envelopes, mono/legato glide. Any path may \
                  be `factory:<name>` (piano, strings, kick, ...); with no sample, the Built-in \
                  factory sample plays. Retro: SP-1200, MPC60, 8-bit, S950 or Mirage character. Overlaps: zones \
                  that cover the same key and velocity layer, take turns (round robin) or \
                  alternate at random. Pitch Env: a decaying pitch offset per note (drum drops, \
                  zaps); Vel > Start: soft notes start later in the sample, skipping the attack.",
    params: &[
        ParamInfo::new("root", "Root Key", 0.0, 127.0, 60.0, Unit::Generic).group("Sample"),
        ParamInfo::new("tune", "Tune", -24.0, 24.0, 0.0, Unit::Semitones).group("Sample"),
        ParamInfo::new("fine", "Fine", -100.0, 100.0, 0.0, Unit::Cents).group("Sample"),
        ParamInfo::new("keytrack", "Key Track", 0.0, 1.0, 1.0, Unit::Toggle).group("Sample"),
        ParamInfo::choice("interp", "Interpolation", &["Cubic", "Linear", "Drop"], 0)
            .group("Sample"),
        ParamInfo::new("start", "Start", 0.0, 1.0, 0.0, Unit::Normal).group("Sample"),
        ParamInfo::new("reverse", "Reverse", 0.0, 1.0, 0.0, Unit::Toggle).group("Sample"),
        ParamInfo::new("one_shot", "One Shot", 0.0, 1.0, 0.0, Unit::Toggle).group("Sample"),
        ParamInfo::choice(
            "loop_mode",
            "Loop",
            &["Off", "Forward", "Ping-pong", "From file"],
            0,
        )
        .group("Loop"),
        ParamInfo::new("loop_start", "Loop Start", 0.0, 1.0, 0.0, Unit::Normal).group("Loop"),
        ParamInfo::new("loop_end", "Loop End", 0.0, 1.0, 1.0, Unit::Normal).group("Loop"),
        ParamInfo::new("crossfade", "Crossfade", 0.0, 0.5, 0.0, Unit::Normal).group("Loop"),
        ParamInfo::new("attack", "Attack", 0.0, 10.0, 0.002, Unit::Seconds).group("Amp"),
        ParamInfo::new("decay", "Decay", 0.001, 20.0, 1.0, Unit::Seconds).group("Amp"),
        ParamInfo::new("sustain", "Sustain", 0.0, 1.0, 1.0, Unit::Normal).group("Amp"),
        ParamInfo::new("release", "Release", 0.001, 20.0, 0.2, Unit::Seconds).group("Amp"),
        ParamInfo::new("vel_sens", "Velocity", 0.0, 1.0, 0.5, Unit::Normal).group("Amp"),
        ParamInfo::choice(
            "filter",
            "Filter",
            &["Off", "Low-pass", "Band-pass", "High-pass"],
            0,
        )
        .group("Filter"),
        ParamInfo::new("cutoff", "Cutoff", 20.0, 20_000.0, 8_000.0, Unit::Hz).group("Filter"),
        ParamInfo::new("resonance", "Resonance", 0.0, 1.0, 0.1, Unit::Normal).group("Filter"),
        ParamInfo::new("env_amt", "Env Amount", -48.0, 48.0, 0.0, Unit::Semitones).group("Filter"),
        ParamInfo::new("key_follow", "Key Follow", 0.0, 1.0, 0.0, Unit::Normal).group("Filter"),
        ParamInfo::new("vel_cutoff", "Velocity", 0.0, 1.0, 0.0, Unit::Normal).group("Filter"),
        ParamInfo::new("f_attack", "Attack", 0.0, 10.0, 0.002, Unit::Seconds).group("Filter Env"),
        ParamInfo::new("f_decay", "Decay", 0.001, 20.0, 0.5, Unit::Seconds).group("Filter Env"),
        ParamInfo::new("f_sustain", "Sustain", 0.0, 1.0, 0.0, Unit::Normal).group("Filter Env"),
        ParamInfo::new("f_release", "Release", 0.001, 20.0, 0.3, Unit::Seconds).group("Filter Env"),
        ParamInfo::choice("voices", "Voices", &["Poly", "Mono", "Legato"], 0).group("Voice"),
        ParamInfo::new("glide", "Glide", 0.0, 2.0, 0.0, Unit::Seconds).group("Voice"),
        ParamInfo::new("pan", "Pan", -1.0, 1.0, 0.0, Unit::Generic).group("Voice"),
        ParamInfo::new("gain", "Gain", -48.0, 12.0, -6.0, Unit::Db),
        ParamInfo::choice("builtin", "Built-in", factory::TONAL_LABELS, 0).group("Sample"),
        ParamInfo::choice("retro", "Retro", retro::LABELS, 0).group("Character"),
        ParamInfo::choice("layers", "Overlaps", &["Layer", "Round robin", "Random"], 0)
            .group("Zones"),
        ParamInfo::new("pitch_env", "Pitch Env", -48.0, 48.0, 0.0, Unit::Semitones)
            .group("Pitch Env"),
        ParamInfo::new("pitch_decay", "Pitch Decay", 0.001, 5.0, 0.1, Unit::Seconds)
            .group("Pitch Env"),
        ParamInfo::new("vel_start", "Vel > Start", 0.0, 1.0, 0.0, Unit::Normal).group("Sample"),
    ],
};

const VOICES: usize = 16;
/// Spare slots where stolen and retriggered voices fade out (see [`StealFade`]).
const TAILS: usize = 2;
/// Pitch and filter modulation are updated every this many samples.
const CONTROL: usize = 32;
/// The largest WAV file accepted.
const MAX_BYTES: u64 = 512 * 1024 * 1024;

// ---------------------------------------------------------------------------------------------
// Sample data, shared with the other sample-based instruments.

/// A decoded sample: float frames at the file's rate, mono or stereo.
#[derive(Debug, Clone, Default)]
pub struct SampleBuf {
    pub left: Vec<f32>,
    /// Empty for mono.
    pub right: Vec<f32>,
    pub rate: f32,
    /// The first loop of the file's `smpl` chunk, as frames `[start, end)`.
    pub file_loop: Option<(usize, usize)>,
    /// The `smpl` chunk's unity note.
    pub file_root: Option<u8>,
}

impl SampleBuf {
    pub fn len(&self) -> usize {
        self.left.len()
    }
}

/// True for the audio files samplers, kits and audio clips read: `.wav` and `.flac`.
pub fn is_audio_file(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("wav") || e.eq_ignore_ascii_case("flac"))
}

/// Reads a FLAC file (any bit depth; channels past the second are dropped).
pub fn load_flac(path: &Path) -> Result<SampleBuf, String> {
    let size = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
    if size > MAX_BYTES {
        return Err(format!(
            "{} is larger than {MAX_BYTES} bytes",
            path.display()
        ));
    }
    let mut r = claxon::FlacReader::open(path).map_err(|e| e.to_string())?;
    let info = r.streaminfo();
    if info.sample_rate == 0 || info.channels == 0 {
        return Err("no audio".into());
    }
    let ch = info.channels as usize;
    let scale = 1.0 / (1u64 << (info.bits_per_sample.clamp(1, 32) - 1)) as f32;
    let frames = info.samples.unwrap_or(0) as usize;
    let mut buf = SampleBuf {
        left: Vec::with_capacity(frames),
        right: Vec::with_capacity(if ch > 1 { frames } else { 0 }),
        rate: info.sample_rate as f32,
        ..Default::default()
    };
    for (i, s) in r.samples().enumerate() {
        let v = s.map_err(|e| e.to_string())? as f32 * scale;
        match i % ch {
            0 => buf.left.push(v),
            1 => buf.right.push(v),
            _ => {}
        }
    }
    if buf.left.is_empty() {
        return Err("no audio".into());
    }
    buf.right.truncate(buf.left.len());
    if ch > 1 && buf.right.len() < buf.left.len() {
        buf.left.truncate(buf.right.len());
    }
    Ok(buf)
}

/// Reads a WAV file (8/16/24/32-bit integer or 32-bit float, any channel count; channels past
/// the second are dropped) and its `smpl` chunk's root key and first loop, if any. A `.flac`
/// file is read by [`load_flac`].
pub fn load_wav(path: &Path) -> Result<SampleBuf, String> {
    if path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("flac"))
    {
        return load_flac(path);
    }
    let size = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
    if size > MAX_BYTES {
        return Err(format!(
            "{} is larger than {MAX_BYTES} bytes",
            path.display()
        ));
    }
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let mut r = hound::WavReader::new(std::io::Cursor::new(&bytes)).map_err(|e| e.to_string())?;
    let spec = r.spec();
    if spec.sample_rate == 0 || spec.channels == 0 {
        return Err("no audio".into());
    }
    let samples: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => r
            .samples::<f32>()
            .collect::<Result<_, _>>()
            .map_err(|e| e.to_string())?,
        hound::SampleFormat::Int => {
            let scale = 1.0 / (1u64 << (spec.bits_per_sample.clamp(1, 32) - 1)) as f32;
            r.samples::<i32>()
                .map(|s| s.map(|s| s as f32 * scale))
                .collect::<Result<_, _>>()
                .map_err(|e| e.to_string())?
        }
    };
    let ch = spec.channels as usize;
    let frames = samples.len() / ch;
    if frames == 0 {
        return Err("no audio".into());
    }
    let mut buf = SampleBuf {
        left: Vec::with_capacity(frames),
        right: Vec::with_capacity(if ch > 1 { frames } else { 0 }),
        rate: spec.sample_rate as f32,
        ..Default::default()
    };
    for f in samples.chunks_exact(ch) {
        buf.left.push(f[0]);
        if ch > 1 {
            buf.right.push(f[1]);
        }
    }
    if let Some((root, lp)) = smpl_chunk(&bytes) {
        buf.file_root = root;
        buf.file_loop = lp.filter(|&(s, e)| s < e && e <= frames);
    }
    Ok(buf)
}

/// The `smpl` chunk's unity note and first loop (`end` made exclusive).
type Smpl = (Option<u8>, Option<(usize, usize)>);

fn smpl_chunk(bytes: &[u8]) -> Option<Smpl> {
    let u32_at = |i: usize| -> Option<u32> {
        Some(u32::from_le_bytes(bytes.get(i..i + 4)?.try_into().ok()?))
    };
    if bytes.get(0..4)? != b"RIFF" || bytes.get(8..12)? != b"WAVE" {
        return None;
    }
    let mut i = 12;
    while i + 8 <= bytes.len() {
        let id = &bytes[i..i + 4];
        let size = u32_at(i + 4)? as usize;
        let body = i + 8;
        if id == b"smpl" && size >= 36 {
            let unity = u32_at(body + 12)?;
            let loops = u32_at(body + 28)?;
            let root = (unity <= 127).then_some(unity as u8);
            let lp = if loops > 0 && size >= 36 + 24 {
                let start = u32_at(body + 36 + 8)? as usize;
                let end = u32_at(body + 36 + 12)? as usize;
                Some((start, end + 1))
            } else {
                None
            };
            return Some((root, lp));
        }
        i = body + size + (size & 1);
    }
    None
}

/// MIDI note at the end of a file name: `C4`, `F#2`, `Db3`, `A-1`, or a plain number 0..127.
pub(crate) fn note_in_name(stem: &str) -> Option<u8> {
    let tokens: Vec<&str> = stem
        .split(['_', ' ', '.'])
        .filter(|t| !t.is_empty())
        .collect();
    for t in tokens.iter().rev() {
        // The last token may hold the note after a dash (`bass-F#2`), but keep `A-1` whole.
        let candidates = [*t, t.rsplit('-').next().unwrap_or(t)];
        for c in candidates {
            if let Some(n) = parse_note(c) {
                return Some(n);
            }
        }
    }
    None
}

fn parse_note(t: &str) -> Option<u8> {
    if let Ok(n) = t.parse::<u8>() {
        return (n <= 127).then_some(n);
    }
    let mut chars = t.chars();
    let pc = match chars.next()?.to_ascii_uppercase() {
        'C' => 0,
        'D' => 2,
        'E' => 4,
        'F' => 5,
        'G' => 7,
        'A' => 9,
        'B' => 11,
        _ => return None,
    };
    let rest: &str = chars.as_str();
    let (acc, rest) = match rest.chars().next() {
        Some('#') | Some('s') => (1, &rest[1..]),
        Some('b') if rest.len() > 1 => (-1, &rest[1..]),
        _ => (0, rest),
    };
    let octave: i32 = rest.parse().ok()?;
    let n = (octave + 1) * 12 + pc + acc;
    (0..=127).contains(&n).then_some(n as u8)
}

/// Loads a sample from a WAV or FLAC path or a `factory:<name>`.
pub fn load_source(value: &str) -> Result<Arc<SampleBuf>, String> {
    match factory::parse(value) {
        Some(name) => factory::get(name).ok_or_else(|| format!("no factory sample {name:?}")),
        None => load_wav(Path::new(value.trim())).map(Arc::new),
    }
}

// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Source {
    Builtin,
    /// From the `sample` key: root key from the `root` param.
    Single,
    /// From `zone.*` or `folder`.
    Multi,
}

struct Zone {
    /// The data key it came from.
    key: String,
    source: Source,
    root: f32,
    lo: u8,
    hi: u8,
    vel_lo: u8,
    vel_hi: u8,
    buf: Arc<SampleBuf>,
    /// Semitones added to this zone's pitch.
    tune: f32,
    gain: f32,
    /// Pan as left/right gains, (1, 1) at the centre.
    pan: (f32, f32),
}

/// A zone's `tune=`, `gain=` and `pan=` options.
#[derive(Debug, Clone, Copy, PartialEq)]
struct ZoneOpts {
    tune: f32,
    gain_db: f32,
    pan: f32,
}

impl Default for ZoneOpts {
    fn default() -> Self {
        Self {
            tune: 0.0,
            gain_db: 0.0,
            pan: 0.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LoopMode {
    Off,
    Forward,
    PingPong,
    File,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Interp {
    Cubic,
    Linear,
    Drop,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum VoiceMode {
    Poly,
    Mono,
    Legato,
}

struct Voice {
    active: bool,
    held: bool,
    note: u8,
    zone: usize,
    velocity: f32,
    age: u64,
    /// Position in frames, counted in playing order (from the end when reversed).
    pos: f64,
    /// +1 or -1 (ping-pong going back).
    dir: f64,
    inc: f64,
    pitch: Glide,
    amp: Adsr,
    fenv: Adsr,
    /// The pitch envelope's level, 1 at note on, decaying to 0.
    penv: f32,
    svf: [Svf; 2],
    tick: usize,
    /// Fading out after being stolen (only in a tail slot).
    fade: StealFade,
}

/// Which tail slot a newly stolen voice takes: a silent one, else the one furthest faded.
fn tail_rank(v: &Voice) -> f32 {
    if v.active {
        v.fade.progress()
    } else {
        2.0
    }
}

impl Voice {
    fn new() -> Self {
        Self {
            active: false,
            held: false,
            note: 0,
            zone: 0,
            velocity: 0.0,
            age: 0,
            pos: 0.0,
            dir: 1.0,
            inc: 1.0,
            pitch: Glide::new(60.0),
            amp: Adsr::default(),
            fenv: Adsr::default(),
            svf: [Svf::default(), Svf::default()],
            tick: 0,
            penv: 0.0,
            fade: StealFade::default(),
        }
    }
}

pub struct Sampler {
    sr: f32,
    zones: Vec<Zone>,
    voices: Vec<Voice>,
    clock: u64,
    /// Held keys, oldest first, for mono/legato last-note priority.
    held: [u8; 16],
    held_len: usize,

    root: f32,
    tune: f32,
    keytrack: bool,
    interp: Interp,
    start: f32,
    reverse: bool,
    one_shot: bool,
    loop_mode: LoopMode,
    loop_start: f32,
    loop_end: f32,
    crossfade: f32,
    amp_adsr: [f32; 4],
    vel_sens: f32,
    filter: usize,
    cutoff: f32,
    resonance: f32,
    env_amt: f32,
    key_follow: f32,
    vel_cutoff: f32,
    f_adsr: [f32; 4],
    mode: VoiceMode,
    glide: f32,
    pan: (f32, f32),
    gain: f32,
    params: [f32; 2],
    /// The tonal factory samples, made up front so picking one never allocates.
    builtins: Vec<Arc<SampleBuf>>,
    retro: Retro,
    /// Voices render here before the retro stage.
    scratch: [Vec<f32>; 2],
    /// How overlapping zones play: 0 layer, 1 round robin, 2 random.
    layers: u8,
    /// Round-robin counter and random state.
    rr: u32,
    rng: u32,
    /// The zone last picked from overlaps, so random never repeats it.
    last_pick: usize,
    pitch_env: f32,
    pitch_decay: f32,
    vel_start: f32,
}

/// The most frames rendered at once through the retro stage.
const CHUNK: usize = 1024;

impl Sampler {
    pub fn new(sample_rate: f32) -> Self {
        let builtins = factory::all(Kind::Tonal);
        let b = builtins[0].clone();
        let mut s = Self {
            sr: sample_rate,
            zones: vec![Zone {
                key: String::new(),
                source: Source::Builtin,
                root: 60.0,
                lo: 0,
                hi: 127,
                vel_lo: 0,
                vel_hi: 127,
                buf: b,
                tune: 0.0,
                gain: 1.0,
                pan: (1.0, 1.0),
            }],
            voices: (0..VOICES + TAILS).map(|_| Voice::new()).collect(),
            clock: 0,
            held: [0; 16],
            held_len: 0,
            root: 60.0,
            tune: 0.0,
            keytrack: true,
            interp: Interp::Cubic,
            start: 0.0,
            reverse: false,
            one_shot: false,
            loop_mode: LoopMode::Off,
            loop_start: 0.0,
            loop_end: 1.0,
            crossfade: 0.0,
            amp_adsr: [0.002, 1.0, 1.0, 0.2],
            vel_sens: 0.5,
            filter: 0,
            cutoff: 8000.0,
            resonance: 0.1,
            env_amt: 0.0,
            key_follow: 0.0,
            vel_cutoff: 0.0,
            f_adsr: [0.002, 0.5, 0.0, 0.3],
            mode: VoiceMode::Poly,
            glide: 0.0,
            pan: (
                std::f32::consts::FRAC_1_SQRT_2,
                std::f32::consts::FRAC_1_SQRT_2,
            ),
            gain: db_to_gain(-6.0),
            params: [0.0, 0.0],
            builtins,
            retro: Retro::new(sample_rate),
            scratch: [vec![0.0; CHUNK], vec![0.0; CHUNK]],
            layers: 0,
            rr: 0,
            rng: 0x6d2b_79f5,
            last_pick: usize::MAX,
            pitch_env: 0.0,
            pitch_decay: 0.1,
            vel_start: 0.0,
        };
        for p in INFO.params {
            s.set_param(p.id, p.default);
        }
        s
    }

    fn update_envs(&mut self) {
        let [a, d, su, r] = self.amp_adsr;
        let [fa, fd, fs, fr] = self.f_adsr;
        let (sr, glide, ctl) = (self.sr, self.glide, self.sr / CONTROL as f32);
        for v in &mut self.voices {
            v.amp.set(a, d, su, r, sr);
            v.fenv.set(fa, fd, fs, fr, sr);
            v.pitch.set_time(glide, ctl);
        }
    }

    /// Loop region `[start, end)` in playing-order frames, or `None` when not looping.
    fn loop_region(&self, buf: &SampleBuf) -> Option<(f64, f64)> {
        let len = buf.len() as f64;
        let (s, e) = match self.loop_mode {
            LoopMode::Off => return None,
            LoopMode::Forward | LoopMode::PingPong => {
                (self.loop_start as f64 * len, self.loop_end as f64 * len)
            }
            LoopMode::File => {
                let (s, e) = buf.file_loop.unwrap_or((0, buf.len()));
                (s as f64, e as f64)
            }
        };
        let (s, e) = if self.reverse {
            (len - e, len - s)
        } else {
            (s, e)
        };
        let e = e.clamp(0.0, len);
        let s = s.clamp(0.0, (e - 16.0).max(0.0));
        (e - s >= 2.0).then_some((s, e))
    }

    fn root_of(&self, zone: &Zone) -> f32 {
        match zone.source {
            Source::Single => self.root,
            _ => zone.root,
        }
    }

    fn kill_all(&mut self) {
        for v in &mut self.voices {
            v.active = false;
            v.held = false;
        }
        self.held_len = 0;
    }

    fn remove_key(&mut self, key: &str) {
        self.zones.retain(|z| z.key != key);
    }

    fn add_zone(
        &mut self,
        key: &str,
        source: Source,
        root: f32,
        keys: (u8, u8),
        vel: (u8, u8),
        buf: Arc<SampleBuf>,
    ) {
        self.zones.push(Zone {
            key: key.to_string(),
            source,
            root,
            lo: keys.0.min(keys.1),
            hi: keys.0.max(keys.1),
            vel_lo: vel.0.min(vel.1),
            vel_hi: vel.0.max(vel.1),
            buf,
            tune: 0.0,
            gain: 1.0,
            pan: (1.0, 1.0),
        });
    }

    fn load_zone_spec(&mut self, key: &str, value: &str) -> Result<(), String> {
        let mut nums = Vec::new();
        let mut rest = value.trim();
        while nums.len() < 5 {
            let (tok, tail) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
            match tok.parse::<u8>() {
                Ok(n) if n <= 127 && !tail.trim().is_empty() => {
                    nums.push(n);
                    rest = tail.trim_start();
                }
                _ => break,
            }
        }
        let (root, keys, vel) = match nums[..] {
            [root, lo, hi] => (root, (lo, hi), (0, 127)),
            [root, lo, hi, vl, vh] => (root, (lo, hi), (vl, vh)),
            _ => {
                return Err(format!(
                    "zone wants \"root lo hi [vel_lo vel_hi] path\": {value}"
                ))
            }
        };
        let mut opts = ZoneOpts::default();
        loop {
            let (tok, tail) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
            let Some((k, v)) = tok.split_once('=') else {
                break;
            };
            let (Ok(v), false) = (v.parse::<f32>(), tail.trim().is_empty()) else {
                break;
            };
            match k {
                "tune" if v.is_finite() => opts.tune = v.clamp(-48.0, 48.0),
                "gain" if v.is_finite() => opts.gain_db = v.clamp(-60.0, 24.0),
                "pan" if v.is_finite() => opts.pan = v.clamp(-1.0, 1.0),
                _ => return Err(format!("unknown zone option {tok:?} in {value}")),
            }
            rest = tail.trim_start();
        }
        let buf = load_source(rest)?;
        self.add_zone(key, Source::Multi, root as f32, keys, vel, buf);
        let z = self.zones.last_mut().expect("just added");
        z.tune = opts.tune;
        z.gain = db_to_gain(opts.gain_db);
        let a = (opts.pan + 1.0) * std::f32::consts::FRAC_PI_4;
        z.pan = (
            a.cos() * std::f32::consts::SQRT_2,
            a.sin() * std::f32::consts::SQRT_2,
        );
        Ok(())
    }

    fn load_folder(&mut self, key: &str, dir: &str) -> Result<(), String> {
        let mut found: Vec<(u8, std::path::PathBuf)> = Vec::new();
        for entry in std::fs::read_dir(dir).map_err(|e| e.to_string())? {
            let path = entry.map_err(|e| e.to_string())?.path();
            let is_wav = is_audio_file(&path);
            let note = path
                .file_stem()
                .and_then(|s| s.to_str())
                .and_then(note_in_name);
            if let (true, Some(n)) = (is_wav, note) {
                found.push((n, path));
            }
        }
        found.sort();
        found.dedup_by_key(|(n, _)| *n);
        if found.is_empty() {
            return Err(format!("no note-named WAV files in {dir}"));
        }
        let mut lo = 0u8;
        for i in 0..found.len() {
            let root = found[i].0;
            let hi = match found.get(i + 1) {
                Some((next, _)) => ((root as u16 + *next as u16) / 2) as u8,
                None => 127,
            };
            let buf = Arc::new(load_wav(&found[i].1)?);
            self.add_zone(key, Source::Multi, root as f32, (lo, hi), (0, 127), buf);
            lo = hi.saturating_add(1);
        }
        Ok(())
    }

    /// Calls `f` with every zone that should sound for this key and velocity.
    fn for_zones(&self, note: u8, vel: u8, mut f: impl FnMut(usize)) {
        let want = if self.zones.iter().any(|z| z.source == Source::Multi) {
            Source::Multi
        } else if self.zones.iter().any(|z| z.source == Source::Single) {
            Source::Single
        } else {
            Source::Builtin
        };
        for (i, z) in self.zones.iter().enumerate() {
            if z.source == want
                && (z.lo..=z.hi).contains(&note)
                && (z.vel_lo..=z.vel_hi).contains(&vel)
            {
                f(i);
            }
        }
    }

    /// The zones a note plays: every match when layering, else one of them in turn or at random.
    fn pick_zones(&mut self, note: u8, vel: u8) -> ([usize; 8], usize) {
        let mut zones = [0usize; 8];
        let mut n = 0;
        self.for_zones(note, vel, |z| {
            if n < zones.len() {
                zones[n] = z;
                n += 1;
            }
        });
        if n > 1 && self.layers > 0 {
            let k = if self.layers == 1 {
                self.rr = self.rr.wrapping_add(1);
                (self.rr as usize - 1) % n
            } else {
                self.rng ^= self.rng << 13;
                self.rng ^= self.rng >> 17;
                self.rng ^= self.rng << 5;
                let mut k = self.rng as usize % n;
                if zones[k] == self.last_pick {
                    k = (k + 1 + (self.rng >> 8) as usize % (n - 1)) % n;
                }
                k
            };
            zones[0] = zones[k];
            n = 1;
        }
        if n > 0 {
            self.last_pick = zones[0];
        }
        (zones, n)
    }

    fn start_voice(&mut self, i: usize, note: u8, zone: usize, velocity: f32) {
        self.clock += 1;
        let len = self.zones[zone].buf.len() as f64;
        // Up to a quarter of the sample later for the softest notes.
        let at = (self.start + self.vel_start * (1.0 - velocity) * 0.25).min(0.99);
        let pos = at as f64 * (len - 1.0).max(0.0);
        let from = if self.voices[i].active {
            self.voices[i].pitch.value()
        } else {
            note as f32
        };
        if self.voices[i].active {
            // Stealing or retriggering a sounding voice: restarting it in place would jump
            // the playback position under a held level. It fades out in a tail slot (a free
            // one, else the one furthest along) and this note starts afresh where it was.
            let t = (VOICES..VOICES + TAILS)
                .max_by(|&a, &b| tail_rank(&self.voices[a]).total_cmp(&tail_rank(&self.voices[b])))
                .unwrap_or(VOICES);
            self.voices.swap(i, t);
            self.voices[t].fade.start(self.sr);
            let v = &mut self.voices[i];
            v.amp.reset();
            v.fenv.reset();
        }
        let v = &mut self.voices[i];
        v.fade.clear();
        v.active = true;
        v.held = true;
        v.note = note;
        v.zone = zone;
        v.velocity = velocity;
        v.age = self.clock;
        v.pos = pos;
        v.dir = 1.0;
        v.tick = 0;
        v.svf[0].reset();
        v.svf[1].reset();
        v.amp.gate_on();
        v.fenv.gate_on();
        v.penv = 1.0;
        if self.mode == VoiceMode::Poly {
            v.pitch.jump(note as f32);
        } else {
            v.pitch.jump(from);
            v.pitch.set_target(note as f32);
        }
    }

    fn free_voice(&self) -> usize {
        self.voices[..VOICES]
            .iter()
            .position(|v| !v.active)
            .unwrap_or_else(|| {
                (0..VOICES)
                    .min_by_key(|&i| (self.voices[i].held, self.voices[i].age))
                    .unwrap_or(0)
            })
    }

    fn mono_note_on(&mut self, note: u8, velocity: f32, legato: bool) {
        let v = &self.voices[0];
        if legato && v.active && v.held {
            self.voices[0].pitch.set_target(note as f32);
            self.voices[0].note = note;
            return;
        }
        let vel = (velocity * 127.0).round() as u8;
        let (zones, n) = self.pick_zones(note, vel);
        if n > 0 {
            self.start_voice(0, note, zones[0], velocity);
        }
    }

    #[inline]
    pub(crate) fn read(buf: &[f32], pos: f64, reverse: bool, interp: Interp) -> f32 {
        let n = buf.len() as isize;
        let tap = |i: isize| -> f32 {
            if i < 0 || i >= n {
                0.0
            } else if reverse {
                buf[(n - 1 - i) as usize]
            } else {
                buf[i as usize]
            }
        };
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

    /// Adds every voice into `left`/`right` (the same length).
    fn render_voices(&mut self, left: &mut [f32], right: &mut [f32]) {
        let n = left.len().min(right.len());
        let filter = self.filter;
        let reverse = self.reverse;
        // The vintage machines played their samples back without interpolation.
        let interp = if self.retro.mode() == retro::Mode::Off {
            self.interp
        } else {
            Interp::Drop
        };
        let gain = self.gain;
        let (pl, pr) = self.pan;
        let penv_k = (-(CONTROL as f32) / (self.pitch_decay * self.sr)).exp();
        for vi in 0..self.voices.len() {
            if !self.voices[vi].active {
                continue;
            }
            let zone = &self.zones[self.voices[vi].zone];
            let root = self.root_of(zone);
            let (ztune, zgain) = (zone.tune, zone.gain);
            let (pl, pr) = (pl * zone.pan.0, pr * zone.pan.1);
            let lp = self.loop_region(&zone.buf);
            let (buf_l, buf_r) = (&zone.buf.left[..], &zone.buf.right[..]);
            let stereo = !buf_r.is_empty();
            let len = buf_l.len() as f64;
            let ratio = zone.buf.rate as f64 / self.sr as f64;
            let ping = self.loop_mode == LoopMode::PingPong;
            let xfade = match lp {
                Some((s, e)) if !ping => (self.crossfade as f64 * (e - s)).min(s),
                _ => 0.0,
            };
            let v = &mut self.voices[vi];
            let vel_gain = 1.0 - self.vel_sens + self.vel_sens * v.velocity * v.velocity;
            let base_cut = self.cutoff
                * 2f32.powf(
                    (v.note as f32 - 60.0) / 12.0 * self.key_follow
                        + v.velocity * self.vel_cutoff * 4.0,
                );
            for j in 0..n {
                if v.tick == 0 {
                    let note = v.pitch.next();
                    let semis = if self.keytrack { note - root } else { 0.0 }
                        + self.tune
                        + ztune
                        + self.pitch_env * v.penv;
                    v.penv *= penv_k;
                    v.inc = ratio * 2f64.powf(semis as f64 / 12.0);
                    if filter > 0 {
                        let env = v.fenv.next();
                        let cut = base_cut * 2f32.powf(env * self.env_amt / 12.0);
                        v.svf[0].set(cut, self.resonance, self.sr);
                        v.svf[1].set(cut, self.resonance, self.sr);
                    }
                }
                v.tick = (v.tick + 1) % CONTROL;

                let mut l = Self::read(buf_l, v.pos, reverse, interp);
                let mut r = if stereo {
                    Self::read(buf_r, v.pos, reverse, interp)
                } else {
                    l
                };
                if xfade > 0.0 {
                    if let Some((s, e)) = lp {
                        let from = e - xfade;
                        if v.pos >= from {
                            let t = ((v.pos - from) / xfade) as f32;
                            let back = v.pos - (e - s);
                            let bl = Self::read(buf_l, back, reverse, interp);
                            let br = if stereo {
                                Self::read(buf_r, back, reverse, interp)
                            } else {
                                bl
                            };
                            l = l * (1.0 - t) + bl * t;
                            r = r * (1.0 - t) + br * t;
                        }
                    }
                }
                if filter > 0 {
                    let (a, b) = (v.svf[0].process(l), v.svf[1].process(r));
                    (l, r) = match filter {
                        1 => (a.low, b.low),
                        2 => (a.band, b.band),
                        _ => (a.high, b.high),
                    };
                }
                let amp = v.amp.next() * v.fade.next() * vel_gain * gain * zgain;
                left[j] += l * amp * pl;
                right[j] += r * amp * pr;

                v.pos += v.inc * v.dir;
                match lp {
                    Some((s, e)) if ping => {
                        if v.dir > 0.0 && v.pos >= e - 1.0 {
                            v.pos = (2.0 * (e - 1.0) - v.pos).max(s);
                            v.dir = -1.0;
                        } else if v.dir < 0.0 && v.pos < s {
                            v.pos = (2.0 * s - v.pos).min(e - 1.0);
                            v.dir = 1.0;
                        }
                    }
                    Some((s, e)) => {
                        if v.pos >= e {
                            v.pos = s + (v.pos - e) % (e - s);
                        }
                    }
                    None => {}
                }
                if v.pos >= len || !v.amp.is_active() || v.fade.is_done() {
                    v.active = false;
                    v.held = false;
                    v.amp.reset();
                    v.fenv.reset();
                    v.fade.clear();
                    break;
                }
            }
        }
    }
}

impl Instrument for Sampler {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_param(&mut self, id: &str, value: f32) {
        match id {
            "root" => self.root = value.round().clamp(0.0, 127.0),
            "tune" => self.params[0] = value,
            "fine" => self.params[1] = value,
            "keytrack" => self.keytrack = value >= 0.5,
            "interp" => {
                self.interp = match value.round() as i32 {
                    1 => Interp::Linear,
                    2 => Interp::Drop,
                    _ => Interp::Cubic,
                }
            }
            "start" => self.start = value.clamp(0.0, 1.0),
            "reverse" => self.reverse = value >= 0.5,
            "one_shot" => self.one_shot = value >= 0.5,
            "loop_mode" => {
                self.loop_mode = match value.round() as i32 {
                    1 => LoopMode::Forward,
                    2 => LoopMode::PingPong,
                    3 => LoopMode::File,
                    _ => LoopMode::Off,
                }
            }
            "loop_start" => self.loop_start = value.clamp(0.0, 1.0),
            "loop_end" => self.loop_end = value.clamp(0.0, 1.0),
            "crossfade" => self.crossfade = value.clamp(0.0, 0.5),
            "attack" => self.amp_adsr[0] = value.max(0.0),
            "decay" => self.amp_adsr[1] = value.max(0.001),
            "sustain" => self.amp_adsr[2] = value.clamp(0.0, 1.0),
            "release" => self.amp_adsr[3] = value.max(0.001),
            "vel_sens" => self.vel_sens = value.clamp(0.0, 1.0),
            "filter" => self.filter = value.round().clamp(0.0, 3.0) as usize,
            "cutoff" => self.cutoff = value.clamp(20.0, 20_000.0),
            "resonance" => self.resonance = value.clamp(0.0, 1.0),
            "env_amt" => self.env_amt = value,
            "key_follow" => self.key_follow = value.clamp(0.0, 1.0),
            "vel_cutoff" => self.vel_cutoff = value.clamp(0.0, 1.0),
            "f_attack" => self.f_adsr[0] = value.max(0.0),
            "f_decay" => self.f_adsr[1] = value.max(0.001),
            "f_sustain" => self.f_adsr[2] = value.clamp(0.0, 1.0),
            "f_release" => self.f_adsr[3] = value.max(0.001),
            "voices" => {
                let mode = match value.round() as i32 {
                    1 => VoiceMode::Mono,
                    2 => VoiceMode::Legato,
                    _ => VoiceMode::Poly,
                };
                if mode != self.mode {
                    self.mode = mode;
                    self.all_notes_off();
                }
            }
            "glide" => self.glide = value.clamp(0.0, 2.0),
            "pan" => {
                let a = (value.clamp(-1.0, 1.0) + 1.0) * std::f32::consts::FRAC_PI_4;
                self.pan = (a.cos(), a.sin());
            }
            "gain" => self.gain = db_to_gain(value),
            "builtin" => {
                let i = (value.round().max(0.0) as usize).min(self.builtins.len() - 1);
                for z in self
                    .zones
                    .iter_mut()
                    .filter(|z| z.source == Source::Builtin)
                {
                    if !Arc::ptr_eq(&z.buf, &self.builtins[i]) {
                        z.buf = self.builtins[i].clone();
                        for v in &mut self.voices {
                            v.active = false;
                        }
                    }
                }
            }
            "pitch_env" => self.pitch_env = value.clamp(-48.0, 48.0),
            "pitch_decay" => self.pitch_decay = value.clamp(0.001, 5.0),
            "vel_start" => self.vel_start = value.clamp(0.0, 1.0),
            "layers" => self.layers = value.round().clamp(0.0, 2.0) as u8,
            "retro" => {
                let mode = retro::Mode::from_param(value);
                if mode != self.retro.mode() {
                    self.retro.set_mode(mode);
                    self.retro.reset();
                }
            }
            _ => return,
        }
        self.tune = self.params[0] + self.params[1] / 100.0;
        self.update_envs();
    }

    fn note_on(&mut self, pitch: u8, velocity: f32) {
        let velocity = velocity.clamp(0.0, 1.0);
        match self.mode {
            VoiceMode::Poly => {
                // Retriggering a held note restarts it rather than stacking copies.
                for v in self
                    .voices
                    .iter_mut()
                    .filter(|v| v.active && v.note == pitch)
                {
                    v.held = false;
                    v.amp.gate_off();
                    v.fenv.gate_off();
                }
                let vel = (velocity * 127.0).round() as u8;
                let (zones, n) = self.pick_zones(pitch, vel);
                for &z in &zones[..n] {
                    let i = self.free_voice();
                    self.start_voice(i, pitch, z, velocity);
                }
            }
            VoiceMode::Mono | VoiceMode::Legato => {
                if let Some(k) = self.held[..self.held_len].iter().position(|&n| n == pitch) {
                    self.held.copy_within(k + 1..self.held_len, k);
                    self.held_len -= 1;
                }
                if self.held_len == self.held.len() {
                    self.held.copy_within(1.., 0);
                    self.held_len -= 1;
                }
                let legato = self.mode == VoiceMode::Legato && self.held_len > 0;
                self.held[self.held_len] = pitch;
                self.held_len += 1;
                self.mono_note_on(pitch, velocity, legato);
            }
        }
    }

    fn note_off(&mut self, pitch: u8) {
        if self.mode != VoiceMode::Poly {
            let Some(k) = self.held[..self.held_len].iter().position(|&n| n == pitch) else {
                return;
            };
            self.held.copy_within(k + 1..self.held_len, k);
            self.held_len -= 1;
            if self.voices[0].note != pitch {
                return;
            }
            if self.held_len > 0 {
                // Back to the last key still held.
                let back = self.held[self.held_len - 1];
                let v = &mut self.voices[0];
                v.note = back;
                v.pitch.set_target(back as f32);
                return;
            }
        }
        let looping = self.loop_mode != LoopMode::Off;
        let one_shot = self.one_shot && !looping;
        for v in self.voices.iter_mut().filter(|v| v.note == pitch && v.held) {
            v.held = false;
            if !one_shot {
                v.amp.gate_off();
                v.fenv.gate_off();
            }
        }
    }

    fn all_notes_off(&mut self) {
        for v in &mut self.voices {
            v.held = false;
            v.amp.gate_off();
            v.fenv.gate_off();
        }
        self.held_len = 0;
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
        let source = if key == "sample" {
            Source::Single
        } else if key == "folder" || key.starts_with("zone.") {
            Source::Multi
        } else {
            return;
        };
        self.kill_all();
        self.remove_key(key);
        let value = value.trim();
        if value.is_empty() {
            return;
        }
        let loaded = match (source, key) {
            (Source::Single, _) => load_source(value).map(|buf| {
                let root = buf.file_root.unwrap_or(60) as f32;
                self.add_zone(key, Source::Single, root, (0, 127), (0, 127), buf);
            }),
            (_, "folder") => self.load_folder(key, value),
            _ => self.load_zone_spec(key, value),
        };
        if let Err(e) = loaded {
            eprintln!("synth.sampler: {key}: {e}");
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
        name: "Velocity Keys",
        tags: &["keys", "piano", "dynamic", "velocity"],
        params: &[
            ("decay", 3.0),
            ("sustain", 0.0),
            ("release", 0.5),
            ("vel_sens", 0.9),
            ("filter", 1.0),
            ("cutoff", 1_500.0),
            ("env_amt", 24.0),
            ("vel_cutoff", 0.7),
            ("key_follow", 0.5),
            ("f_decay", 2.0),
            ("f_sustain", 0.2),
        ],
    },
    Preset {
        name: "Soft Pad Loop",
        tags: &["pad", "loop", "soft", "warm", "ambient"],
        params: &[
            ("loop_mode", 1.0),
            ("loop_start", 0.2),
            ("loop_end", 0.9),
            ("crossfade", 0.3),
            ("attack", 1.2),
            ("release", 2.0),
            ("filter", 1.0),
            ("cutoff", 2_500.0),
            ("resonance", 0.15),
            ("vel_sens", 0.3),
        ],
    },
    Preset {
        name: "Pluck",
        tags: &["pluck", "short", "bright", "percussive"],
        params: &[
            ("loop_mode", 1.0),
            ("decay", 0.35),
            ("sustain", 0.0),
            ("release", 0.15),
            ("filter", 1.0),
            ("cutoff", 600.0),
            ("resonance", 0.35),
            ("env_amt", 36.0),
            ("f_decay", 0.18),
            ("key_follow", 0.6),
        ],
    },
    Preset {
        name: "Lo-fi Drop",
        tags: &["lofi", "crunchy", "retro", "aliased", "dusty"],
        params: &[
            ("interp", 2.0),
            ("filter", 1.0),
            ("cutoff", 4_000.0),
            ("resonance", 0.2),
            ("vel_sens", 0.4),
            ("gain", -8.0),
        ],
    },
    Preset {
        name: "One-shot Hit",
        tags: &["drum", "one-shot", "hit", "fx", "percussion"],
        params: &[
            ("keytrack", 0.0),
            ("one_shot", 1.0),
            ("release", 0.05),
            ("vel_sens", 0.8),
            ("gain", -10.0),
        ],
    },
    Preset {
        name: "Reverse Swell",
        tags: &["reverse", "swell", "fx", "cinematic", "riser"],
        params: &[
            ("reverse", 1.0),
            ("attack", 0.6),
            ("release", 0.4),
            ("filter", 1.0),
            ("cutoff", 900.0),
            ("env_amt", 30.0),
            ("f_attack", 0.8),
            ("f_sustain", 1.0),
        ],
    },
    Preset {
        name: "Ping-pong Texture",
        tags: &["texture", "loop", "ping-pong", "evolving", "ambient"],
        params: &[
            ("loop_mode", 2.0),
            ("loop_start", 0.3),
            ("loop_end", 0.6),
            ("attack", 0.4),
            ("release", 1.5),
            ("filter", 2.0),
            ("cutoff", 1_800.0),
            ("resonance", 0.3),
            ("pan", -0.2),
        ],
    },
    Preset {
        name: "Glide Bass",
        tags: &["bass", "mono", "glide", "sub", "deep"],
        params: &[
            ("voices", 1.0),
            ("glide", 0.08),
            ("loop_mode", 1.0),
            ("tune", -12.0),
            ("decay", 0.6),
            ("sustain", 0.6),
            ("release", 0.08),
            ("filter", 1.0),
            ("cutoff", 350.0),
            ("resonance", 0.3),
            ("env_amt", 24.0),
            ("f_decay", 0.25),
        ],
    },
    Preset {
        name: "Legato Lead",
        tags: &["lead", "legato", "mono", "glide", "expressive"],
        params: &[
            ("voices", 2.0),
            ("glide", 0.12),
            ("loop_mode", 3.0),
            ("attack", 0.02),
            ("release", 0.3),
            ("filter", 1.0),
            ("cutoff", 3_000.0),
            ("resonance", 0.25),
            ("key_follow", 0.5),
        ],
    },
    Preset {
        name: "Telephone",
        tags: &["telephone", "band-pass", "thin", "lofi", "radio"],
        params: &[
            ("filter", 2.0),
            ("cutoff", 1_400.0),
            ("resonance", 0.45),
            ("interp", 1.0),
            ("gain", 0.0),
        ],
    },
    Preset {
        name: "Airy Highs",
        tags: &["air", "high-pass", "thin", "shimmer", "bright"],
        params: &[
            ("filter", 3.0),
            ("cutoff", 1_200.0),
            ("resonance", 0.2),
            ("loop_mode", 1.0),
            ("crossfade", 0.2),
            ("attack", 0.3),
            ("release", 1.2),
            ("tune", 12.0),
        ],
    },
    Preset {
        name: "Sustained Loop",
        tags: &["loop", "sustain", "strings", "organ", "file-loop"],
        params: &[
            ("loop_mode", 3.0),
            ("attack", 0.05),
            ("release", 0.6),
            ("vel_sens", 0.3),
            ("gain", -8.0),
        ],
    },
    Preset {
        name: "Factory Piano",
        tags: &["keys", "piano", "acoustic", "factory", "dynamic"],
        params: &[
            ("builtin", 1.0),
            ("decay", 4.0),
            ("sustain", 0.0),
            ("release", 0.4),
            ("vel_sens", 0.8),
            ("filter", 1.0),
            ("cutoff", 2_500.0),
            ("vel_cutoff", 0.6),
            ("key_follow", 0.5),
        ],
    },
    Preset {
        name: "Factory Strings",
        tags: &["strings", "ensemble", "pad", "factory", "warm"],
        params: &[
            ("builtin", 2.0),
            ("loop_mode", 3.0),
            ("attack", 0.35),
            ("release", 1.0),
            ("filter", 1.0),
            ("cutoff", 5_000.0),
            ("vel_sens", 0.3),
        ],
    },
    Preset {
        name: "Drawbar Organ",
        tags: &["organ", "drawbar", "keys", "factory", "gospel"],
        params: &[
            ("builtin", 3.0),
            ("loop_mode", 3.0),
            ("release", 0.05),
            ("vel_sens", 0.0),
        ],
    },
    Preset {
        name: "Warm Pad",
        tags: &["pad", "warm", "soft", "factory", "ambient"],
        params: &[
            ("builtin", 4.0),
            ("loop_mode", 3.0),
            ("attack", 1.0),
            ("release", 2.0),
            ("filter", 1.0),
            ("cutoff", 2_000.0),
            ("f_attack", 1.5),
            ("f_sustain", 0.6),
            ("env_amt", 12.0),
        ],
    },
    Preset {
        name: "Choir Aah",
        tags: &["choir", "vox", "vocal", "pad", "factory"],
        params: &[
            ("builtin", 5.0),
            ("loop_mode", 3.0),
            ("attack", 0.3),
            ("release", 1.0),
            ("vel_sens", 0.3),
        ],
    },
    Preset {
        name: "Glass Bell",
        tags: &["bell", "fm", "glass", "factory", "bright"],
        params: &[("builtin", 6.0), ("release", 1.5), ("vel_sens", 0.7)],
    },
    Preset {
        name: "Nylon Pluck",
        tags: &["pluck", "guitar", "nylon", "factory", "short"],
        params: &[
            ("builtin", 7.0),
            ("release", 0.4),
            ("vel_sens", 0.7),
            ("filter", 1.0),
            ("cutoff", 4_000.0),
            ("vel_cutoff", 0.5),
        ],
    },
    Preset {
        name: "Sub Bass",
        tags: &["bass", "sub", "mono", "factory", "deep"],
        params: &[
            ("builtin", 8.0),
            ("loop_mode", 3.0),
            ("voices", 2.0),
            ("glide", 0.05),
            ("tune", -24.0),
            ("release", 0.08),
            ("gain", -3.0),
        ],
    },
    Preset {
        name: "Brass Section",
        tags: &["brass", "stab", "horns", "factory", "bright"],
        params: &[
            ("builtin", 9.0),
            ("loop_mode", 3.0),
            ("attack", 0.04),
            ("release", 0.25),
            ("filter", 1.0),
            ("cutoff", 900.0),
            ("env_amt", 30.0),
            ("f_attack", 0.05),
            ("f_decay", 0.4),
            ("f_sustain", 0.5),
            ("vel_cutoff", 0.5),
        ],
    },
    Preset {
        name: "SP-1200 Keys",
        tags: &["retro", "sp-1200", "lofi", "hip-hop", "keys", "gritty"],
        params: &[
            ("builtin", 1.0),
            ("retro", 1.0),
            ("decay", 3.0),
            ("sustain", 0.0),
            ("release", 0.3),
            ("vel_sens", 0.6),
        ],
    },
    Preset {
        name: "MPC60 Strings",
        tags: &["retro", "mpc60", "strings", "boom-bap", "warm"],
        params: &[
            ("builtin", 2.0),
            ("retro", 2.0),
            ("loop_mode", 3.0),
            ("attack", 0.2),
            ("release", 0.8),
            ("filter", 1.0),
            ("cutoff", 6_000.0),
        ],
    },
    Preset {
        name: "Zap Drop",
        tags: &["fx", "zap", "laser", "pitch", "drop"],
        params: &[
            ("builtin", 8.0),
            ("loop_mode", 3.0),
            ("pitch_env", 36.0),
            ("pitch_decay", 0.06),
            ("decay", 0.3),
            ("sustain", 0.0),
            ("release", 0.05),
        ],
    },
    Preset {
        name: "8-bit Choir",
        tags: &["retro", "8-bit", "choir", "80s", "lofi"],
        params: &[
            ("builtin", 5.0),
            ("retro", 3.0),
            ("loop_mode", 3.0),
            ("attack", 0.15),
            ("release", 0.8),
        ],
    },
    Preset {
        name: "S950 Strings",
        tags: &["retro", "s950", "strings", "house", "smooth"],
        params: &[
            ("builtin", 2.0),
            ("retro", 4.0),
            ("loop_mode", 3.0),
            ("attack", 0.25),
            ("release", 1.0),
        ],
    },
    Preset {
        name: "Mirage Keys",
        tags: &["retro", "mirage", "keys", "80s", "grainy"],
        params: &[
            ("builtin", 1.0),
            ("retro", 5.0),
            ("decay", 2.5),
            ("sustain", 0.2),
            ("release", 0.4),
        ],
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("studio-sampler-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join(name)
    }

    /// Writes a 16-bit mono sine WAV.
    fn sine_wav(path: &Path, hz: f32, rate: u32, seconds: f32) {
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: rate,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut w = hound::WavWriter::create(path, spec).unwrap();
        for i in 0..(rate as f32 * seconds) as usize {
            let s = (i as f32 / rate as f32 * hz * std::f32::consts::TAU).sin() * 0.8;
            w.write_sample((s * 32767.0) as i16).unwrap();
        }
        w.finalize().unwrap();
    }

    fn render(s: &mut Sampler, frames: usize) -> (Vec<f32>, Vec<f32>) {
        let (mut l, mut r) = (vec![0.0; frames], vec![0.0; frames]);
        for (a, b) in l.chunks_mut(256).zip(r.chunks_mut(256)) {
            s.render(a, b);
        }
        (l, r)
    }

    fn peak(x: &[f32]) -> f32 {
        x.iter().fold(0f32, |m, s| m.max(s.abs()))
    }

    /// Frequency from upward zero crossings.
    fn hz(x: &[f32], sr: f32) -> f32 {
        let c = x.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
        c as f32 * sr / x.len() as f32
    }

    #[test]
    fn builtin_tone_plays_at_c4_and_releases() {
        let mut s = Sampler::new(48_000.0);
        s.note_on(60, 1.0);
        let (l, _) = render(&mut s, 24_000);
        let f = hz(&l[2_000..], 48_000.0);
        assert!((f - 261.6).abs() < 4.0, "{f}");
        assert!(peak(&l) > 0.1 && peak(&l) < 1.0);
        s.note_off(60);
        render(&mut s, 24_000);
        let (l, _) = render(&mut s, 1_000);
        assert_eq!(peak(&l), 0.0);
    }

    #[test]
    fn a_mono_retrigger_crossfades_instead_of_jumping_back_to_the_start() {
        let mut s = Sampler::new(48_000.0);
        s.set_param("voices", 1.0);
        s.note_on(48, 0.8);
        render(&mut s, 4_800);
        s.note_on(50, 0.8);
        // The old note fades out in a tail slot while the new one starts from silence.
        let tail = (VOICES..VOICES + TAILS)
            .find(|&t| s.voices[t].active && s.voices[t].fade.is_fading())
            .expect("a fading tail");
        assert_eq!((s.voices[tail].note, s.voices[0].note), (48, 50));
        let (l, _) = render(&mut s, 480);
        let step = l
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0, f32::max);
        assert!(step < 0.05, "{step}");
        assert!(!s.voices[tail].active && s.voices[0].active);
    }

    #[test]
    fn wav_sample_follows_root_and_rate() {
        let p = tmp("a440.wav");
        sine_wav(&p, 440.0, 44_100, 1.0);
        let mut s = Sampler::new(48_000.0);
        s.set_data("sample", p.to_str().unwrap());
        s.set_param("root", 69.0);
        s.note_on(69, 1.0);
        let (l, _) = render(&mut s, 24_000);
        assert!((hz(&l, 48_000.0) - 440.0).abs() < 5.0);
        s.note_on(81, 1.0);
        s.note_off(69);
        let (l, _) = render(&mut s, 24_000);
        assert!((hz(&l[12_000..], 48_000.0) - 880.0).abs() < 10.0);
        // Unset: back to the built-in tone.
        s.set_data("sample", "");
        s.note_on(60, 1.0);
        let (l, _) = render(&mut s, 12_000);
        assert!((hz(&l[2_000..], 48_000.0) - 261.6).abs() < 6.0);
    }

    #[test]
    fn zones_pick_by_key_and_velocity_and_folder_maps_names() {
        let (lo, hi) = (tmp("z-low.wav"), tmp("z-high.wav"));
        sine_wav(&lo, 220.0, 48_000, 0.5);
        sine_wav(&hi, 1_760.0, 48_000, 0.5);
        let mut s = Sampler::new(48_000.0);
        s.set_data("zone.low", &format!("57 0 63 {}", lo.display()));
        s.set_data("zone.high", &format!("57 64 127 0 127 {}", hi.display()));
        s.note_on(57, 1.0);
        let (l, _) = render(&mut s, 12_000);
        assert!((hz(&l, 48_000.0) - 220.0).abs() < 5.0);
        s.all_notes_off();
        render(&mut s, 24_000);
        s.note_on(57 + 12, 1.0); // key 69 is in the high zone, two octaves up from its root
        let (l, _) = render(&mut s, 12_000);
        assert!((hz(&l, 48_000.0) - 3_520.0).abs() < 40.0);

        let dir = tmp("folder");
        std::fs::create_dir_all(&dir).unwrap();
        sine_wav(&dir.join("Keys_C3.wav"), 130.81, 48_000, 0.3);
        sine_wav(&dir.join("Keys_C5.wav"), 523.25, 48_000, 0.3);
        std::fs::write(dir.join("notes.txt"), "not audio").unwrap();
        let mut s = Sampler::new(48_000.0);
        s.set_data("folder", dir.to_str().unwrap());
        assert_eq!(
            s.zones.iter().filter(|z| z.source == Source::Multi).count(),
            2
        );
        let z: Vec<(u8, u8, u8)> = s.zones[1..]
            .iter()
            .map(|z| (z.root as u8, z.lo, z.hi))
            .collect();
        assert_eq!(z, vec![(48, 0, 60), (72, 61, 127)]);
    }

    #[test]
    fn note_names() {
        assert_eq!(note_in_name("Piano_C4"), Some(60));
        assert_eq!(note_in_name("bass-F#2"), Some(42));
        assert_eq!(note_in_name("pad Db3"), Some(49));
        assert_eq!(note_in_name("hit_60"), Some(60));
        assert_eq!(note_in_name("low A-1"), Some(9));
        assert_eq!(note_in_name("noise"), None);
    }

    #[test]
    fn loops_sustain_past_the_end_and_smpl_loop_is_read() {
        let p = tmp("short.wav");
        sine_wav(&p, 480.0, 48_000, 0.1);
        let mut s = Sampler::new(48_000.0);
        s.set_data("sample", p.to_str().unwrap());
        s.note_on(60, 1.0);
        let (l, _) = render(&mut s, 9_600);
        assert!(peak(&l[6_000..]) == 0.0, "no loop: ends with the sample");
        for mode in [1.0, 2.0, 3.0] {
            s.set_param("loop_mode", mode);
            s.set_param("crossfade", 0.2);
            s.note_on(60, 1.0);
            let (l, r) = render(&mut s, 24_000);
            assert!(peak(&l[20_000..]) > 0.1, "mode {mode} keeps sounding");
            assert!(peak(&l) < 1.5 && peak(&r) < 1.5);
            s.all_notes_off();
            render(&mut s, 24_000);
        }

        // A `smpl` chunk with unity note 72 and a loop over frames 100..=999.
        let mut bytes = std::fs::read(&p).unwrap();
        let mut chunk = Vec::new();
        for v in [0u32, 0, 20_833, 72, 0, 0, 0, 1, 0, 0, 0, 100, 999, 0, 0] {
            chunk.extend_from_slice(&v.to_le_bytes());
        }
        bytes.extend_from_slice(b"smpl");
        bytes.extend_from_slice(&(chunk.len() as u32).to_le_bytes());
        bytes.extend_from_slice(&chunk);
        let riff = (bytes.len() - 8) as u32;
        bytes[4..8].copy_from_slice(&riff.to_le_bytes());
        let q = tmp("smpl.wav");
        std::fs::write(&q, &bytes).unwrap();
        let b = load_wav(&q).unwrap();
        assert_eq!(b.file_root, Some(72));
        assert_eq!(b.file_loop, Some((100, 1_000)));
    }

    #[test]
    fn reverse_one_shot_filter_and_mono_glide() {
        let mut s = Sampler::new(48_000.0);
        s.set_param("reverse", 1.0);
        s.set_param("one_shot", 1.0);
        s.set_param("filter", 1.0);
        s.set_param("cutoff", 500.0);
        s.note_on(60, 1.0);
        s.note_off(60); // one-shot: keeps playing
        let (l, _) = render(&mut s, 4_800);
        assert!(peak(&l[2_400..]) > 0.05);

        let mut s = Sampler::new(48_000.0);
        s.set_param("voices", 1.0);
        s.set_param("glide", 0.3);
        s.set_param("loop_mode", 1.0);
        s.note_on(48, 1.0);
        render(&mut s, 4_800);
        s.note_on(72, 1.0);
        let (early, _) = render(&mut s, 4_800);
        let (_, _) = render(&mut s, 14_400);
        let (late, _) = render(&mut s, 4_800);
        let (a, b) = (hz(&early, 48_000.0), hz(&late, 48_000.0));
        assert!(a < b * 0.8 && (b - 523.0).abs() < 15.0, "{a} -> {b}");
        // Back to the held note when the top one is let go.
        s.note_off(72);
        render(&mut s, 24_000);
        let (l, _) = render(&mut s, 4_800);
        assert!((hz(&l, 48_000.0) - 130.8).abs() < 6.0);
    }

    #[test]
    fn presets_use_known_params_in_range_and_sound() {
        assert!(PRESETS.len() >= 8);
        for p in PRESETS {
            assert!(!p.tags.is_empty(), "{}", p.name);
            for (id, v) in p.params {
                let info = INFO.params.iter().find(|q| q.id == *id);
                let info = info.unwrap_or_else(|| panic!("{}: unknown {id}", p.name));
                assert!(*v >= info.min && *v <= info.max, "{}: {id} = {v}", p.name);
            }
            let mut s = Sampler::new(48_000.0);
            for (id, v) in p.params {
                s.set_param(id, *v);
            }
            for n in [48, 55, 60, 64] {
                s.note_on(n, 0.8);
            }
            let (l, r) = render(&mut s, 24_000);
            let pk = peak(&l).max(peak(&r));
            assert!(pk > 0.02 && pk < 1.5, "{}: peak {pk}", p.name);
            s.all_notes_off();
            for _ in 0..12 {
                render(&mut s, 24_000);
            }
            let (l, _) = render(&mut s, 1_000);
            assert!(peak(&l) < 1e-3, "{} releases", p.name);
        }
    }

    #[test]
    fn factory_samples_load_by_name_and_by_builtin_param() {
        let mut s = Sampler::new(48_000.0);
        s.set_data("sample", "factory:bell");
        assert_eq!(
            s.zones
                .iter()
                .filter(|z| z.source == Source::Single)
                .count(),
            1
        );
        s.note_on(60, 1.0);
        let (l, _) = render(&mut s, 4_800);
        assert!(peak(&l) > 0.05);
        // An unknown name loads nothing; the built-in plays.
        s.set_data("sample", "factory:nope");
        assert!(s.zones.iter().all(|z| z.source == Source::Builtin));

        // The piano decays, the looped tone does not.
        let tail = |builtin: f32| {
            let mut s = Sampler::new(48_000.0);
            s.set_param("builtin", builtin);
            s.set_param("loop_mode", 3.0);
            s.note_on(60, 1.0);
            let (l, _) = render(&mut s, 48_000);
            peak(&l[43_200..]) / peak(&l[..4_800])
        };
        assert!(tail(0.0) > 0.8, "{}", tail(0.0));
        assert!(tail(1.0) < 0.6, "{}", tail(1.0));
        // Every built-in pick sounds near C4 at its root.
        for i in [0.0, 2.0, 3.0, 4.0, 8.0] {
            let mut s = Sampler::new(48_000.0);
            s.set_param("builtin", i);
            s.set_param("loop_mode", 3.0);
            s.note_on(60, 1.0);
            let (l, _) = render(&mut s, 24_000);
            assert!(peak(&l) > 0.05, "{i}");
        }
    }

    #[test]
    fn zones_take_factory_paths() {
        let mut s = Sampler::new(48_000.0);
        s.set_data("zone.kick", "60 36 36 factory:kick");
        s.set_data("zone.keys", "60 48 96 factory:piano");
        assert_eq!(
            s.zones.iter().filter(|z| z.source == Source::Multi).count(),
            2
        );
        s.note_on(36, 1.0);
        let (l, _) = render(&mut s, 4_800);
        assert!(peak(&l) > 0.05);
    }

    #[test]
    fn retro_sp1200_quantises_the_output_and_mode_off_is_unchanged() {
        let play = |retro: f32| {
            let mut s = Sampler::new(48_000.0);
            s.set_param("retro", retro);
            s.set_param("loop_mode", 3.0);
            s.note_on(60, 0.8);
            render(&mut s, 9_600).0
        };
        let clean = play(0.0);
        let sp = play(1.0);
        assert!(sp
            .iter()
            .all(|x| ((x * 2048.0).round() - x * 2048.0).abs() < 1e-3));
        assert!(sp.iter().all(|x| x.abs() < 1.0));
        let changes = sp.windows(2).filter(|w| w[0] != w[1]).count();
        assert!(changes < 9_600 * 6 / 10, "{changes}");
        assert!(clean.windows(2).filter(|w| w[0] != w[1]).count() > 9_000);
        for mode in [2.0, 3.0] {
            let x = play(mode);
            assert!(peak(&x) > 0.05 && peak(&x) < 1.0, "{mode}");
        }
    }

    #[test]
    fn overlapping_zones_layer_take_turns_or_alternate() {
        let picks = |layers: f32, hits: usize| {
            let mut s = Sampler::new(48_000.0);
            s.set_param("layers", layers);
            s.set_data("zone.a", "60 0 127 factory:kick");
            s.set_data("zone.b", "60 0 127 factory:snare");
            s.set_data("zone.c", "60 0 127 factory:clap");
            let mut out = Vec::new();
            for _ in 0..hits {
                s.note_on(60, 1.0);
                let playing: Vec<String> = s
                    .voices
                    .iter()
                    .filter(|v| v.active && v.held)
                    .map(|v| s.zones[v.zone].key.clone())
                    .collect();
                out.push(playing);
                s.note_off(60);
                render(&mut s, 256);
            }
            out
        };
        assert!(picks(0.0, 1)[0].len() == 3, "layer plays them all");
        let rr: Vec<String> = picks(1.0, 6).into_iter().map(|p| p.join(",")).collect();
        assert_eq!(
            rr,
            ["zone.a", "zone.b", "zone.c", "zone.a", "zone.b", "zone.c"]
        );
        let rnd: Vec<String> = picks(2.0, 30).into_iter().map(|p| p.join(",")).collect();
        assert!(
            rnd.windows(2).all(|w| w[0] != w[1]),
            "never the same twice: {rnd:?}"
        );
        for z in ["zone.a", "zone.b", "zone.c"] {
            assert!(rnd.iter().any(|p| p == z), "{z} never picked");
        }
    }

    #[test]
    fn pitch_env_drops_to_the_note_and_velocity_moves_the_start() {
        let mut s = Sampler::new(48_000.0);
        s.set_param("loop_mode", 3.0);
        s.set_param("pitch_env", 12.0);
        s.set_param("pitch_decay", 0.02);
        s.note_on(60, 1.0);
        let (l, _) = render(&mut s, 24_000);
        let early = hz(&l[0..1_200], 48_000.0);
        let late = hz(&l[12_000..], 48_000.0);
        assert!(early > 330.0, "{early}");
        assert!((late - 261.6).abs() < 5.0, "{late}");

        let start_of = |vel: f32| {
            let mut s = Sampler::new(48_000.0);
            s.set_param("vel_start", 1.0);
            s.note_on(60, vel);
            s.voices.iter().find(|v| v.active).unwrap().pos
        };
        assert_eq!(start_of(1.0), 0.0);
        assert!(start_of(0.2) > 1_000.0);
    }

    #[test]
    fn zone_options_tune_level_and_pan_a_zone() {
        let play = |spec: &str| {
            let mut s = Sampler::new(48_000.0);
            s.set_param("loop_mode", 3.0);
            s.set_data("zone.a", spec);
            assert_eq!(
                s.zones.iter().filter(|z| z.source == Source::Multi).count(),
                1,
                "{spec}"
            );
            s.note_on(60, 1.0);
            render(&mut s, 24_000)
        };
        let (base, _) = play("60 0 127 factory:tone");
        let (up, _) = play("60 0 127 tune=12 factory:tone");
        assert!((hz(&up[2_000..], 48_000.0) / hz(&base[2_000..], 48_000.0) - 2.0).abs() < 0.05);
        let (quiet, _) = play("60 0 127 gain=-6.02 factory:tone");
        assert!((peak(&quiet) / peak(&base) - 0.5).abs() < 0.02);
        let (l, r) = play("60 0 127 0 127 pan=-1 tune=0 factory:tone");
        assert!(peak(&r) < 1e-4 && peak(&l) > peak(&base));
        // Unknown options are an error, and the zone is not added.
        let mut s = Sampler::new(48_000.0);
        s.set_data("zone.a", "60 0 127 detune=3 factory:tone");
        assert!(s.zones.iter().all(|z| z.source == Source::Builtin));
        // Without options a zone loads as before.
        s.set_data("zone.b", "60 0 127 factory:tone");
        assert_eq!(
            s.zones.iter().filter(|z| z.source == Source::Multi).count(),
            1
        );
    }
}
