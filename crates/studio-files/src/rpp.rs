//! REAPER projects (`.rpp`): REAPER's own text format of nested `<BLOCK ...>` chunks, read
//! only.
//!
//! Brought over: the tracks (names, colours, volume, pan, mute, solo; folders become group
//! tracks holding their children; a track that only receives sends becomes a return track and
//! its receives become sends), the items (MIDI items with their notes and velocities from the
//! in-project MIDI data, looped items repeated; audio items by absolute file path with their
//! start offset, fades and volume, `SECTION` sources included), the tempo and its tempo
//! envelope (as steps), the time signature, the loop and the markers and regions (as markers).
//! REAPER positions are seconds: they become beats through the project's tempo map.
//!
//! REAPER tracks hold both MIDI and audio: a track gets the kind of its items (MIDI wins), and
//! the items of the other kind, or of a folder track, go on an extra track next to it.
//!
//! Not brought over, each reported in [`Import::warnings`]: effects and instruments (the
//! plugins found are named), envelopes, muted items, other takes than the active one, play
//! rates, reversed sections, external MIDI files and the looping of audio items. Instrument
//! tracks get [`ImportOptions::instrument`].
//!
//! Like the MIDI import this never touches the project: it returns the [`Command`]s that add
//! the file's contents, built against a scratch copy so their ids line up when the caller runs
//! them as one `Session::execute_batch` (one undo step).

use crate::{io_err, Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use studio_core::{apply, Beats, Command, Id, NoteSpec, Project, TempoChange, TrackKind};

/// The file extension.
pub const EXTENSION: &str = "rpp";

/// At most this many repeats per looped item.
const MAX_PASSES: usize = 4096;

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct ImportOptions {
    /// Where relative media paths resolve: the folder of the `.rpp` file.
    pub base_dir: Option<PathBuf>,
    /// Where the clips start, in beats.
    pub at: Beats,
    /// Take the project's name, tempo, tempo changes, time signature, loop, markers and master
    /// volume (default: when the project is empty and importing at beat 0).
    pub whole_project: Option<bool>,
    /// Instrument for the instrument tracks, whose REAPER plugins are not brought over
    /// (default `synth.poly`, else the first registered synth; an empty string for none).
    pub instrument: Option<String>,
}

/// What an import will do: the commands, and a summary for the caller to report.
#[derive(Debug, Clone, Serialize)]
pub struct Import {
    pub commands: Vec<Command>,
    /// The project's name: its file name without the extension (none from bytes alone).
    pub name: Option<String>,
    /// The REAPER version that saved it, e.g. "REAPER 7.22/linux-x86_64".
    pub application: Option<String>,
    pub tempo_bpm: Option<f64>,
    pub tracks: usize,
    pub clips: usize,
    pub notes: usize,
    /// The media files the audio clips play, as absolute paths where the folder is known.
    pub audio_files: Vec<PathBuf>,
    /// Plugins the project uses, as REAPER names them: "VST3i: Serum (Xfer Records)".
    pub plugins: Vec<String>,
    /// What could not be brought over, one line each.
    pub warnings: Vec<String>,
    pub length_beats: Beats,
}

fn invalid(reason: impl Into<String>) -> Error {
    Error::Invalid {
        path: "reaper project".into(),
        reason: reason.into(),
    }
}

// ---------------------------------------------------------------------------------------------
// The chunk format
// ---------------------------------------------------------------------------------------------

/// One `<TAG args ...>` chunk and what is in it, in file order.
#[derive(Debug, Default)]
struct Block {
    tag: String,
    args: Vec<String>,
    entries: Vec<Entry>,
}

#[derive(Debug)]
enum Entry {
    Line(Vec<String>),
    Block(Block),
}

/// A line's tokens: whitespace-separated, or quoted with `"`, `'` or `` ` `` (REAPER picks a
/// quote the string does not hold).
fn tokens(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut chars = line.chars().peekable();
    loop {
        while chars.peek().is_some_and(|c| c.is_whitespace()) {
            chars.next();
        }
        let Some(c) = chars.next() else { break };
        let mut t = String::new();
        if matches!(c, '"' | '\'' | '`') {
            for d in chars.by_ref() {
                if d == c {
                    break;
                }
                t.push(d);
            }
        } else {
            t.push(c);
            while let Some(&d) = chars.peek() {
                if d.is_whitespace() {
                    break;
                }
                t.push(d);
                chars.next();
            }
        }
        out.push(t);
    }
    out
}

fn parse(text: &str) -> Result<Block> {
    let mut stack: Vec<Block> = Vec::new();
    for (n, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix('<') {
            let mut t = tokens(rest);
            if t.is_empty() {
                return Err(invalid(format!("line {}: a chunk without a name", n + 1)));
            }
            let tag = t.remove(0);
            if stack.is_empty() && tag != "REAPER_PROJECT" {
                return Err(invalid("not a REAPER project (no <REAPER_PROJECT)"));
            }
            stack.push(Block {
                tag,
                args: t,
                entries: Vec::new(),
            });
        } else if line == ">" {
            let b = stack
                .pop()
                .ok_or_else(|| invalid(format!("line {}: '>' closes nothing", n + 1)))?;
            match stack.last_mut() {
                Some(parent) => parent.entries.push(Entry::Block(b)),
                None => return Ok(b),
            }
        } else if let Some(top) = stack.last_mut() {
            top.entries.push(Entry::Line(tokens(line)));
        } else {
            return Err(invalid("not a REAPER project (no <REAPER_PROJECT)"));
        }
    }
    Err(invalid(if stack.is_empty() {
        "not a REAPER project (empty)"
    } else {
        "the file ends inside a chunk"
    }))
}

impl Block {
    fn lines(&self) -> impl Iterator<Item = &[String]> {
        self.entries.iter().filter_map(|e| match e {
            Entry::Line(t) if !t.is_empty() => Some(t.as_slice()),
            _ => None,
        })
    }

    /// The arguments of the first line starting with `key`.
    fn line(&self, key: &str) -> Option<&[String]> {
        self.lines().find(|t| t[0] == key).map(|t| &t[1..])
    }

    fn num(&self, key: &str, i: usize) -> Option<f64> {
        num(self.line(key)?, i)
    }

    fn blocks<'a>(&'a self, tag: &'a str) -> impl Iterator<Item = &'a Block> + 'a {
        self.entries.iter().filter_map(move |e| match e {
            Entry::Block(b) if b.tag == tag => Some(b),
            _ => None,
        })
    }

    fn block(&self, tag: &str) -> Option<&Block> {
        self.entries.iter().find_map(|e| match e {
            Entry::Block(b) if b.tag == tag => Some(b),
            _ => None,
        })
    }
}

fn num(args: &[String], i: usize) -> Option<f64> {
    args.get(i)?
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
}

// ---------------------------------------------------------------------------------------------
// Values
// ---------------------------------------------------------------------------------------------

fn linear_to_db(v: f64) -> f32 {
    if v <= 0.0 {
        -144.0
    } else {
        (20.0 * v.log10()).clamp(-144.0, 24.0) as f32
    }
}

/// A REAPER colour (`PEAKCOL`, marker colours): `0x01bbggrr`, the high bit saying it is set.
fn color(v: f64) -> Option<String> {
    let v = v as i64;
    if v & 0x0100_0000 == 0 {
        return None;
    }
    let (r, g, b) = (v & 0xff, (v >> 8) & 0xff, (v >> 16) & 0xff);
    Some(format!("#{r:02x}{g:02x}{b:02x}"))
}

/// The pieces an item `len` long plays, when its content starts at `start` and, when it loops,
/// repeats `0..src`: (item-local start, end, content position at that start).
fn passes(len: f64, start: f64, looped: Option<f64>) -> Vec<(f64, f64, f64)> {
    let Some(src) = looped.filter(|s| *s > 1e-6) else {
        return vec![(0.0, len, start)];
    };
    let mut out = Vec::new();
    let (mut t, mut c) = (0.0, start.rem_euclid(src));
    while t < len - 1e-9 && out.len() < MAX_PASSES {
        let span = (src - c).min(len - t);
        out.push((t, t + span, c));
        t += span;
        c = 0.0;
    }
    out
}

/// A media path as the file gives it, made absolute against `base_dir`; and whether it exists.
fn media_path(file: &str, base_dir: Option<&Path>) -> (PathBuf, bool) {
    let b = file.as_bytes();
    let windows_abs = b.len() > 2 && b[0].is_ascii_alphabetic() && b[1] == b':';
    let p = if windows_abs || file.starts_with("\\\\") {
        PathBuf::from(file)
    } else {
        PathBuf::from(file.replace('\\', "/"))
    };
    let full = match base_dir {
        Some(dir) if p.is_relative() && !windows_abs => dir.join(&p),
        _ => p,
    };
    let exists = full.exists();
    (full, exists)
}

// ---------------------------------------------------------------------------------------------
// Import
// ---------------------------------------------------------------------------------------------

/// What an item becomes: notes, or a stretch of a media file (all in beats).
enum Content {
    Midi(Vec<NoteSpec>),
    Audio {
        source: String,
        offset_seconds: f64,
        gain_db: f32,
        fade_in: f64,
        fade_out: f64,
    },
}

struct Piece {
    start: f64,
    length: f64,
    name: Option<String>,
    content: Content,
}

#[derive(Default)]
struct Counts {
    muted: usize,
    takes: usize,
    rate: usize,
    reversed: usize,
    external_midi: usize,
    looped_audio: usize,
    envelopes: usize,
    missing: Vec<String>,
}

/// The MIDI notes of a source's in-project data: (pitch, start, length, velocity) in quarter
/// notes, and the source's length in quarter notes.
fn midi_source(src: &Block) -> Option<(Vec<(u8, f64, f64, f32)>, f64)> {
    let hasdata = src.line("HASDATA")?;
    if num(hasdata, 0) != Some(1.0) {
        return None;
    }
    let ppq = num(hasdata, 1).filter(|p| *p > 0.0).unwrap_or(960.0);
    let mut tick: f64 = 0.0;
    let mut open: BTreeMap<(u8, u8), VecDeque<(f64, u8)>> = BTreeMap::new();
    let mut notes = Vec::new();
    for e in &src.entries {
        let (kind, args) = match e {
            Entry::Line(t) if !t.is_empty() => (t[0].as_str(), &t[1..]),
            Entry::Block(b) => (b.tag.as_str(), b.args.as_slice()),
            _ => continue,
        };
        // E/e: an event (e selected), Em/em muted; X/x: a long event (sysex, text).
        if !matches!(kind, "E" | "e" | "Em" | "em" | "X" | "x" | "Xm" | "xm") {
            continue;
        }
        tick += num(args, 0).unwrap_or(0.0).max(0.0);
        if !kind.starts_with(['E', 'e']) || kind.ends_with('m') {
            continue;
        }
        let byte = |i: usize| args.get(i).and_then(|b| u8::from_str_radix(b, 16).ok());
        let (Some(status), Some(key), Some(vel)) = (byte(1), byte(2), byte(3)) else {
            continue;
        };
        let (kind, ch, key) = (status & 0xf0, status & 0x0f, key & 0x7f);
        if kind == 0x90 && vel > 0 {
            open.entry((ch, key)).or_default().push_back((tick, vel));
        } else if kind == 0x80 || kind == 0x90 {
            if let Some((on, v)) = open.get_mut(&(ch, key)).and_then(VecDeque::pop_front) {
                notes.push((key, on, tick, v));
            }
        }
    }
    for ((_, key), ons) in open {
        for (on, v) in ons {
            notes.push((key, on, tick.max(on + 1.0), v));
        }
    }
    let notes = notes
        .into_iter()
        .map(|(key, on, off, v)| {
            (
                key,
                on / ppq,
                ((off - on) / ppq).max(1.0 / 64.0),
                (v as f32 / 127.0).clamp(0.0, 1.0),
            )
        })
        .collect();
    Some((notes, tick / ppq))
}

/// An `<ITEM>`'s active take as a clip (or several, when a MIDI item loops).
fn item(
    it: &Block,
    tm: &Project,
    opts: &ImportOptions,
    counts: &mut Counts,
    audio_files: &mut Vec<PathBuf>,
) -> Vec<Piece> {
    let (Some(pos), Some(len)) = (it.num("POSITION", 0), it.num("LENGTH", 0)) else {
        return Vec::new();
    };
    if len <= 0.0 {
        return Vec::new();
    }
    if it.num("MUTE", 0) == Some(1.0) {
        counts.muted += 1;
        return Vec::new();
    }
    let looped = it.num("LOOP", 0) == Some(1.0);
    // The takes: what comes before the first TAKE line, then one per TAKE line.
    let mut takes: Vec<(bool, Vec<&Entry>)> = vec![(false, Vec::new())];
    for e in &it.entries {
        if let Entry::Line(t) = e {
            if t.first().is_some_and(|k| k == "TAKE") {
                takes.push((t.get(1).is_some_and(|s| s == "SEL"), Vec::new()));
                continue;
            }
        }
        takes.last_mut().expect("one at least").1.push(e);
    }
    if takes.len() > 1 {
        counts.takes += 1;
    }
    let active = takes.iter().position(|t| t.0).unwrap_or(0);
    let take = &takes[active].1;
    let line = |key: &str| {
        take.iter().find_map(|e| match e {
            Entry::Line(t) if t.first().is_some_and(|k| k == key) => Some(&t[1..]),
            _ => None,
        })
    };
    let name = line("NAME")
        .and_then(|a| a.first())
        .map(|n| n.trim().to_string())
        .filter(|n| !n.is_empty());
    let soffs = line("SOFFS").and_then(|a| num(a, 0)).unwrap_or(0.0);
    let gain = line("VOLPAN").and_then(|a| num(a, 0)).unwrap_or(1.0);
    let rate = line("PLAYRATE").and_then(|a| num(a, 0)).unwrap_or(1.0);
    if (rate - 1.0).abs() > 1e-6 {
        counts.rate += 1;
    }
    let Some(mut src) = take.iter().find_map(|e| match e {
        Entry::Block(b) if b.tag == "SOURCE" => Some(b),
        _ => None,
    }) else {
        return Vec::new();
    };
    let mut offset = soffs;
    // A section of a file: its start adds to the offset.
    for _ in 0..8 {
        if src.args.first().map(String::as_str) != Some("SECTION") {
            break;
        }
        offset += src.num("STARTPOS", 0).unwrap_or(0.0);
        if src.num("MODE", 0).is_some_and(|m| (m as i64) & 2 != 0) {
            counts.reversed += 1;
        }
        match src.block("SOURCE") {
            Some(inner) => src = inner,
            None => return Vec::new(),
        }
    }
    let b0 = tm.seconds_to_beats(pos);
    let b1 = tm.seconds_to_beats(pos + len);
    let length = b1 - b0;
    if length <= 1e-9 {
        return Vec::new();
    }
    let kind = src.args.first().map(String::as_str).unwrap_or("");
    if kind == "MIDI" {
        let Some((content, src_len)) = midi_source(src) else {
            counts.external_midi += 1;
            return Vec::new();
        };
        let start = tm.seconds_to_beats(pos + soffs) - b0;
        let mut notes = Vec::new();
        for (t0, t1, c0) in passes(length, start, looped.then_some(src_len)) {
            let c1 = c0 + (t1 - t0);
            for &(pitch, time, dur, velocity) in &content {
                if time < c0 - 1e-9 || time >= c1 - 1e-9 {
                    continue;
                }
                let s = t0 + (time - c0);
                let l = dur.min(t1 - s);
                if l > 1e-9 {
                    notes.push(NoteSpec {
                        pitch,
                        start: s,
                        length: l,
                        velocity,
                    });
                }
            }
        }
        return vec![Piece {
            start: b0,
            length,
            name,
            content: Content::Midi(notes),
        }];
    }
    let Some(file) = src
        .line("FILE")
        .and_then(|a| a.first())
        .filter(|f| !f.trim().is_empty())
    else {
        return Vec::new();
    };
    let (path, exists) = media_path(file.trim(), opts.base_dir.as_deref());
    let source = path.to_string_lossy().into_owned();
    if !exists && !counts.missing.contains(&source) {
        counts.missing.push(source.clone());
    }
    if !audio_files.contains(&path) {
        audio_files.push(path);
    }
    if looped {
        counts.looped_audio += 1;
    }
    let fade = |key: &str| it.num(key, 1).filter(|f| *f > 1e-6).unwrap_or(0.0).min(len);
    let (fi, fo) = (fade("FADEIN"), fade("FADEOUT"));
    vec![Piece {
        start: b0,
        length,
        name,
        content: Content::Audio {
            source,
            offset_seconds: offset.max(0.0),
            gain_db: linear_to_db(gain),
            fade_in: if fi > 0.0 {
                tm.seconds_to_beats(pos + fi) - b0
            } else {
                0.0
            },
            fade_out: if fo > 0.0 {
                b1 - tm.seconds_to_beats(pos + len - fo)
            } else {
                0.0
            },
        },
    }]
}

/// The plugins of an `<FXCHAIN>` (or `<MASTERFXLIST>`), by REAPER's names.
fn fx_names(chain: Option<&Block>) -> Vec<String> {
    let mut out = Vec::new();
    for e in chain.into_iter().flat_map(|c| c.entries.iter()) {
        let Entry::Block(b) = e else { continue };
        let name = match b.tag.as_str() {
            "VST" | "CLAP" | "AU" | "DX" | "LV2" => b.args.first().cloned(),
            "JS" => b.args.first().map(|p| format!("JS: {p}")),
            "VIDEO_EFFECT" => Some("Video processor".into()),
            _ => None,
        };
        if let Some(n) = name.filter(|n| !n.is_empty()) {
            if !out.contains(&n) {
                out.push(n);
            }
        }
    }
    out
}

fn is_instrument_fx(name: &str) -> bool {
    name.split(':')
        .next()
        .is_some_and(|f| f.ends_with('i') && !f.contains(' '))
}

struct TrackIn<'a> {
    block: &'a Block,
    name: String,
    folder_delta: i64,
    pieces: Vec<Piece>,
    fx: Vec<String>,
    /// Receives: (source track index, level dB, pre-fader).
    receives: Vec<(usize, f32, bool)>,
}

/// Reads a REAPER project into commands that add it to `project`.
pub fn import(project: &Project, bytes: &[u8], opts: &ImportOptions) -> Result<Import> {
    import_named(project, bytes, opts, None)
}

fn import_named(
    project: &Project,
    bytes: &[u8],
    opts: &ImportOptions,
    name: Option<String>,
) -> Result<Import> {
    let text = String::from_utf8_lossy(bytes);
    let text = text.trim_start_matches('\u{feff}');
    let root = parse(text)?;
    let application = root
        .args
        .get(1)
        .map(|v| format!("REAPER {v}"))
        .filter(|_| root.args.len() > 1);

    let whole = opts
        .whole_project
        .unwrap_or(opts.at == 0.0 && project.tracks.is_empty() && project.clips.is_empty());
    let mut warnings: Vec<String> = Vec::new();
    let mut plugins: Vec<String> = Vec::new();
    let at = opts.at.max(0.0);

    // The tempo map: the header's tempo, then the tempo envelope's points (seconds) as steps.
    let header_tempo = root.line("TEMPO");
    let file_bpm = header_tempo
        .and_then(|t| num(t, 0))
        .filter(|b| (10.0..=1000.0).contains(b));
    let time_sig = header_tempo.and_then(|t| {
        let n = num(t, 1)? as i64;
        let d = num(t, 2)? as i64;
        (1..=99).contains(&n).then_some(())?;
        matches!(d, 1 | 2 | 4 | 8 | 16 | 32).then_some((n as u8, d as u8))
    });
    let mut tm = Project {
        tempo_bpm: file_bpm.unwrap_or(project.tempo_bpm),
        tempo_changes: if file_bpm.is_some() {
            Vec::new()
        } else {
            project.tempo_changes.clone()
        },
        ..Project::default()
    };
    if let Some(env) = root.block("TEMPOENVEX").filter(|_| file_bpm.is_some()) {
        let mut points: Vec<(f64, f64, i64)> = env
            .lines()
            .filter(|t| t[0] == "PT")
            .filter_map(|t| {
                let bpm = num(&t[1..], 1).filter(|b| (10.0..=1000.0).contains(b))?;
                Some((num(&t[1..], 0)?, bpm, num(&t[1..], 2).unwrap_or(1.0) as i64))
            })
            .collect();
        points.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut ramps = false;
        for (i, &(t, bpm, shape)) in points.iter().enumerate() {
            if shape == 0 && points.get(i + 1).is_some_and(|n| (n.1 - bpm).abs() > 1e-6) {
                ramps = true;
            }
            if t <= 1e-9 {
                tm.tempo_bpm = bpm;
                continue;
            }
            let beat = tm.seconds_to_beats(t);
            let now = tm
                .tempo_changes
                .last()
                .map_or(tm.tempo_bpm, |c: &TempoChange| c.bpm);
            if (now - bpm).abs() > 1e-9 {
                tm.tempo_changes.push(TempoChange { beat, bpm });
            }
        }
        if ramps {
            warnings.push("tempo ramps are imported as steps at their points".into());
        }
    }
    let tempo_bpm = file_bpm.map(|_| tm.tempo_bpm);

    let mut scratch = project.clone();
    let mut commands = Vec::new();
    let mut run = |scratch: &mut Project, cmd: Command| -> Result<Vec<Id>> {
        let out = apply(scratch, &cmd).map_err(|e| invalid(e.to_string()))?;
        commands.push(cmd);
        Ok(out.created)
    };

    if whole {
        if let Some(name) = &name {
            run(&mut scratch, Command::SetProjectName { name: name.clone() })?;
        }
        if tempo_bpm.is_some() {
            run(&mut scratch, Command::SetTempo { bpm: tm.tempo_bpm })?;
            for c in &tm.tempo_changes {
                run(
                    &mut scratch,
                    Command::AddTempoChange {
                        beat: c.beat + at,
                        bpm: c.bpm,
                    },
                )?;
            }
        }
        if let Some((numerator, denominator)) = time_sig {
            run(
                &mut scratch,
                Command::SetTimeSignature {
                    numerator,
                    denominator,
                },
            )?;
        }
        if let Some(v) = root.num("MASTER_VOLUME", 0) {
            let volume_db = linear_to_db(v);
            if volume_db.abs() > 0.01 {
                run(&mut scratch, Command::SetMasterVolume { volume_db })?;
            }
        }
    }

    // Tracks and their items.
    let mut counts = Counts::default();
    let mut audio_files: Vec<PathBuf> = Vec::new();
    let mut tracks: Vec<TrackIn> = Vec::new();
    for b in root.blocks("TRACK") {
        counts.envelopes += b
            .entries
            .iter()
            .filter(|e| {
                matches!(e, Entry::Block(e) if e.tag.ends_with("ENV") || e.tag.ends_with("ENV2") || e.tag == "PARMENV")
            })
            .count();
        let pieces = b
            .blocks("ITEM")
            .flat_map(|it| item(it, &tm, opts, &mut counts, &mut audio_files))
            .collect();
        let receives = b
            .lines()
            .filter(|t| t[0] == "AUXRECV")
            .filter_map(|t| {
                let src = num(&t[1..], 0)?;
                let mode = num(&t[1..], 1).unwrap_or(0.0);
                let vol = num(&t[1..], 2).unwrap_or(1.0);
                let muted = num(&t[1..], 4) == Some(1.0);
                (src >= 0.0 && !muted).then_some((src as usize, linear_to_db(vol), mode != 0.0))
            })
            .collect();
        let fx = fx_names(b.block("FXCHAIN"));
        for f in &fx {
            if !f.starts_with("JS:") && !plugins.contains(f) {
                plugins.push(f.clone());
            }
        }
        tracks.push(TrackIn {
            block: b,
            name: b
                .line("NAME")
                .and_then(|a| a.first())
                .map(|n| n.trim().to_string())
                .unwrap_or_default(),
            folder_delta: b.num("ISBUS", 1).unwrap_or(0.0) as i64,
            pieces,
            fx,
            receives,
        });
    }
    let master_fx = fx_names(root.block("MASTERFXLIST"));
    for f in &master_fx {
        if !f.starts_with("JS:") && !plugins.contains(f) {
            plugins.push(f.clone());
        }
    }

    let instrument = match &opts.instrument {
        Some(k) if k.is_empty() => None,
        Some(k) => Some(k.clone()),
        None => crate::midi::default_instrument(&["synth.poly"]),
    };
    // Each REAPER track's main track, and where its MIDI and audio clips go.
    let mut main: Vec<Id> = Vec::new();
    let mut midi_on: Vec<Option<Id>> = Vec::new();
    let mut audio_on: Vec<Option<Id>> = Vec::new();
    let mut folders: Vec<Id> = Vec::new();
    let mut created = 0;
    let mut has_instrument = false;
    for (i, t) in tracks.iter().enumerate() {
        let has_midi = t
            .pieces
            .iter()
            .any(|p| matches!(p.content, Content::Midi(_)));
        let has_audio = t
            .pieces
            .iter()
            .any(|p| matches!(p.content, Content::Audio { .. }));
        let kind = if t.folder_delta >= 1 {
            TrackKind::Group
        } else if has_midi {
            TrackKind::Instrument
        } else if has_audio {
            TrackKind::Audio
        } else if !t.receives.is_empty() {
            TrackKind::Return
        } else if t.fx.iter().any(|f| is_instrument_fx(f)) {
            TrackKind::Instrument
        } else {
            TrackKind::Audio
        };
        let name = if t.name.is_empty() {
            format!("Track {}", i + 1)
        } else {
            t.name.clone()
        };
        let parent = folders.last().copied();
        // Items of the other kind (or on a folder) go on a track of their own next to it, in
        // the folder.
        let mut specs = vec![(name.clone(), kind)];
        if has_midi && kind != TrackKind::Instrument {
            specs.push((format!("{name} (MIDI)"), TrackKind::Instrument));
        }
        if has_audio && kind != TrackKind::Audio {
            specs.push((format!("{name} (audio)"), TrackKind::Audio));
        }
        let mut made: Vec<(Id, TrackKind)> = Vec::new();
        for (j, (n, k)) in specs.into_iter().enumerate() {
            let id = run(
                &mut scratch,
                Command::AddTrack {
                    name: n,
                    kind: k,
                    color: t.block.num("PEAKCOL", 0).and_then(color),
                    index: None,
                },
            )?[0];
            created += 1;
            let group = if j > 0 && kind == TrackKind::Group {
                made.first().map(|m| m.0)
            } else {
                parent
            };
            if let Some(g) = group.filter(|_| k != TrackKind::Return) {
                run(
                    &mut scratch,
                    Command::SetTrackGroup {
                        track: id,
                        group: Some(g),
                    },
                )?;
            }
            if let (TrackKind::Instrument, Some(ik)) = (k, &instrument) {
                has_instrument = true;
                run(
                    &mut scratch,
                    Command::SetInstrument {
                        track: id,
                        kind: ik.clone(),
                        name: None,
                    },
                )?;
            }
            made.push((id, k));
        }
        let id = made[0].0;
        main.push(id);
        if kind == TrackKind::Group {
            folders.push(id);
        }
        let of = |want: TrackKind| made.iter().find(|m| m.1 == want).map(|m| m.0);
        let (m, a) = (of(TrackKind::Instrument), of(TrackKind::Audio));
        midi_on.push(m);
        audio_on.push(a);
        // A folder closes after this track: -1 one level, -2 two, ...
        if t.folder_delta < 0 {
            for _ in 0..(-t.folder_delta) {
                folders.pop();
            }
        }
        // Mixer.
        if let Some(vp) = t.block.line("VOLPAN") {
            if let Some(v) = num(vp, 0) {
                let volume_db = linear_to_db(v);
                if volume_db.abs() > 0.01 {
                    run(
                        &mut scratch,
                        Command::SetTrackVolume {
                            track: id,
                            volume_db,
                        },
                    )?;
                }
            }
            if let Some(pan) = num(vp, 1).map(|p| p.clamp(-1.0, 1.0) as f32) {
                if pan.abs() > 1e-4 {
                    run(&mut scratch, Command::SetTrackPan { track: id, pan })?;
                }
            }
        }
        if t.block.num("MUTESOLO", 0) == Some(1.0) {
            run(
                &mut scratch,
                Command::SetTrackMute {
                    track: id,
                    mute: true,
                },
            )?;
        }
        if t.block.num("MUTESOLO", 1).is_some_and(|s| s > 0.0) {
            run(
                &mut scratch,
                Command::SetTrackSolo {
                    track: id,
                    solo: true,
                },
            )?;
        }
    }
    // Sends: a receive on a return track is a send from its source.
    let mut lost_receives = 0;
    for (i, t) in tracks.iter().enumerate() {
        for &(src, level_db, pre_fader) in &t.receives {
            let (Some(&from), target) = (main.get(src), main[i]) else {
                continue;
            };
            let cmd = Command::SetSend {
                track: from,
                target,
                level_db,
                pre_fader,
            };
            if scratch.track(target).map(|t| t.kind) == Some(TrackKind::Return)
                && apply(&mut scratch.clone(), &cmd).is_ok()
            {
                run(&mut scratch, cmd)?;
            } else {
                lost_receives += 1;
            }
        }
    }

    // Clips.
    let mut clips = 0;
    let mut notes_total = 0;
    let mut length_beats: Beats = 0.0;
    for (i, t) in tracks.iter().enumerate() {
        for p in &t.pieces {
            let start = p.start + at;
            if start < 0.0 {
                continue;
            }
            match &p.content {
                Content::Midi(notes) => {
                    let Some(track) = midi_on[i] else { continue };
                    let clip = run(
                        &mut scratch,
                        Command::AddMidiClip {
                            track,
                            start,
                            length: p.length,
                            name: p.name.clone(),
                        },
                    )?[0];
                    if !notes.is_empty() {
                        notes_total += notes.len();
                        run(
                            &mut scratch,
                            Command::AddNotes {
                                clip,
                                notes: notes.clone(),
                            },
                        )?;
                    }
                }
                Content::Audio {
                    source,
                    offset_seconds,
                    gain_db,
                    fade_in,
                    fade_out,
                } => {
                    let Some(track) = audio_on[i] else { continue };
                    let clip = run(
                        &mut scratch,
                        Command::AddAudioClip {
                            track,
                            start,
                            length: p.length,
                            source: source.clone(),
                            name: p.name.clone(),
                        },
                    )?[0];
                    run(
                        &mut scratch,
                        Command::SetAudioClip {
                            clip,
                            offset_seconds: Some(*offset_seconds),
                            gain_db: (gain_db.abs() > 0.01).then_some(*gain_db),
                            fade_in_beats: (*fade_in > 1e-9).then_some(fade_in.min(p.length)),
                            fade_out_beats: (*fade_out > 1e-9).then_some(fade_out.min(p.length)),
                        },
                    )?;
                }
            }
            clips += 1;
            length_beats = length_beats.max(start + p.length);
        }
    }

    if whole {
        // Markers, and regions by their start (a region's end repeats its number).
        let mut regions_seen: Vec<String> = Vec::new();
        for m in root.lines().filter(|t| t[0] == "MARKER") {
            let a = &m[1..];
            let Some(pos) = num(a, 1) else { continue };
            let flags = num(a, 3).unwrap_or(0.0) as i64;
            if flags & 1 != 0 {
                let idx = a.first().cloned().unwrap_or_default();
                if regions_seen.contains(&idx) {
                    continue;
                }
                regions_seen.push(idx);
            }
            let name = a
                .get(2)
                .map(|n| n.trim().to_string())
                .filter(|n| !n.is_empty());
            run(
                &mut scratch,
                Command::AddMarker {
                    beat: tm.seconds_to_beats(pos.max(0.0)) + at,
                    name,
                    color: num(a, 4).and_then(color),
                },
            )?;
        }
        let selection = root.line("SELECTION");
        if let (Some(1.0), Some(a), Some(b)) = (
            root.num("LOOP", 0),
            selection.and_then(|s| num(s, 0)),
            selection.and_then(|s| num(s, 1)),
        ) {
            let (a, b) = (tm.seconds_to_beats(a) + at, tm.seconds_to_beats(b) + at);
            if b > a + 1e-9 && a >= 0.0 {
                run(
                    &mut scratch,
                    Command::SetLoopRegion {
                        region: Some((a, b)),
                    },
                )?;
            }
        }
    }

    for t in &tracks {
        if !t.fx.is_empty() {
            let name = if t.name.is_empty() {
                "a track"
            } else {
                &t.name
            };
            warnings.push(format!(
                "effects on {name:?} are not imported: {}",
                t.fx.join(", ")
            ));
        }
    }
    if !master_fx.is_empty() {
        warnings.push(format!(
            "effects on the master are not imported: {}",
            master_fx.join(", ")
        ));
    }
    let c = &counts;
    for (n, what) in [
        (c.muted, "muted item(s) are left out"),
        (
            c.takes,
            "item(s) have several takes; only the active one is imported",
        ),
        (
            c.rate,
            "item(s) play at another rate in REAPER; they play at their own speed",
        ),
        (c.reversed, "reversed item(s) play forwards"),
        (
            c.external_midi,
            "MIDI item(s) play a MIDI file instead of in-project data; left out",
        ),
        (c.looped_audio, "looped audio item(s) play their file once"),
        (c.envelopes, "envelope(s) (automation) are not imported"),
        (
            lost_receives,
            "receive(s) on tracks that are not plain returns are left out",
        ),
    ] {
        if n > 0 {
            warnings.push(format!("{n} {what}"));
        }
    }
    for m in &c.missing {
        warnings.push(format!("media file {m:?} is not on disk"));
    }
    if has_instrument {
        warnings.push(format!(
            "instrument tracks play {} instead of their REAPER instruments",
            instrument.as_deref().unwrap_or_default()
        ));
    }

    Ok(Import {
        commands,
        name,
        application,
        tempo_bpm,
        tracks: created,
        clips,
        notes: notes_total,
        audio_files,
        plugins,
        warnings,
        length_beats,
    })
}

/// [`import`] from a file; relative media paths resolve against its folder unless
/// `opts.base_dir` says otherwise, and the project's name is the file's.
pub fn import_file(project: &Project, path: &Path, opts: &ImportOptions) -> Result<Import> {
    let bytes = std::fs::read(path).map_err(io_err(path))?;
    let mut opts = opts.clone();
    if opts.base_dir.is_none() {
        opts.base_dir = path.parent().map(Path::to_path_buf);
    }
    let name = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty());
    import_named(project, &bytes, &opts, name).map_err(|e| match e {
        Error::Invalid { reason, .. } => Error::Invalid {
            path: path.to_path_buf(),
            reason,
        },
        e => e,
    })
}

/// Opens a REAPER project as a new project: the import run on an empty project.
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
    Ok((project, import))
}

#[cfg(test)]
mod tests {
    use super::*;
    use studio_core::{Clip, ClipContent, Track};

    const SONG: &str = include_str!("../fixtures/rpp/song.rpp");

    fn opts() -> ImportOptions {
        ImportOptions {
            base_dir: Some(PathBuf::from("/music/song")),
            instrument: Some(String::new()),
            ..Default::default()
        }
    }

    fn run(import: &Import) -> Project {
        let mut p = Project::default();
        for c in &import.commands {
            apply(&mut p, c).unwrap();
        }
        p
    }

    fn track<'a>(p: &'a Project, name: &str) -> &'a Track {
        p.tracks.iter().find(|t| t.name == name).unwrap()
    }

    fn clips_of<'a>(p: &'a Project, name: &str) -> Vec<&'a Clip> {
        let id = track(p, name).id;
        let mut c: Vec<_> = p.clips.iter().filter(|c| c.track == id).collect();
        c.sort_by(|a, b| a.start.total_cmp(&b.start));
        c
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6
    }

    #[test]
    fn tokens_take_any_quote() {
        assert_eq!(
            tokens(r#"MARKER 2 4 "Verse one" 1 'it''s' `a "b"`"#),
            ["MARKER", "2", "4", "Verse one", "1", "it", "s", "a \"b\""]
        );
    }

    #[test]
    fn tempo_map_time_signature_markers_and_loop() {
        let im = import(&Project::default(), SONG.as_bytes(), &opts()).unwrap();
        assert_eq!(im.application.as_deref(), Some("REAPER 7.22/linux-x86_64"));
        assert_eq!(im.tempo_bpm, Some(120.0));
        let p = run(&im);
        assert_eq!(p.tempo_bpm, 120.0);
        // 8 s at 120 BPM is beat 16.
        assert_eq!(p.tempo_changes.len(), 1);
        assert!(close(p.tempo_changes[0].beat, 16.0) && p.tempo_changes[0].bpm == 90.0);
        assert_eq!(p.time_signature, (6, 8));
        // Markers and the region's start; 12 s is 16 beats then 4 s at 90 BPM.
        let m: Vec<_> = p
            .markers
            .iter()
            .map(|m| (m.beat, m.name.as_str(), m.color.as_str()))
            .collect();
        assert_eq!(
            m,
            [
                (0.0, "Intro", ""),
                (8.0, "Verse", "#ff0000"),
                (22.0, "Out", "")
            ]
        );
        let (a, b) = p.loop_region.unwrap();
        assert!(close(a, 4.0) && close(b, 12.0));
        assert!((p.master.volume_db + 6.02).abs() < 0.01);
    }

    #[test]
    fn tracks_folders_returns_and_mixer() {
        let im = import(&Project::default(), SONG.as_bytes(), &opts()).unwrap();
        let p = run(&im);
        let kinds: Vec<_> = p.tracks.iter().map(|t| (t.name.as_str(), t.kind)).collect();
        assert_eq!(
            kinds,
            [
                ("Drums", TrackKind::Group),
                ("Kick", TrackKind::Audio),
                ("Bass", TrackKind::Instrument),
                ("Bass (audio)", TrackKind::Audio),
                ("Verb", TrackKind::Return),
            ]
        );
        assert_eq!(im.tracks, 5);
        let drums = track(&p, "Drums").id;
        let kick = track(&p, "Kick");
        assert_eq!(kick.group, Some(drums));
        assert_eq!(kick.color, "#00ff80");
        assert!(kick.mute);
        assert!((kick.bus.volume_db + 6.02).abs() < 0.01);
        assert!((kick.bus.pan + 0.25).abs() < 1e-6);
        // The folder closed after Kick.
        assert_eq!(track(&p, "Bass").group, None);
        assert!(track(&p, "Bass").solo);
        let verb = track(&p, "Verb");
        assert!((verb.bus.volume_db + 3.1).abs() < 0.01);
        let bass = track(&p, "Bass");
        assert_eq!(bass.sends.len(), 1);
        assert_eq!(bass.sends[0].target, verb.id);
        assert!((bass.sends[0].level_db + 6.02).abs() < 0.01);
        assert!(!bass.sends[0].pre_fader);
        assert_eq!(kick.sends.len(), 1);
        assert!(kick.sends[0].pre_fader && kick.sends[0].level_db.abs() < 0.01);
    }

    #[test]
    fn midi_items_become_notes_in_beats() {
        let im = import(&Project::default(), SONG.as_bytes(), &opts()).unwrap();
        let p = run(&im);
        let c = clips_of(&p, "Bass");
        assert_eq!(c.len(), 1);
        assert_eq!(
            (c[0].start, c[0].length, c[0].name.as_str()),
            (0.0, 8.0, "riff")
        );
        let ClipContent::Midi { notes } = &c[0].content else {
            panic!("not midi")
        };
        let mut n: Vec<_> = notes.iter().map(|n| (n.start, n.length, n.pitch)).collect();
        n.sort_by(|a, b| a.0.total_cmp(&b.0));
        // A four-beat source looped over eight beats; the muted note is out.
        assert_eq!(
            n,
            [
                (0.0, 1.0, 36),
                (2.0, 0.5, 43),
                (4.0, 1.0, 36),
                (6.0, 0.5, 43)
            ]
        );
        assert!(notes.iter().any(|n| (n.velocity - 1.0).abs() < 1e-6));
        assert!(notes
            .iter()
            .any(|n| (n.velocity - 100.0 / 127.0).abs() < 1e-4));
        assert_eq!(im.notes, 4);
    }

    #[test]
    fn audio_items_seconds_to_beats_offsets_and_fades() {
        let im = import(&Project::default(), SONG.as_bytes(), &opts()).unwrap();
        let p = run(&im);
        let audio = |c: &Clip| match &c.content {
            ClipContent::Audio {
                source,
                offset_seconds,
                gain_db,
                fade_in_beats,
                fade_out_beats,
                ..
            } => (
                source.clone(),
                *offset_seconds,
                *gain_db,
                *fade_in_beats,
                *fade_out_beats,
            ),
            _ => panic!("not audio"),
        };
        let kick = clips_of(&p, "Kick");
        assert_eq!(kick.len(), 2, "the muted item is left out");
        // 1 s .. 3 s at 120 BPM.
        assert!(close(kick[0].start, 2.0) && close(kick[0].length, 4.0));
        let (src, off, gain, fi, fo) = audio(kick[0]);
        assert_eq!(src, "/music/song/Audio/kick.wav");
        assert!(close(off, 0.75));
        assert!((gain + 6.02).abs() < 0.01);
        assert!(close(fi, 0.5) && close(fo, 1.0));
        // 10 s is past the change to 90 BPM: 16 beats, then 2 s = 3 beats; 2 s more is 3 beats.
        assert!(close(kick[1].start, 19.0) && close(kick[1].length, 3.0));
        assert_eq!(kick[1].name, "loop section", "the selected take");
        let (src, off, _, _, _) = audio(kick[1]);
        assert_eq!(src, r"C:\Samples\loop.flac");
        assert!(close(off, 1.75), "SOFFS plus the section's start");
        let di = clips_of(&p, "Bass (audio)");
        assert!(close(di[0].start, 8.0));
        assert_eq!(im.clips, 4);
        assert!(close(im.length_beats, 22.0));
        assert_eq!(im.audio_files.len(), 3);
    }

    #[test]
    fn warnings_name_what_is_left_out() {
        let im = import(&Project::default(), SONG.as_bytes(), &opts()).unwrap();
        let all = im.warnings.join("\n");
        for want in [
            "VST3i: Serum (Xfer Records)",
            "JS: utility/volume",
            "VST: ReaVerbate (Cockos)",
            "JS: LOSER/masterLimiter",
            "1 muted item(s)",
            "1 item(s) have several takes",
            "1 item(s) play at another rate",
            "1 looped audio item(s)",
            "1 envelope(s)",
            "loop.flac",
        ] {
            assert!(all.contains(want), "no warning about {want:?} in\n{all}");
        }
        assert_eq!(
            im.plugins,
            ["VST3i: Serum (Xfer Records)", "VST: ReaVerbate (Cockos)"]
        );
    }

    #[test]
    fn open_names_the_project_and_adds_instruments() {
        let dir = std::env::temp_dir().join(format!("studio-rpp-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("Audio")).unwrap();
        std::fs::write(dir.join("Audio/kick.wav"), b"RIFF").unwrap();
        let file = dir.join("Night Drive.rpp");
        std::fs::write(&file, SONG).unwrap();
        let (p, im) = open(&file).unwrap();
        assert_eq!(p.name, "Night Drive");
        let ClipContent::Audio { source, .. } = &clips_of(&p, "Kick")[0].content else {
            panic!("not audio")
        };
        assert_eq!(Path::new(source), dir.join("Audio/kick.wav"));
        assert!(!im.warnings.iter().any(|w| w.contains("kick.wav")));
        assert!(track(&p, "Bass").instrument.is_some());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn imports_at_a_position_without_the_project_settings() {
        let mut base = Project::default();
        apply(
            &mut base,
            &Command::AddTrack {
                name: "Mine".into(),
                kind: TrackKind::Audio,
                color: None,
                index: None,
            },
        )
        .unwrap();
        let o = ImportOptions { at: 16.0, ..opts() };
        let im = import(&base, SONG.as_bytes(), &o).unwrap();
        let mut p = base.clone();
        for c in &im.commands {
            apply(&mut p, c).unwrap();
        }
        assert_eq!(p.tempo_bpm, base.tempo_bpm);
        assert!(p.markers.is_empty() && p.tempo_changes.is_empty());
        assert!(close(clips_of(&p, "Kick")[0].start, 18.0));
    }

    #[test]
    fn bad_input_is_an_error() {
        let p = Project::default();
        for bad in [
            "",
            "hello",
            "<SOMETHING_ELSE\n>",
            "<REAPER_PROJECT 0.1 \"7.0\"\n  <TRACK\n  >",
            ">",
        ] {
            assert!(import(&p, bad.as_bytes(), &opts()).is_err(), "{bad:?}");
        }
        assert!(import(&p, b"<REAPER_PROJECT 0.1\n>", &opts()).is_ok());
    }
}
