//! Drum sampler: 16 pads on General MIDI drum notes 36..51, each a one-shot sample with its own
//! tune, decay, pan, level, choke group, low-pass, start and reverse; and an SP-1200 / MPC60 /
//! 8-bit / S950 / Mirage retro mode.
//!
//! Each pad plays the factory drum its `p<n>_sound` param picks, unless the device's data sets
//! `pad.<n>` (1..16) to a WAV path or `factory:<name>`, or `kit` names a folder of WAVs that
//! fills the pads (see [`kit_layout`]); `pad.<n>` wins over `kit`. Pads in the same choke group (1..8) cut
//! each other off, and themselves, like an open and a closed hi-hat.

use std::sync::Arc;

use studio_device::{db_to_gain, DeviceInfo, DeviceRole, Instrument, ParamInfo, Preset, Unit};

use studio_dsp::Svf;

use crate::factory::{self, Kind, DRUM_LABELS};
use crate::retro::{self, Retro};
use crate::sampler::{load_source, Interp, SampleBuf, Sampler};

const PADS: usize = 16;
/// The note of pad 1; pad `n` plays on `FIRST_NOTE + n - 1`.
pub const FIRST_NOTE: u8 = 36;
const VOICES: usize = 32;
/// Choke and voice-steal fade, in seconds.
const FADE: f32 = 0.004;
/// A pitch drop (`p<n>_drop`) falls back to the pad's tune in about this many seconds (-60 dB).
const DROP_SECS: f32 = 0.05;
const CHUNK: usize = 1024;

static CHOKES: &[&str] = &["None", "1", "2", "3", "4", "5", "6", "7", "8"];

macro_rules! params {
    ($(($n:literal, $sound:expr, $tune:expr, $decay:expr, $pan:expr, $choke:expr)),* ; $($g:expr),* $(,)?) => {
        [
            $(
                ParamInfo::choice(concat!("p", $n, "_sound"), "Sound", DRUM_LABELS, $sound)
                    .group(concat!("Pad ", $n)),
                ParamInfo::new(concat!("p", $n, "_tune"), "Tune", -24.0, 24.0, $tune, Unit::Semitones)
                    .group(concat!("Pad ", $n)),
                ParamInfo::new(concat!("p", $n, "_decay"), "Decay", 0.01, 10.0, $decay, Unit::Seconds)
                    .group(concat!("Pad ", $n)),
                ParamInfo::new(concat!("p", $n, "_pan"), "Pan", -1.0, 1.0, $pan, Unit::Generic)
                    .group(concat!("Pad ", $n)),
                ParamInfo::new(concat!("p", $n, "_level"), "Level", -48.0, 12.0, 0.0, Unit::Db)
                    .group(concat!("Pad ", $n)),
                ParamInfo::choice(concat!("p", $n, "_choke"), "Choke", CHOKES, $choke)
                    .group(concat!("Pad ", $n)),
                ParamInfo::new(concat!("p", $n, "_cutoff"), "Cutoff", 20.0, 20_000.0, 20_000.0, Unit::Hz)
                    .group(concat!("Pad ", $n)),
                ParamInfo::new(concat!("p", $n, "_start"), "Start", 0.0, 0.9, 0.0, Unit::Normal)
                    .group(concat!("Pad ", $n)),
                ParamInfo::new(concat!("p", $n, "_reverse"), "Reverse", 0.0, 1.0, 0.0, Unit::Toggle)
                    .group(concat!("Pad ", $n)),
                ParamInfo::new(concat!("p", $n, "_drop"), "Drop", 0.0, 24.0, 0.0, Unit::Semitones)
                    .group(concat!("Pad ", $n)),
            )*
            $($g),*
        ]
    };
}

const PER_PAD: usize = 10;
const GLOBALS: usize = 4;

/// The 16 pads' default sounds follow the General MIDI drum map (kick 36, rim 37, snare 38,
/// clap 39, hats 42/44/46 in one choke group, toms 41..50, crash 49, ride 51).
static PARAMS: [ParamInfo; PADS * PER_PAD + GLOBALS] = params![
    (1, 0, 0.0, 10.0, 0.0, 0),
    (2, 8, 0.0, 10.0, 0.1, 0),
    (3, 1, 0.0, 10.0, 0.0, 0),
    (4, 2, 0.0, 10.0, -0.05, 0),
    (5, 1, 2.0, 10.0, 0.05, 0),
    (6, 5, -2.0, 10.0, -0.3, 0),
    (7, 3, 0.0, 10.0, 0.25, 1),
    (8, 5, 1.0, 10.0, -0.2, 0),
    (9, 3, -1.0, 0.08, 0.25, 1),
    (10, 6, 0.0, 10.0, 0.0, 0),
    (11, 4, 0.0, 10.0, 0.25, 1),
    (12, 6, 2.0, 10.0, 0.1, 0),
    (13, 7, 0.0, 10.0, 0.2, 0),
    (14, 10, 0.0, 10.0, -0.35, 0),
    (15, 7, 2.0, 10.0, 0.3, 0),
    (16, 11, 0.0, 10.0, 0.35, 0);
    ParamInfo::new("tune", "Tune", -24.0, 24.0, 0.0, Unit::Semitones).group("Kit"),
    ParamInfo::new("vel_sens", "Velocity", 0.0, 1.0, 0.7, Unit::Normal).group("Kit"),
    ParamInfo::choice("retro", "Retro", retro::LABELS, 0).group("Character"),
    ParamInfo::new("gain", "Gain", -48.0, 12.0, -6.0, Unit::Db),
];

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "synth.drumsampler",
    name: "Drum Sampler",
    role: DeviceRole::Instrument,
    category: "Drums",
    description: "16-pad drum sampler on GM drum notes 36..51 (pad n = note 35+n: kick 36, rim \
                  37, snare 38, clap 39, toms 41/43/45/47/48/50, hats 42/44/46, crash 49, ride \
                  51). Each pad: factory Sound, Tune, Decay, Pan, Level, Choke group (pads in a \
                  group cut each other), low-pass Cutoff, Start, Reverse and Drop (a pitch that \
                  falls back to Tune, for kick punch). Data `pad.<n>` = a WAV \
                  path or factory:<name> replaces pad n's sound; `kit` = a folder of WAVs fills the \
                  pads by leading number (01..16) or name (kick, snare, clap, hat, open hat, tom, \
                  crash, ride, ...). Retro: SP-1200, MPC60, 8-bit, S950 or Mirage character.",
    params: &PARAMS,
};

#[derive(Clone, Copy)]
struct Pad {
    sound: usize,
    tune: f32,
    decay: f32,
    pan: (f32, f32),
    level: f32,
    choke: u8,
    /// Low-pass cutoff in Hz; at the top of its range the filter is off.
    cutoff: f32,
    start: f32,
    reverse: bool,
    /// Semitones above the tune at the hit, falling to it: a kick's punch.
    drop: f32,
}

impl Default for Pad {
    fn default() -> Self {
        Self {
            sound: 0,
            tune: 0.0,
            decay: 10.0,
            pan: (
                std::f32::consts::FRAC_1_SQRT_2,
                std::f32::consts::FRAC_1_SQRT_2,
            ),
            level: 1.0,
            choke: 0,
            cutoff: 20_000.0,
            start: 0.0,
            reverse: false,
            drop: 0.0,
        }
    }
}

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
    reverse: bool,
    filter: bool,
    svf: [Svf; 2],
    /// The pitch drop still to come: the read speed is `1 + bend` times the tuned speed.
    bend: f32,
    /// Per-sample multiplier that brings `bend` down to 0.
    bend_k: f32,
}

pub struct DrumSampler {
    sr: f32,
    pads: [Pad; PADS],
    /// Samples set through data, per pad.
    loaded: [Option<Arc<SampleBuf>>; PADS],
    /// Samples from the `kit` folder, per pad.
    kit: [Option<Arc<SampleBuf>>; PADS],
    /// The factory drums, made up front so picking one never allocates.
    drums: Vec<Arc<SampleBuf>>,
    voices: [Voice; VOICES],
    clock: u64,
    tune: f32,
    vel_sens: f32,
    gain: f32,
    retro: Retro,
    scratch: [Vec<f32>; 2],
}

impl DrumSampler {
    pub fn new(sample_rate: f32) -> Self {
        let mut s = Self {
            sr: sample_rate,
            pads: [Pad::default(); PADS],
            loaded: Default::default(),
            kit: Default::default(),
            drums: factory::all(Kind::Drum),
            voices: std::array::from_fn(|_| Voice::default()),
            clock: 0,
            tune: 0.0,
            vel_sens: 0.7,
            gain: db_to_gain(-6.0),
            retro: Retro::new(sample_rate),
            scratch: [vec![0.0; CHUNK], vec![0.0; CHUNK]],
        };
        for p in INFO.params {
            s.set_param(p.id, p.default);
        }
        s
    }

    fn buf(&self, pad: usize) -> &SampleBuf {
        match self.loaded[pad].as_ref().or(self.kit[pad].as_ref()) {
            Some(b) => b,
            None => &self.drums[self.pads[pad].sound.min(self.drums.len() - 1)],
        }
    }

    fn decay_coef(&self, secs: f32) -> f32 {
        if secs >= 9.99 {
            1.0
        } else {
            // -60 dB after `secs`.
            0.001f32.powf(1.0 / (secs.max(0.001) * self.sr))
        }
    }

    fn stop_pad(&mut self, pad: usize) {
        for v in self.voices.iter_mut().filter(|v| v.active && v.pad == pad) {
            v.active = false;
        }
    }

    fn fade_step(&self) -> f32 {
        1.0 / (FADE * self.sr)
    }

    fn render_voices(&mut self, left: &mut [f32], right: &mut [f32]) {
        let n = left.len().min(right.len());
        let interp = if self.retro.mode() == retro::Mode::Off {
            Interp::Cubic
        } else {
            Interp::Drop
        };
        for vi in 0..VOICES {
            if !self.voices[vi].active {
                continue;
            }
            let pi = self.voices[vi].pad;
            let pad = self.pads[pi];
            let buf: &SampleBuf = match self.loaded[pi].as_ref().or(self.kit[pi].as_ref()) {
                Some(b) => b,
                None => &self.drums[pad.sound.min(self.drums.len() - 1)],
            };
            let (bl, br) = (&buf.left[..], &buf.right[..]);
            let stereo = !br.is_empty();
            let len = bl.len() as f64;
            let v = &mut self.voices[vi];
            let (pl, pr) = pad.pan;
            for j in 0..n {
                let mut l = Sampler::read(bl, v.pos, v.reverse, interp);
                let mut r = if stereo {
                    Sampler::read(br, v.pos, v.reverse, interp)
                } else {
                    l
                };
                if v.filter {
                    l = v.svf[0].process(l).low;
                    r = v.svf[1].process(r).low;
                }
                let mut g = v.gain * v.env;
                if v.fade > 0.0 {
                    g *= v.fade_env;
                    v.fade_env -= v.fade;
                }
                left[j] += l * g * pl;
                right[j] += r * g * pr;
                v.env *= v.k;
                v.pos += v.inc * (1.0 + v.bend as f64);
                v.bend *= v.bend_k;
                if v.pos >= len || v.env < 1e-4 || (v.fade > 0.0 && v.fade_env <= 0.0) {
                    v.active = false;
                    break;
                }
            }
        }
    }
}

/// Loads a kit folder onto the pads (see [`kit_layout`]). Files that fail to load are reported
/// (as `who`) and leave their pad empty. Off the audio thread: reads files and allocates.
pub(crate) fn load_kit(dir: &str, who: &str) -> Result<[Option<Arc<SampleBuf>>; PADS], String> {
    let mut files: Vec<std::path::PathBuf> = std::fs::read_dir(dir)
        .map_err(|e| format!("{dir}: {e}"))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| crate::sampler::is_audio_file(p))
        .collect();
    files.sort();
    let names: Vec<String> = files
        .iter()
        .map(|p| {
            p.file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default()
        })
        .collect();
    let mut kit: [Option<Arc<SampleBuf>>; PADS] = Default::default();
    for (pad, file) in kit_layout(&names).into_iter().enumerate() {
        if let Some(f) = file {
            match crate::sampler::load_wav(&files[f]) {
                Ok(b) => kit[pad] = Some(Arc::new(b)),
                Err(e) => eprintln!("{who}: {}: {e}", files[f].display()),
            }
        }
    }
    Ok(kit)
}

/// Which file (index into `names`, file stems in name order) each pad plays from a kit folder.
///
/// A leading number 1..16 (`01 Kick`, `3-snare`) places a file on that pad. Otherwise its name
/// does, after the GM drum map: kick/bd 1, rim/stick 2, snare/sd 3 (a second snare 5), clap 4,
/// low/floor tom 6, closed hat/hh/ch 7, pedal hat 9, mid tom 10, open hat/oh 11, high tom 13,
/// crash/cymbal 14, ride 16. Anything else (and a second file for a taken pad) fills the free
/// pads in order, extras first into 5, 8, 12, 15.
pub fn kit_layout(names: &[String]) -> [Option<usize>; PADS] {
    let mut pads: [Option<usize>; PADS] = [None; PADS];
    let mut rest = Vec::new();
    for (i, name) in names.iter().enumerate() {
        let lower = name.to_lowercase();
        let tokens: Vec<&str> = lower
            .split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|t| !t.is_empty())
            .collect();
        let numbered = lower
            .split(|c: char| !c.is_ascii_digit())
            .next()
            .and_then(|d| d.parse::<usize>().ok())
            .filter(|n| (1..=PADS).contains(n));
        let has = |words: &[&str]| words.iter().any(|w| lower.contains(w));
        let tok = |words: &[&str]| tokens.iter().any(|t| words.contains(t));
        let wanted: &[usize] = if let Some(n) = numbered {
            &[n]
        } else if has(&["open"]) && (has(&["hat", "hh"])) || tok(&["oh", "ohh", "ohat"]) {
            &[11]
        } else if has(&["pedal"]) || tok(&["phh"]) {
            &[9]
        } else if has(&["hat", "hihat"]) || tok(&["hh", "ch", "chh"]) {
            &[7, 9]
        } else if has(&["kick", "kik"]) || tok(&["bd", "bass", "k"]) {
            &[1]
        } else if has(&["rim", "stick"]) || tok(&["rs"]) {
            &[2]
        } else if has(&["snare", "snr"]) || tok(&["sd", "sn", "s"]) {
            &[3, 5]
        } else if has(&["clap"]) || tok(&["cp"]) {
            &[4]
        } else if has(&["tom"]) || tok(&["lt", "mt", "ht"]) {
            if has(&["low", "floor"]) || tok(&["lo", "lt", "l"]) {
                &[6, 8]
            } else if has(&["mid"]) || tok(&["mt", "m"]) {
                &[10, 12]
            } else if has(&["high", "hi"]) || tok(&["ht", "h"]) {
                &[13, 15]
            } else {
                &[6, 10, 13, 8, 12, 15]
            }
        } else if has(&["crash", "cym"]) || tok(&["cy", "cr"]) {
            &[14]
        } else if has(&["ride"]) || tok(&["rd"]) {
            &[16]
        } else {
            &[]
        };
        match wanted.iter().find(|&&p| pads[p - 1].is_none()) {
            Some(&p) => pads[p - 1] = Some(i),
            None => rest.push(i),
        }
    }
    let order = [5, 8, 12, 15, 1, 2, 3, 4, 6, 7, 9, 10, 11, 13, 14, 16];
    for i in rest {
        if let Some(&p) = order.iter().find(|&&p| pads[p - 1].is_none()) {
            pads[p - 1] = Some(i);
        }
    }
    pads
}

/// `p<n>_<field>` → (pad index, field).
fn pad_param(id: &str) -> Option<(usize, &str)> {
    let (n, field) = id.strip_prefix('p')?.split_once('_')?;
    let n: usize = n.parse().ok()?;
    (1..=PADS).contains(&n).then_some((n - 1, field))
}

impl Instrument for DrumSampler {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_param(&mut self, id: &str, value: f32) {
        if let Some((i, field)) = pad_param(id) {
            let p = &mut self.pads[i];
            match field {
                "sound" => {
                    let s = (value.round().max(0.0) as usize).min(DRUM_LABELS.len() - 1);
                    if s != p.sound {
                        p.sound = s;
                        if self.loaded[i].is_none() && self.kit[i].is_none() {
                            self.stop_pad(i);
                        }
                    }
                }
                "tune" => p.tune = value.clamp(-24.0, 24.0),
                "decay" => p.decay = value.clamp(0.01, 10.0),
                "pan" => {
                    let a = (value.clamp(-1.0, 1.0) + 1.0) * std::f32::consts::FRAC_PI_4;
                    p.pan = (a.cos(), a.sin());
                }
                "level" => p.level = db_to_gain(value.clamp(-48.0, 12.0)),
                "choke" => p.choke = value.round().clamp(0.0, 8.0) as u8,
                "cutoff" => p.cutoff = value.clamp(20.0, 20_000.0),
                "start" => p.start = value.clamp(0.0, 0.9),
                "reverse" => p.reverse = value >= 0.5,
                "drop" => p.drop = value.clamp(0.0, 24.0),
                _ => {}
            }
            return;
        }
        match id {
            "tune" => self.tune = value.clamp(-24.0, 24.0),
            "vel_sens" => self.vel_sens = value.clamp(0.0, 1.0),
            "gain" => self.gain = db_to_gain(value),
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
        let Some(pad) = pitch.checked_sub(FIRST_NOTE).map(usize::from) else {
            return;
        };
        if pad >= PADS {
            return;
        }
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
        }
        // A free voice, else the oldest, faded rather than cut... but its slot is needed now, so
        // the stolen voice simply stops; the oldest is usually the quietest.
        let i = self
            .voices
            .iter()
            .position(|v| !v.active)
            .unwrap_or_else(|| (0..VOICES).min_by_key(|&i| self.voices[i].age).unwrap_or(0));
        self.clock += 1;
        let buf = self.buf(pad);
        let ratio = buf.rate as f64 / self.sr as f64;
        let inc = ratio * 2f64.powf((p.tune + self.tune) as f64 / 12.0);
        let vel_gain = 1.0 - self.vel_sens + self.vel_sens * velocity * velocity;
        let k = self.decay_coef(p.decay);
        let pos = p.start as f64 * buf.len() as f64;
        let filter = p.cutoff < 19_999.0;
        let mut svf = [Svf::default(), Svf::default()];
        if filter {
            // Velocity opens the filter up to an octave.
            let cut = p.cutoff * 2f32.powf(velocity - 1.0);
            for f in &mut svf {
                f.set(cut, 0.1, self.sr);
            }
        }
        let bend = 2f32.powf(p.drop / 12.0) - 1.0;
        let bend_k = 0.001f32.powf(1.0 / (DROP_SECS * self.sr));
        self.voices[i] = Voice {
            active: true,
            pad,
            pos,
            reverse: p.reverse,
            filter,
            svf,
            inc,
            bend,
            bend_k,
            gain: vel_gain * p.level * self.gain,
            k,
            env: 1.0,
            fade: 0.0,
            fade_env: 1.0,
            age: self.clock,
        };
    }

    /// Pads are one-shots: a note's end does not stop them.
    fn note_off(&mut self, _pitch: u8) {}

    fn all_notes_off(&mut self) {
        let step = self.fade_step();
        for v in self.voices.iter_mut().filter(|v| v.active) {
            v.fade = step;
            v.fade_env = 1.0;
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
        if key == "kit" {
            for v in &mut self.voices {
                v.active = false;
            }
            self.kit = Default::default();
            if !value.trim().is_empty() {
                match load_kit(value.trim(), INFO.kind) {
                    Ok(kit) => self.kit = kit,
                    Err(e) => eprintln!("synth.drumsampler: kit: {e}"),
                }
            }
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
            Err(e) => eprintln!("synth.drumsampler: {key}: {e}"),
        }
    }
}

static PRESETS: &[Preset] = &[
    Preset {
        name: "Factory Kit",
        tags: &["kit", "drums", "factory", "clean", "808", "909"],
        params: &[],
    },
    Preset {
        name: "SP-1200 Kit",
        tags: &["retro", "sp-1200", "hip-hop", "boom-bap", "gritty", "kit"],
        params: &[
            ("retro", 1.0),
            ("p1_tune", -3.0),
            ("p3_tune", -4.0),
            ("p3_decay", 0.35),
            ("p7_decay", 0.06),
            ("p11_decay", 0.4),
            ("vel_sens", 0.5),
        ],
    },
    Preset {
        name: "MPC60 Boom Bap",
        tags: &["retro", "mpc60", "boom-bap", "swing", "kit", "warm"],
        params: &[
            ("retro", 2.0),
            ("p1_tune", -2.0),
            ("p1_level", 2.0),
            ("p3_tune", -2.0),
            ("p4_level", -3.0),
            ("p7_level", -4.0),
        ],
    },
    Preset {
        name: "8-bit Kit",
        tags: &["retro", "8-bit", "80s", "lofi", "kit", "crunchy"],
        params: &[("retro", 3.0), ("tune", -2.0), ("p14_decay", 0.8)],
    },
    Preset {
        name: "808 Boom Kit",
        tags: &["808", "trap", "boom", "sub", "kit"],
        params: &[
            ("p1_sound", 15.0),
            ("p1_level", 3.0),
            ("p3_sound", 2.0),
            ("p7_decay", 0.05),
            ("p11_decay", 0.3),
            ("p5_sound", 12.0),
        ],
    },
    Preset {
        name: "Tight Room",
        tags: &["tight", "short", "dry", "kit", "funk"],
        params: &[
            ("p1_decay", 0.25),
            ("p3_decay", 0.18),
            ("p4_decay", 0.2),
            ("p11_decay", 0.25),
            ("p14_decay", 0.6),
            ("p16_decay", 0.7),
        ],
    },
    Preset {
        name: "Pitched Down Dusty",
        tags: &["lofi", "dusty", "pitched", "slow", "kit", "retro"],
        params: &[("tune", -5.0), ("retro", 1.0), ("vel_sens", 0.4)],
    },
    Preset {
        name: "Latin Perc",
        tags: &["percussion", "latin", "conga", "cowbell", "shaker"],
        params: &[
            ("p6_sound", 13.0),
            ("p8_sound", 13.0),
            ("p8_tune", 4.0),
            ("p10_sound", 9.0),
            ("p12_sound", 12.0),
            ("p13_sound", 13.0),
            ("p13_tune", 7.0),
            ("p15_sound", 14.0),
        ],
    },
    Preset {
        name: "S950 House Kit",
        tags: &["retro", "s950", "house", "kit", "smooth"],
        params: &[("retro", 4.0), ("p1_decay", 0.5), ("p7_decay", 0.08)],
    },
    Preset {
        name: "Mirage Kit",
        tags: &["retro", "mirage", "80s", "grainy", "kit"],
        params: &[("retro", 5.0), ("p3_decay", 0.3), ("vel_sens", 0.5)],
    },
];

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn render(s: &mut DrumSampler, frames: usize) -> (Vec<f32>, Vec<f32>) {
        let (mut l, mut r) = (vec![0.0; frames], vec![0.0; frames]);
        for (a, b) in l.chunks_mut(256).zip(r.chunks_mut(256)) {
            s.render(a, b);
        }
        (l, r)
    }

    fn peak(x: &[f32]) -> f32 {
        x.iter().fold(0f32, |m, s| m.max(s.abs()))
    }

    fn energy(x: &[f32]) -> f32 {
        x.iter().map(|s| s * s).sum()
    }

    #[test]
    fn params_are_unique_and_defaults_in_range() {
        let mut ids: Vec<_> = INFO.params.iter().map(|p| p.id).collect();
        assert_eq!(ids.len(), PADS * PER_PAD + GLOBALS);
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), PADS * PER_PAD + GLOBALS);
        for p in INFO.params {
            assert!(p.min <= p.default && p.default <= p.max, "{}", p.id);
        }
        assert_eq!(pad_param("p16_choke"), Some((15, "choke")));
        assert_eq!(pad_param("p17_tune"), None);
    }

    #[test]
    fn every_pad_sounds_and_other_notes_do_not() {
        for n in 0..PADS as u8 {
            let mut s = DrumSampler::new(48_000.0);
            s.note_on(FIRST_NOTE + n, 1.0);
            let (l, r) = render(&mut s, 4_800);
            let p = peak(&l).max(peak(&r));
            assert!(p > 0.05 && p < 1.0, "pad {}: {p}", n + 1);
        }
        let mut s = DrumSampler::new(48_000.0);
        s.note_on(35, 1.0);
        s.note_on(52, 1.0);
        let (l, _) = render(&mut s, 4_800);
        assert_eq!(peak(&l), 0.0);
    }

    #[test]
    fn closed_hat_chokes_open_hat() {
        let open = |choke: bool| {
            let mut s = DrumSampler::new(48_000.0);
            if !choke {
                s.set_param("p7_choke", 0.0);
            }
            s.note_on(46, 1.0);
            render(&mut s, 2_400);
            s.note_on(42, 1.0);
            let (l, _) = render(&mut s, 24_000);
            energy(&l[9_600..])
        };
        assert!(
            open(true) < open(false) * 0.1,
            "{} {}",
            open(true),
            open(false)
        );
    }

    #[test]
    fn tune_decay_pan_and_level_shape_a_pad() {
        let hit = |params: &[(&str, f32)]| {
            let mut s = DrumSampler::new(48_000.0);
            for (k, v) in params {
                s.set_param(k, *v);
            }
            s.note_on(38, 1.0);
            render(&mut s, 19_200)
        };
        let (base, _) = hit(&[]);
        let (short, _) = hit(&[("p3_decay", 0.05)]);
        assert!(energy(&short[4_800..]) < energy(&base[4_800..]) * 0.01);
        let (l, r) = hit(&[("p3_pan", 1.0)]);
        assert!(peak(&l) < 1e-3 && peak(&r) > 0.05);
        let (quiet, _) = hit(&[("p3_level", -12.0)]);
        assert!((peak(&quiet) / peak(&base) - 0.25).abs() < 0.03);
        // An octave up plays the sample in half the time.
        let len = |x: &[f32]| x.iter().rposition(|s| s.abs() > 1e-4).unwrap_or(0);
        let (up, _) = hit(&[("p3_tune", 12.0)]);
        let ratio = len(&up) as f32 / len(&base) as f32;
        assert!((0.4..0.6).contains(&ratio), "{ratio}");
    }

    #[test]
    fn a_drop_starts_above_the_tune_and_settles_on_it() {
        let mut s = DrumSampler::new(48_000.0);
        s.set_param("p1_drop", 12.0);
        s.note_on(FIRST_NOTE, 1.0);
        let v = s.voices.iter().find(|v| v.active).expect("a voice");
        assert!((v.bend - 1.0).abs() < 1e-4, "an octave up: {}", v.bend);
        render(&mut s, 4_800);
        let v = s.voices.iter().find(|v| v.active).expect("still sounding");
        assert!(v.bend < 1e-3, "settled after 0.1 s: {}", v.bend);
        let mut flat = DrumSampler::new(48_000.0);
        flat.note_on(FIRST_NOTE, 1.0);
        assert!(flat.voices.iter().all(|v| !v.active || v.bend == 0.0));
        let (l, _) = render(&mut s, 4_800);
        assert!(l.iter().all(|x| x.is_finite()) && peak(&l) > 0.01);
    }

    #[test]
    fn cutoff_darkens_reverse_and_start_change_the_hit() {
        let hit = |params: &[(&str, f32)]| {
            let mut s = DrumSampler::new(48_000.0);
            for (k, v) in params {
                s.set_param(k, *v);
            }
            s.note_on(42, 1.0);
            render(&mut s, 4_800).0
        };
        // High-frequency content: energy of the first difference.
        let hf = |x: &[f32]| x.windows(2).map(|w| (w[1] - w[0]).powi(2)).sum::<f32>();
        let open = hit(&[]);
        let dark = hit(&[("p7_cutoff", 800.0)]);
        assert!(hf(&dark) < hf(&open) * 0.1, "{} {}", hf(&dark), hf(&open));
        // Reversed, a decaying hit swells: the end is louder than the start.
        let mut s = DrumSampler::new(48_000.0);
        s.set_param("p3_reverse", 1.0);
        s.note_on(38, 1.0);
        let (rev, _) = render(&mut s, 19_200);
        let last = rev.iter().rposition(|x| x.abs() > 1e-4).unwrap();
        assert!(peak(&rev[last - 2_400..last]) > peak(&rev[..2_400]) * 2.0);
        // Starting half-way skips the attack.
        let mut s = DrumSampler::new(48_000.0);
        s.set_param("p1_start", 0.5);
        s.note_on(36, 1.0);
        let (late, _) = render(&mut s, 4_800);
        let mut s = DrumSampler::new(48_000.0);
        s.note_on(36, 1.0);
        let (full, _) = render(&mut s, 4_800);
        assert!(peak(&late) < peak(&full) * 0.5);
    }

    #[test]
    fn pad_data_loads_a_wav_or_factory_sample() {
        let dir = std::env::temp_dir().join(format!("studio-drumsampler-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("click.wav");
        let spec = hound::WavSpec {
            channels: 2,
            sample_rate: 44_100,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut w = hound::WavWriter::create(&path, spec).unwrap();
        for i in 0..4_410 {
            let s = if i < 2_205 { 20_000i16 } else { 0 };
            w.write_sample(s).unwrap();
            w.write_sample(-s).unwrap();
        }
        w.finalize().unwrap();
        let mut s = DrumSampler::new(48_000.0);
        s.set_data("pad.1", path.to_str().unwrap());
        assert!(s.loaded[0].is_some());
        s.note_on(36, 1.0);
        let (l, r) = render(&mut s, 4_800);
        assert!(l[100] > 0.1 && r[100] < -0.1, "stereo kept");
        // About 2205 frames at 44.1k last ~2400 at 48k.
        let last = l.iter().rposition(|x| x.abs() > 1e-3).unwrap();
        assert!((2_300..2_500).contains(&last), "{last}");

        s.set_data("pad.2", "factory:boom");
        assert!(Arc::ptr_eq(
            s.loaded[1].as_ref().unwrap(),
            &factory::get("boom").unwrap()
        ));
        s.set_data("pad.1", "");
        assert!(s.loaded[0].is_none());
        s.set_data("pad.3", Path::new("/nope.wav").to_str().unwrap());
        assert!(s.loaded[2].is_none());
        s.set_data("pad.99", "factory:kick");
    }

    #[test]
    fn retro_quantises_and_presets_sound() {
        let mut s = DrumSampler::new(48_000.0);
        s.set_param("retro", 1.0);
        s.note_on(36, 0.9);
        let (l, _) = render(&mut s, 4_800);
        assert!(l
            .iter()
            .all(|x| ((x * 2048.0).round() - x * 2048.0).abs() < 1e-3));
        assert!(peak(&l) > 0.05);

        for preset in PRESETS {
            let mut s = DrumSampler::new(48_000.0);
            for (k, v) in preset.params {
                let info = INFO.params.iter().find(|p| p.id == *k);
                let info = info.unwrap_or_else(|| panic!("{}: {k}", preset.name));
                assert!(*v >= info.min && *v <= info.max, "{}: {k}", preset.name);
                s.set_param(k, *v);
            }
            for n in [36, 38, 42] {
                s.note_on(n, 1.0);
            }
            let (l, r) = render(&mut s, 9_600);
            let p = peak(&l).max(peak(&r));
            assert!(p > 0.05 && p < 1.0, "{}: {p}", preset.name);
        }
    }

    #[test]
    fn all_notes_off_fades_quickly() {
        let mut s = DrumSampler::new(48_000.0);
        s.note_on(49, 1.0);
        render(&mut s, 2_400);
        s.all_notes_off();
        let (l, _) = render(&mut s, 4_800);
        assert_eq!(peak(&l[480..]), 0.0);
        assert!(s.voices.iter().all(|v| !v.active));
    }

    #[test]
    fn kit_names_land_on_their_pads() {
        let names: Vec<String> = [
            "Kick 1",
            "Snare",
            "Snare Ghost",
            "CLAP",
            "HH closed",
            "OH",
            "Tom Low",
            "Tom Hi",
            "Crash",
            "Ride",
            "Shaker",
            "Cowbell",
            "Rimshot",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let pads = kit_layout(&names);
        let at = |pad: usize| pads[pad - 1].map(|i| names[i].as_str());
        assert_eq!(at(1), Some("Kick 1"));
        assert_eq!(at(2), Some("Rimshot"));
        assert_eq!(at(3), Some("Snare"));
        assert_eq!(at(4), Some("CLAP"));
        assert_eq!(at(5), Some("Snare Ghost"));
        assert_eq!(at(6), Some("Tom Low"));
        assert_eq!(at(7), Some("HH closed"));
        assert_eq!(at(11), Some("OH"));
        assert_eq!(at(13), Some("Tom Hi"));
        assert_eq!(at(14), Some("Crash"));
        assert_eq!(at(16), Some("Ride"));
        assert_eq!(at(8), Some("Shaker"));
        assert_eq!(at(12), Some("Cowbell"));
        // Numbers win.
        let names: Vec<String> = ["02 kick", "1 whatever"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let pads = kit_layout(&names);
        assert_eq!(pads[1], Some(0));
        assert_eq!(pads[0], Some(1));
        // More files than pads: the extras are dropped, nothing panics.
        let many: Vec<String> = (0..40).map(|i| format!("perc {i}")).collect();
        assert!(kit_layout(&many).iter().all(|p| p.is_some()));
    }

    #[test]
    fn kit_folder_loads_and_pad_data_wins() {
        let dir = std::env::temp_dir().join(format!("studio-drumkit-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let wav = |name: &str, frames: usize| {
            let spec = hound::WavSpec {
                channels: 1,
                sample_rate: 48_000,
                bits_per_sample: 16,
                sample_format: hound::SampleFormat::Int,
            };
            let mut w = hound::WavWriter::create(dir.join(name), spec).unwrap();
            for i in 0..frames {
                w.write_sample(if i % 20 < 10 { 16_000i16 } else { -16_000 })
                    .unwrap();
            }
            w.finalize().unwrap();
        };
        wav("Kick.wav", 1_000);
        wav("Snare.WAV", 2_000);
        std::fs::write(dir.join("notes.txt"), "not audio").unwrap();
        let mut s = DrumSampler::new(48_000.0);
        s.set_data("kit", dir.to_str().unwrap());
        assert_eq!(s.kit[0].as_ref().unwrap().len(), 1_000);
        assert_eq!(s.kit[2].as_ref().unwrap().len(), 2_000);
        assert!(s.kit[1].is_none());
        assert_eq!(s.buf(0).len(), 1_000);
        s.set_data("pad.1", "factory:boom");
        assert!(Arc::ptr_eq(
            s.loaded[0].as_ref().unwrap(),
            &factory::get("boom").unwrap()
        ));
        assert_eq!(s.buf(0).len(), factory::get("boom").unwrap().len());
        s.note_on(38, 1.0);
        let (l, _) = render(&mut s, 4_800);
        let last = l.iter().rposition(|x| x.abs() > 1e-3).unwrap();
        assert!((1_900..2_100).contains(&last), "{last}");
        s.set_data("kit", "");
        assert!(s.kit.iter().all(|k| k.is_none()));
        s.set_data("kit", "/no/such/dir");
        assert!(s.kit.iter().all(|k| k.is_none()));
    }
}
