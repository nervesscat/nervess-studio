//! FL Studio project (`.flp`) import, read-only: the channel rack's channels become tracks (in
//! their colours), the patterns placed on the playlist become MIDI clips (one per channel the
//! pattern plays), audio clips become audio tracks and clips, and the tempo, time signature,
//! title and playlist time markers come along. FL's own plugins are not hosted: their channels get a built-in
//! instrument (a sampler channel with its sample, when `synth.sampler` exists), and the plugin
//! names are reported. Mixer inserts, automation clips and per-note pitch/pan are warnings.
//!
//! The format is a RIFF-like chunk (`FLhd`: format, channel count, pulses per quarter note) and
//! a stream of events (`FLdt`): an id byte, then a byte (ids 0..63), a 16-bit word (64..127), a
//! 32-bit dword (128..191), or a varint length and data (192..255; text is UTF-16LE from FL
//! 11.5 on, ASCII before).
//!
//! Like the MIDI import, it never touches the project: it returns the [`Command`]s that add the
//! file, built against a scratch copy so their ids line up when the caller runs them as one
//! `Session::execute_batch` (one undo step).

use crate::{io_err, Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use studio_core::{apply, Beats, Command, Id, NoteSpec, Project, TrackKind};

/// The file extension.
pub const EXTENSION: &str = "flp";

const WORD: u8 = 64;
const DWORD: u8 = 128;
const TEXT: u8 = 192;

// Event ids (from the format as FL Studio 20/21 writes it).
const CHANNEL_NEW: u8 = WORD; // u16: the channel's id, starts its events
const PATTERN_NEW: u8 = WORD + 1; // u16: the pattern's id
const TEMPO_COARSE: u8 = WORD + 2; // u16 BPM (old files)
const TEMPO_FINE: u8 = WORD + 29; // u16 thousandths (old files)
const ARRANGEMENT_NEW: u8 = WORD + 35; // u16
const ARRANGEMENT_CURRENT: u8 = WORD + 36; // u16
const CHANNEL_COLOR: u8 = DWORD; // u32: 0x00BBGGRR
const CHANNEL_TYPE: u8 = 21; // u8: 0 sampler, 2 native, 3 layer, 4 instrument/audio, 5 automation
const TIME_SIG_NUM: u8 = 17;
const TIME_SIG_BEAT: u8 = 18;
const TEMPO: u8 = DWORD + 28; // u32: BPM × 1000
const MARKER_POSITION: u8 = DWORD + 20; // u32: ticks, the top byte the marker's action
const INSERT_OUTPUT: u8 = DWORD + 19; // the mixer's events begin
const PATTERN_NAME: u8 = TEXT + 1;
const TITLE: u8 = TEXT + 2;
const SAMPLE_PATH: u8 = TEXT + 4;
const VERSION: u8 = TEXT + 7; // ASCII "20.8.4.2576"
const PLUGIN_INTERNAL_NAME: u8 = TEXT + 9;
const PLUGIN_NAME: u8 = TEXT + 11;
const MARKER_NAME: u8 = TEXT + 13;
const ARTISTS: u8 = TEXT + 15;
const PATTERN_NOTES: u8 = 208 + 16; // 24 bytes a note
const PLAYLIST: u8 = 208 + 25; // 32 (60 from FL 21) bytes an item
const MIXER_PARAMS: u8 = 208 + 17;
const TRACK_DATA: u8 = 208 + 30;
const TRACK_NAME: u8 = TEXT + 47;

/// Playlist items whose index is above this are patterns (index − base), else channels.
const PATTERN_BASE: u16 = 20480;
/// Playlist tracks are stored reversed: index 0 is track 499.
const TRACK_TOP: u16 = 499;
/// Time markers: from this position up the marker is a time signature change.
const SIGNATURE_MARKER: u32 = 134_217_728;

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct ImportOptions {
    /// Where the clips start, in beats.
    pub at: Beats,
    /// Take the file's title, tempo, time signature and markers (default: when the project is
    /// empty and importing at beat 0).
    pub whole_project: Option<bool>,
    /// Where relative sample paths resolve (the `.flp`'s folder).
    pub base_dir: Option<PathBuf>,
    /// Instrument for the channels (default `synth.poly`, else the first registered synth).
    pub instrument: Option<String>,
}

/// What an import will do: the commands, and a summary for the caller to report.
#[derive(Debug, Clone, Serialize)]
pub struct Import {
    pub commands: Vec<Command>,
    pub name: Option<String>,
    /// The FL Studio version that saved the file.
    pub version: Option<String>,
    pub tempo_bpm: Option<f64>,
    pub tracks: usize,
    pub clips: usize,
    pub notes: usize,
    /// FL Studio plugins on the channels (not hosted here).
    pub plugins: Vec<String>,
    pub warnings: Vec<String>,
    pub length_beats: Beats,
}

#[derive(Default, Debug)]
struct Channel {
    kind: u8,
    name: Option<String>,
    plugin: Option<String>,
    sample: Option<String>,
    /// `#rrggbb`.
    color: Option<String>,
}

#[derive(Default, Debug)]
struct Pattern {
    name: Option<String>,
    notes: Vec<FlNote>,
}

#[derive(Clone, Copy, Debug)]
struct FlNote {
    position: u32,
    channel: u16,
    length: u32,
    key: u16,
    velocity: u8,
}

#[derive(Clone, Copy, Debug)]
struct Item {
    position: u32,
    index: u16,
    length: u32,
    track: u16,
    start_offset: f32,
}

#[derive(Default, Debug)]
struct Arrangement {
    name: Option<String>,
    items: Vec<Item>,
    markers: Vec<(u32, String)>,
    track_names: Vec<Option<String>>,
}

#[derive(Default, Debug)]
struct Flp {
    ppq: u16,
    version: Option<String>,
    title: Option<String>,
    artists: Option<String>,
    tempo: Option<f64>,
    time_sig: (Option<u8>, Option<u8>),
    channels: BTreeMap<u16, Channel>,
    patterns: BTreeMap<u16, Pattern>,
    arrangements: Vec<Arrangement>,
    current_arrangement: Option<u16>,
    mixer_plugins: usize,
}

fn invalid(reason: impl Into<String>) -> Error {
    Error::Invalid {
        path: "flp".into(),
        reason: reason.into(),
    }
}

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn f32_at(b: &[u8], at: usize) -> Option<f32> {
    Some(f32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn text(data: &[u8], unicode: bool) -> String {
    let s = if unicode {
        let units: Vec<u16> = data
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16_lossy(&units)
    } else {
        data.iter().map(|&b| b as char).collect()
    };
    s.trim_end_matches('\0').trim().to_string()
}

fn parse(bytes: &[u8]) -> Result<Flp> {
    if bytes.len() < 22 || &bytes[..4] != b"FLhd" {
        return Err(invalid("not an FL Studio project (no FLhd header)"));
    }
    if u32_at(bytes, 4) != Some(6) {
        return Err(invalid("unexpected FLhd header size"));
    }
    let ppq = u16_at(bytes, 12).unwrap_or(0);
    if ppq == 0 {
        return Err(invalid("no pulses per quarter note in the header"));
    }
    if &bytes[14..18] != b"FLdt" {
        return Err(invalid("no FLdt data chunk"));
    }
    let size = u32_at(bytes, 18).unwrap_or(0) as usize;
    let end = (22 + size).min(bytes.len());
    let mut flp = Flp {
        ppq,
        ..Flp::default()
    };
    let mut unicode = true;
    let mut channel: Option<u16> = None;
    let mut pattern: Option<u16> = None;
    let mut in_arrangement = false;
    let mut in_mixer = false;
    let mut tempo_coarse: Option<u16> = None;
    let mut tempo_fine: Option<u16> = None;
    let mut i = 22;
    while i < end {
        let id = bytes[i];
        i += 1;
        let len = match id {
            0..WORD => 1,
            WORD..DWORD => 2,
            DWORD..TEXT => 4,
            _ => {
                // Varint length.
                let mut n: usize = 0;
                let mut shift = 0;
                loop {
                    let Some(&c) = bytes.get(i) else {
                        return Err(invalid("cut off inside an event"));
                    };
                    i += 1;
                    n |= ((c & 0x7f) as usize) << shift;
                    shift += 7;
                    if c & 0x80 == 0 || shift > 28 {
                        break;
                    }
                }
                n
            }
        };
        let Some(v) = bytes.get(i..i + len) else {
            return Err(invalid("cut off inside an event"));
        };
        i += len;
        let word = || u16_at(v, 0).unwrap_or(0);
        let dword = || u32_at(v, 0).unwrap_or(0);
        match id {
            VERSION => {
                let s = text(v, false);
                let parts: Vec<u32> = s.split('.').filter_map(|p| p.parse().ok()).collect();
                unicode = parts.first().copied().unwrap_or(20) > 11
                    || (parts.first() == Some(&11) && parts.get(1).copied().unwrap_or(0) >= 5);
                flp.version = Some(s);
            }
            TITLE => flp.title = Some(text(v, unicode)).filter(|t| !t.is_empty()),
            ARTISTS => flp.artists = Some(text(v, unicode)).filter(|t| !t.is_empty()),
            TEMPO => flp.tempo = Some(dword() as f64 / 1000.0),
            TEMPO_COARSE => tempo_coarse = Some(word()),
            TEMPO_FINE => tempo_fine = Some(word()),
            TIME_SIG_NUM if !in_arrangement && pattern.is_none() => flp.time_sig.0 = Some(v[0]),
            TIME_SIG_BEAT if !in_arrangement && pattern.is_none() => flp.time_sig.1 = Some(v[0]),
            CHANNEL_NEW => {
                channel = Some(word());
                pattern = None;
                flp.channels.entry(word()).or_default();
            }
            PATTERN_NEW => {
                pattern = Some(word());
                channel = None;
                flp.patterns.entry(word()).or_default();
            }
            PATTERN_NAME => {
                if let Some(p) = pattern.and_then(|p| flp.patterns.get_mut(&p)) {
                    p.name = Some(text(v, unicode)).filter(|t| !t.is_empty());
                }
            }
            PATTERN_NOTES => {
                if let Some(p) = pattern.and_then(|p| flp.patterns.get_mut(&p)) {
                    for n in v.chunks_exact(24) {
                        p.notes.push(FlNote {
                            position: u32_at(n, 0).unwrap_or(0),
                            channel: u16_at(n, 6).unwrap_or(0),
                            length: u32_at(n, 8).unwrap_or(0),
                            key: u16_at(n, 12).unwrap_or(60),
                            velocity: n[21],
                        });
                    }
                }
            }
            CHANNEL_TYPE | PLUGIN_INTERNAL_NAME | PLUGIN_NAME | SAMPLE_PATH
                if !in_arrangement && !in_mixer =>
            {
                if let Some(c) = channel.and_then(|c| flp.channels.get_mut(&c)) {
                    match id {
                        CHANNEL_TYPE => c.kind = v[0],
                        PLUGIN_INTERNAL_NAME => {
                            c.plugin = Some(text(v, unicode)).filter(|t| !t.is_empty())
                        }
                        PLUGIN_NAME => c.name = Some(text(v, unicode)).filter(|t| !t.is_empty()),
                        _ => c.sample = Some(text(v, unicode)).filter(|t| !t.is_empty()),
                    }
                }
            }
            CHANNEL_COLOR if !in_arrangement && !in_mixer => {
                if let Some(c) = channel.and_then(|c| flp.channels.get_mut(&c)) {
                    c.color = Some(format!("#{:02x}{:02x}{:02x}", v[0], v[1], v[2]));
                }
            }
            PLUGIN_INTERNAL_NAME if in_mixer => {
                if !text(v, unicode).is_empty() {
                    flp.mixer_plugins += 1;
                }
            }
            ARRANGEMENT_NEW => {
                in_arrangement = true;
                channel = None;
                pattern = None;
                flp.arrangements.push(Arrangement::default());
            }
            ARRANGEMENT_CURRENT => flp.current_arrangement = Some(word()),
            INSERT_OUTPUT | MIXER_PARAMS => {
                in_mixer = true;
                in_arrangement = false;
                channel = None;
            }
            PLAYLIST if in_arrangement => {
                let size = if !v.is_empty() && v.len() % 60 == 0 && v.len() % 32 != 0 {
                    60
                } else if v.len() % 32 == 0 {
                    32
                } else {
                    60
                };
                let a = flp.arrangements.last_mut().expect("in an arrangement");
                for it in v.chunks_exact(size) {
                    a.items.push(Item {
                        position: u32_at(it, 0).unwrap_or(0),
                        index: u16_at(it, 6).unwrap_or(0),
                        length: u32_at(it, 8).unwrap_or(0),
                        track: TRACK_TOP.saturating_sub(u16_at(it, 12).unwrap_or(TRACK_TOP)),
                        start_offset: f32_at(it, 24).unwrap_or(-1.0),
                    });
                }
            }
            MARKER_POSITION if in_arrangement => {
                let a = flp.arrangements.last_mut().expect("in an arrangement");
                a.markers.push((dword(), String::new()));
            }
            MARKER_NAME if in_arrangement => {
                let a = flp.arrangements.last_mut().expect("in an arrangement");
                if let Some(m) = a.markers.last_mut() {
                    m.1 = text(v, unicode);
                }
            }
            TRACK_DATA if in_arrangement => {
                let a = flp.arrangements.last_mut().expect("in an arrangement");
                a.track_names.push(None);
            }
            TRACK_NAME if in_arrangement => {
                let a = flp.arrangements.last_mut().expect("in an arrangement");
                if let Some(t) = a.track_names.last_mut() {
                    *t = Some(text(v, unicode)).filter(|t| !t.is_empty());
                }
            }
            n if n == TEXT + 49 && in_arrangement => {
                let a = flp.arrangements.last_mut().expect("in an arrangement");
                a.name = Some(text(v, unicode)).filter(|t| !t.is_empty());
            }
            _ => {}
        }
    }
    if flp.tempo.is_none() {
        if let Some(c) = tempo_coarse {
            flp.tempo = Some(c as f64 + tempo_fine.unwrap_or(0) as f64 / 1000.0);
        }
    }
    Ok(flp)
}

/// The first of `preferred` that is registered, else the first registered synth.
fn default_instrument(preferred: &[&str]) -> Option<String> {
    let infos = studio_engine::device_infos();
    preferred
        .iter()
        .find(|k| infos.iter().any(|i| i.kind == **k))
        .map(|k| k.to_string())
        .or_else(|| {
            infos
                .iter()
                .find(|i| i.kind.starts_with("synth."))
                .map(|i| i.kind.to_string())
        })
}

/// A sample path as FL writes it, with its `%FLStudio...%` folders, made into a path here.
fn sample_path(raw: &str, base: Option<&Path>) -> PathBuf {
    let cleaned = raw.replace('\\', "/");
    let p = Path::new(&cleaned);
    if p.is_absolute() || cleaned.starts_with('%') {
        return p.to_path_buf();
    }
    match base {
        Some(b) => b.join(p),
        None => p.to_path_buf(),
    }
}

/// Reads an FL Studio project into commands that add it to `project`.
pub fn import(project: &Project, bytes: &[u8], opts: &ImportOptions) -> Result<Import> {
    let flp = parse(bytes)?;
    let ppq = flp.ppq as f64;
    let beats = |ticks: f64| ticks / ppq;
    let whole = opts
        .whole_project
        .unwrap_or(opts.at == 0.0 && project.tracks.is_empty() && project.clips.is_empty());
    let mut warnings: Vec<String> = Vec::new();

    let mut scratch = project.clone();
    let mut commands = Vec::new();
    let mut run = |scratch: &mut Project, cmd: Command| -> Result<Vec<Id>> {
        let out = apply(scratch, &cmd).map_err(|e| invalid(e.to_string()))?;
        commands.push(cmd);
        Ok(out.created)
    };

    let tempo = flp.tempo.filter(|t| (10.0..=1000.0).contains(t));
    if whole {
        let name = match (&flp.title, &flp.artists) {
            (Some(t), _) => Some(t.clone()),
            _ => None,
        };
        if let Some(name) = name {
            run(&mut scratch, Command::SetProjectName { name })?;
        }
        if let Some(bpm) = tempo {
            run(
                &mut scratch,
                Command::SetTempo {
                    bpm: (bpm * 1000.0).round() / 1000.0,
                },
            )?;
        }
        if let (Some(n), Some(d)) = flp.time_sig {
            if n > 0 && d > 0 {
                run(
                    &mut scratch,
                    Command::SetTimeSignature {
                        numerator: n,
                        denominator: d,
                    },
                )?;
            }
        }
    }

    // The arrangement: the current one, else the first.
    let arrangement = flp
        .current_arrangement
        .and_then(|c| flp.arrangements.get(c as usize))
        .or(flp.arrangements.first());
    if flp.arrangements.len() > 1 {
        warnings.push(format!(
            "the file has {} arrangements; only {:?} is imported",
            flp.arrangements.len(),
            arrangement
                .and_then(|a| a.name.clone())
                .unwrap_or_else(|| "the first".into())
        ));
    }
    let mut items: Vec<Item> = arrangement.map(|a| a.items.clone()).unwrap_or_default();
    items.sort_by_key(|i| (i.position, i.track));
    if items.is_empty() {
        // A project of patterns only: lay them out one after another.
        let bar = ppq * 4.0;
        let mut at = 0.0;
        for (id, p) in &flp.patterns {
            let end = p
                .notes
                .iter()
                .map(|n| (n.position + n.length.max(1)) as f64)
                .fold(0.0, f64::max);
            if end <= 0.0 {
                continue;
            }
            let length = ((end / bar).ceil() * bar) as u32;
            items.push(Item {
                position: at as u32,
                index: PATTERN_BASE + id,
                length,
                track: 0,
                start_offset: 0.0,
            });
            at += length as f64;
        }
        if !items.is_empty() {
            warnings.push(
                "nothing is placed on the playlist: the patterns are laid out one after another"
                    .into(),
            );
        }
    }

    let melodic = opts
        .instrument
        .clone()
        .or_else(|| default_instrument(&["synth.poly"]));
    let sampler = studio_engine::device_info("synth.sampler").map(|i| i.kind.to_string());
    let mut plugins: Vec<String> = Vec::new();
    for c in flp.channels.values() {
        if let Some(p) = &c.plugin {
            if !plugins.contains(p) {
                plugins.push(p.clone());
            }
        }
    }

    // Tracks are made as the clips need them, in channel order.
    let mut midi_tracks: BTreeMap<u16, Id> = BTreeMap::new();
    let mut audio_tracks: BTreeMap<u16, Id> = BTreeMap::new();
    let mut needed_midi: Vec<u16> = Vec::new();
    let mut needed_audio: Vec<u16> = Vec::new();
    let mut automation_clips = 0;
    let mut missing_patterns = 0;
    for it in &items {
        if it.index > PATTERN_BASE {
            match flp.patterns.get(&(it.index - PATTERN_BASE)) {
                Some(p) => {
                    for n in &p.notes {
                        if !needed_midi.contains(&n.channel) {
                            needed_midi.push(n.channel);
                        }
                    }
                }
                None => missing_patterns += 1,
            }
        } else {
            match flp.channels.get(&it.index) {
                Some(c) if c.kind == 5 => automation_clips += 1,
                Some(c) if c.sample.is_some() => {
                    if !needed_audio.contains(&it.index) {
                        needed_audio.push(it.index);
                    }
                }
                _ => {}
            }
        }
    }
    needed_midi.sort_unstable();
    needed_audio.sort_unstable();
    let channel_name = |id: u16| -> String {
        flp.channels
            .get(&id)
            .and_then(|c| c.name.clone().or_else(|| c.plugin.clone()))
            .unwrap_or_else(|| format!("Channel {}", id + 1))
    };
    for ch in &needed_midi {
        let track = run(
            &mut scratch,
            Command::AddTrack {
                name: channel_name(*ch),
                kind: TrackKind::Instrument,
                color: flp.channels.get(ch).and_then(|c| c.color.clone()),
                index: None,
            },
        )?[0];
        midi_tracks.insert(*ch, track);
        let c = flp.channels.get(ch);
        let sample = c
            .filter(|c| c.kind == 0)
            .and_then(|c| c.sample.as_deref())
            .map(|s| sample_path(s, opts.base_dir.as_deref()))
            .filter(|p| p.is_file());
        match (sample, &sampler, &melodic) {
            (Some(path), Some(kind), _) => {
                run(
                    &mut scratch,
                    Command::SetInstrument {
                        track,
                        kind: kind.clone(),
                        name: None,
                    },
                )?;
                let device = scratch
                    .track(track)
                    .and_then(|t| t.instrument.as_ref())
                    .map(|d| d.id)
                    .expect("just set");
                run(
                    &mut scratch,
                    Command::SetDeviceData {
                        device,
                        key: "sample".into(),
                        value: path.to_string_lossy().into_owned(),
                    },
                )?;
            }
            (_, _, Some(kind)) => {
                run(
                    &mut scratch,
                    Command::SetInstrument {
                        track,
                        kind: kind.clone(),
                        name: None,
                    },
                )?;
            }
            _ => {}
        }
    }
    for ch in &needed_audio {
        let track = run(
            &mut scratch,
            Command::AddTrack {
                name: channel_name(*ch),
                kind: TrackKind::Audio,
                color: flp.channels.get(ch).and_then(|c| c.color.clone()),
                index: None,
            },
        )?[0];
        audio_tracks.insert(*ch, track);
    }

    let at = opts.at.max(0.0);
    let mut clips = 0;
    let mut notes_total = 0;
    let mut length_beats: Beats = 0.0;
    let mut missing_samples: Vec<String> = Vec::new();
    for it in &items {
        let start = at + beats(it.position as f64);
        let length = beats(it.length as f64);
        if length <= 0.0 {
            continue;
        }
        let offset = if it.start_offset.is_finite() && it.start_offset > 0.0 {
            it.start_offset as f64
        } else {
            0.0
        };
        if it.index > PATTERN_BASE {
            let Some(p) = flp.patterns.get(&(it.index - PATTERN_BASE)) else {
                continue;
            };
            let lo = offset;
            let hi = offset + it.length as f64;
            let mut by_channel: BTreeMap<u16, Vec<NoteSpec>> = BTreeMap::new();
            for n in &p.notes {
                let pos = n.position as f64;
                if pos < lo || pos >= hi || n.key > 127 {
                    continue;
                }
                // Step-sequencer notes have no length: one step (a sixteenth).
                let len = if n.length == 0 {
                    ppq / 4.0
                } else {
                    n.length as f64
                };
                by_channel.entry(n.channel).or_default().push(NoteSpec {
                    pitch: n.key as u8,
                    start: beats(pos - lo),
                    length: beats(len.min(hi - pos)).max(1.0 / 256.0),
                    velocity: (n.velocity as f32 / 128.0).clamp(1.0 / 127.0, 1.0),
                });
            }
            for (ch, notes) in by_channel {
                let Some(&track) = midi_tracks.get(&ch) else {
                    continue;
                };
                let clip = run(
                    &mut scratch,
                    Command::AddMidiClip {
                        track,
                        start,
                        length,
                        name: p.name.clone(),
                    },
                )?[0];
                notes_total += notes.len();
                run(&mut scratch, Command::AddNotes { clip, notes })?;
                clips += 1;
                length_beats = length_beats.max(start + length);
            }
        } else if let Some(&track) = audio_tracks.get(&it.index) {
            let c = &flp.channels[&it.index];
            let raw = c.sample.as_deref().expect("audio channels have a sample");
            let path = sample_path(raw, opts.base_dir.as_deref());
            if !path.is_file() && !missing_samples.contains(&raw.to_string()) {
                missing_samples.push(raw.to_string());
            }
            let clip = run(
                &mut scratch,
                Command::AddAudioClip {
                    track,
                    start,
                    length,
                    source: path.to_string_lossy().into_owned(),
                    name: c.name.clone(),
                },
            )?[0];
            if offset > 0.0 {
                // The offset is in ticks at the project's tempo.
                let bpm = tempo.unwrap_or(scratch.tempo_bpm);
                run(
                    &mut scratch,
                    Command::SetAudioClip {
                        clip,
                        offset_seconds: Some(beats(offset) * 60.0 / bpm),
                        gain_db: None,
                        fade_in_beats: None,
                        fade_out_beats: None,
                    },
                )?;
            }
            clips += 1;
            length_beats = length_beats.max(start + length);
        }
    }

    if whole {
        if let Some(a) = arrangement {
            for (pos, name) in &a.markers {
                // The top byte says what the marker does (jump, loop, pause...); its position
                // is the rest.
                if *pos >= SIGNATURE_MARKER {
                    continue;
                }
                let beat = at + beats((pos & 0x00FF_FFFF) as f64);
                let name = (!name.is_empty()).then(|| name.clone());
                run(
                    &mut scratch,
                    Command::AddMarker {
                        beat,
                        name,
                        color: None,
                    },
                )?;
            }
            if a.markers.iter().any(|(p, _)| *p >= SIGNATURE_MARKER) {
                warnings.push(
                    "time signature changes on the playlist are not imported (one signature)"
                        .into(),
                );
            }
        }
    }

    if !plugins.is_empty() {
        warnings.push(format!(
            "FL Studio plugins are not hosted; their channels play {}: {}",
            melodic.as_deref().unwrap_or("no instrument"),
            plugins.join(", ")
        ));
    }
    if automation_clips > 0 {
        warnings.push(format!(
            "{automation_clips} automation clip(s) are not imported"
        ));
    }
    if missing_patterns > 0 {
        warnings.push(format!(
            "{missing_patterns} playlist item(s) refer to patterns the file lacks"
        ));
    }
    if flp.mixer_plugins > 0 {
        warnings.push(format!(
            "the mixer and its {} effect plugin(s) are not imported",
            flp.mixer_plugins
        ));
    }
    if !missing_samples.is_empty() {
        warnings.push(format!(
            "sample(s) not found here, their clips refer to them anyway: {}",
            missing_samples.join(", ")
        ));
    }

    Ok(Import {
        commands,
        name: flp.title.clone(),
        version: flp.version.clone(),
        tempo_bpm: tempo,
        tracks: needed_midi.len() + needed_audio.len(),
        clips,
        notes: notes_total,
        plugins,
        warnings,
        length_beats,
    })
}

/// [`import`] from a file; relative sample paths resolve against its folder unless
/// `opts.base_dir` says otherwise.
pub fn import_file(project: &Project, path: &Path, opts: &ImportOptions) -> Result<Import> {
    let bytes = std::fs::read(path).map_err(io_err(path))?;
    let mut opts = opts.clone();
    if opts.base_dir.is_none() {
        opts.base_dir = path.parent().map(Path::to_path_buf);
    }
    import(project, &bytes, &opts).map_err(|e| match e {
        Error::Invalid { reason, .. } => Error::Invalid {
            path: path.to_path_buf(),
            reason,
        },
        e => e,
    })
}

/// Opens an `.flp` as a new project (the import run on an empty one).
pub fn open(path: &Path) -> Result<(Project, Import)> {
    let mut project = Project::default();
    let opts = ImportOptions {
        whole_project: Some(true),
        ..Default::default()
    };
    let import = import_file(&project, path, &opts)?;
    for cmd in &import.commands {
        apply(&mut project, cmd).map_err(|e| Error::Invalid {
            path: path.to_path_buf(),
            reason: e.to_string(),
        })?;
    }
    if import.name.is_none() {
        if let Some(stem) = path.file_stem() {
            let name = stem.to_string_lossy().into_owned();
            apply(&mut project, &Command::SetProjectName { name }).map_err(|e| Error::Invalid {
                path: path.to_path_buf(),
                reason: e.to_string(),
            })?;
        }
    }
    Ok((project, import))
}

#[cfg(test)]
mod tests;
