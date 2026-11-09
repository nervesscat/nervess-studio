//! MusicXML import (`.musicxml`/`.xml`, and compressed `.mxl`): a score from MuseScore,
//! Sibelius, Dorico or Finale becomes instrument tracks with MIDI clips, one track and one clip
//! per part. Pitches, durations, chords, voices (`backup`/`forward`), ties (merged into one
//! note), dynamics (as velocity) and grace notes (skipped) are read; the first time signature
//! and tempo (`<sound tempo>`) set the project's, the first key signature its key, later tempo marks become tempo changes, and
//! rehearsal marks become markers (into an empty project, or with `whole_project`). Only
//! `score-partwise` is read (what every notation program writes).
//!
//! Like the MIDI import it never touches the project: it returns the [`Command`]s for one
//! `Session::execute_batch` (one undo step).

use crate::{io_err, Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::Read;
use std::path::Path;
use studio_core::{apply, Beats, Command, Id, NoteSpec, Project, TrackKind};

/// The compressed form's extension.
pub const COMPRESSED_EXTENSION: &str = "mxl";

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct ImportOptions {
    /// Where the clips start, in beats.
    pub at: Beats,
    /// Take the score's title, time signature, tempo marks and rehearsal marks (default: when
    /// the project is empty and importing at beat 0).
    pub whole_project: Option<bool>,
    /// Instrument for the new tracks (default `synth.poly`, else the first registered synth;
    /// `Some("")` for none).
    pub instrument: Option<String>,
}

/// What an import will do: the commands, and a summary for the caller to report.
#[derive(Debug, Clone, Serialize)]
pub struct Import {
    pub commands: Vec<Command>,
    pub name: Option<String>,
    pub application: Option<String>,
    pub tempo_bpm: Option<f64>,
    pub tracks: usize,
    pub notes: usize,
    pub warnings: Vec<String>,
    pub length_beats: Beats,
}

fn invalid(reason: impl Into<String>) -> Error {
    Error::Invalid {
        path: "musicxml".into(),
        reason: reason.into(),
    }
}

/// The score's XML: the file itself, or the root file inside an `.mxl` zip.
fn score_text(bytes: &[u8]) -> Result<String> {
    if bytes.starts_with(b"PK") {
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes))
            .map_err(|e| invalid(format!("not an .mxl archive: {e}")))?;
        fn read(zip: &mut zip::ZipArchive<std::io::Cursor<&[u8]>>, name: &str) -> Option<String> {
            let mut f = zip.by_name(name).ok()?;
            let mut s = String::new();
            f.read_to_string(&mut s).ok()?;
            Some(s)
        }
        let names: Vec<String> = zip
            .file_names()
            .filter_map(|n| n.ok().map(|s| s.to_string()))
            .collect();
        let root = read(&mut zip, "META-INF/container.xml").and_then(|c| {
            let doc = roxmltree::Document::parse(&c).ok()?;
            doc.descendants()
                .find(|n| n.has_tag_name("rootfile"))
                .and_then(|n| n.attribute("full-path"))
                .map(str::to_string)
        });
        if let Some(text) = root.as_deref().and_then(|r| read(&mut zip, r)) {
            return Ok(text);
        }
        // No container: the first .musicxml or .xml file in it.
        let name = names
            .iter()
            .find(|n| {
                !n.starts_with("META-INF") && (n.ends_with(".musicxml") || n.ends_with(".xml"))
            })
            .ok_or_else(|| invalid("the .mxl archive holds no score"))?;
        return read(&mut zip, name).ok_or_else(|| invalid(format!("{name}: not readable")));
    }
    String::from_utf8(bytes.to_vec()).or_else(|e| {
        // UTF-16 with a byte order mark (some exporters).
        let b = e.into_bytes();
        if b.len() >= 2 && b[0] == 0xFF && b[1] == 0xFE {
            let units: Vec<u16> = b[2..]
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            Ok(String::from_utf16_lossy(&units))
        } else {
            Err(invalid("not UTF-8 text"))
        }
    })
}

fn child<'a, 'i>(n: roxmltree::Node<'a, 'i>, name: &str) -> Option<roxmltree::Node<'a, 'i>> {
    n.children().find(|c| c.has_tag_name(name))
}

fn text_of(n: roxmltree::Node, name: &str) -> Option<String> {
    child(n, name)
        .and_then(|c| c.text())
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
}

fn num_of(n: roxmltree::Node, name: &str) -> Option<f64> {
    text_of(n, name).and_then(|t| t.parse::<f64>().ok())
}

/// MIDI pitch of a `<pitch>`.
fn midi_pitch(p: roxmltree::Node) -> Option<i32> {
    let step = match text_of(p, "step")?.as_str() {
        "C" => 0,
        "D" => 2,
        "E" => 4,
        "F" => 5,
        "G" => 7,
        "A" => 9,
        "B" => 11,
        _ => return None,
    };
    let alter = num_of(p, "alter").unwrap_or(0.0).round() as i32;
    let octave = num_of(p, "octave")? as i32;
    Some((octave + 1) * 12 + step + alter)
}

/// The velocity of a dynamics mark (`<dynamics><f/></dynamics>`).
fn dynamic_velocity(d: roxmltree::Node) -> Option<f32> {
    let mark = d.children().find(|c| c.is_element())?;
    Some(match mark.tag_name().name() {
        "pppp" | "ppppp" | "pppppp" => 0.15,
        "ppp" => 0.2,
        "pp" => 0.3,
        "p" => 0.4,
        "mp" => 0.5,
        "mf" => 0.6,
        "f" | "sf" | "sfz" | "fz" => 0.75,
        "ff" | "sffz" => 0.85,
        "fff" | "ffff" | "fffff" | "ffffff" => 0.95,
        _ => return None,
    })
}

/// A key signature's name: `<fifths>` (sharps positive, flats negative) and `<mode>`.
fn key_name(k: roxmltree::Node) -> Option<String> {
    const MAJOR: [&str; 15] = [
        "Cb", "Gb", "Db", "Ab", "Eb", "Bb", "F", "C", "G", "D", "A", "E", "B", "F#", "C#",
    ];
    const MINOR: [&str; 15] = [
        "Ab", "Eb", "Bb", "F", "C", "G", "D", "A", "E", "B", "F#", "C#", "G#", "D#", "A#",
    ];
    let fifths = num_of(k, "fifths")? as i32;
    let i = usize::try_from(fifths + 7).ok().filter(|i| *i < 15)?;
    Some(match text_of(k, "mode").as_deref() {
        Some("minor") => format!("{} minor", MINOR[i]),
        Some("major") | None => format!("{} major", MAJOR[i]),
        Some(_) => return None,
    })
}

/// One part, read: notes in absolute beats, and the score-wide marks it carries.
#[derive(Default)]
struct PartIn {
    name: String,
    notes: Vec<NoteSpec>,
    time_sig: Option<(u8, u8)>,
    /// The first key signature, as people write it ("F minor").
    key: Option<String>,
    tempi: Vec<(f64, f64)>,
    marks: Vec<(f64, String)>,
    grace: usize,
}

fn read_part(part: roxmltree::Node, name: String) -> PartIn {
    let mut out = PartIn {
        name,
        ..PartIn::default()
    };
    let mut divisions = 1.0f64;
    let mut measure_start = 0.0f64; // beats
    let mut velocity = 0.7f32;
    // Notes waiting for their tie to end, by (voice, pitch): index into out.notes.
    let mut tied: HashMap<(String, i32), usize> = HashMap::new();
    let mut bar_beats = 4.0f64;
    for m in part.children().filter(|c| c.has_tag_name("measure")) {
        let mut pos = 0.0f64; // in divisions, from the measure's start
        let mut longest = 0.0f64;
        let mut last_start = 0.0f64;
        for e in m.children().filter(|c| c.is_element()) {
            match e.tag_name().name() {
                "attributes" => {
                    if let Some(d) = num_of(e, "divisions").filter(|d| *d > 0.0) {
                        divisions = d;
                    }
                    if let Some(k) = child(e, "key").filter(|_| out.key.is_none()) {
                        out.key = key_name(k);
                    }
                    if let Some(t) = child(e, "time") {
                        let beats = text_of(t, "beats").and_then(|b| {
                            b.split('+')
                                .map(|x| x.trim().parse::<u32>().ok())
                                .sum::<Option<u32>>()
                        });
                        let beat_type = text_of(t, "beat-type").and_then(|b| b.parse::<u32>().ok());
                        if let (Some(n), Some(d)) = (beats, beat_type) {
                            if n > 0 && d > 0 && n < 256 && d < 256 {
                                bar_beats = n as f64 * 4.0 / d as f64;
                                if out.time_sig.is_none() {
                                    out.time_sig = Some((n as u8, d as u8));
                                }
                            }
                        }
                    }
                }
                "direction" => {
                    let at = measure_start + (pos + num_of(e, "offset").unwrap_or(0.0)) / divisions;
                    if let Some(t) = child(e, "sound")
                        .and_then(|s| s.attribute("tempo"))
                        .and_then(|t| t.trim().parse::<f64>().ok())
                    {
                        out.tempi.push((at, t));
                    }
                    for dt in e.children().filter(|c| c.has_tag_name("direction-type")) {
                        if let Some(r) = child(dt, "rehearsal").and_then(|r| r.text()) {
                            out.marks.push((at, r.trim().to_string()));
                        }
                        if let Some(v) = child(dt, "dynamics").and_then(dynamic_velocity) {
                            velocity = v;
                        }
                    }
                }
                "sound" => {
                    if let Some(t) = e
                        .attribute("tempo")
                        .and_then(|t| t.trim().parse::<f64>().ok())
                    {
                        out.tempi.push((measure_start + pos / divisions, t));
                    }
                }
                "backup" => pos = (pos - num_of(e, "duration").unwrap_or(0.0)).max(0.0),
                "forward" => {
                    pos += num_of(e, "duration").unwrap_or(0.0);
                    longest = longest.max(pos);
                }
                "note" => {
                    if child(e, "grace").is_some() {
                        out.grace += 1;
                        continue;
                    }
                    let dur = num_of(e, "duration").unwrap_or(0.0).max(0.0);
                    let is_chord = child(e, "chord").is_some();
                    let start = if is_chord { last_start } else { pos };
                    if !is_chord {
                        last_start = pos;
                        pos += dur;
                        longest = longest.max(pos);
                    }
                    if child(e, "rest").is_some() {
                        continue;
                    }
                    let Some(pitch) = child(e, "pitch").and_then(midi_pitch) else {
                        continue; // unpitched (percussion) notes
                    };
                    if !(0..=127).contains(&pitch) {
                        continue;
                    }
                    let voice = text_of(e, "voice").unwrap_or_else(|| "1".into());
                    let ties: Vec<&str> = e
                        .children()
                        .filter(|c| c.has_tag_name("tie"))
                        .filter_map(|c| c.attribute("type"))
                        .collect();
                    let beat = measure_start + start / divisions;
                    let length = dur / divisions;
                    let v = e
                        .attribute("dynamics")
                        .and_then(|d| d.parse::<f32>().ok())
                        .map_or(velocity, |d| (d / 100.0 * 0.7).clamp(0.05, 1.0));
                    let key = (voice, pitch);
                    if ties.contains(&"stop") {
                        if let Some(&i) = tied.get(&key) {
                            out.notes[i].length = beat + length - out.notes[i].start;
                            if !ties.contains(&"start") {
                                tied.remove(&key);
                            }
                            continue;
                        }
                    }
                    out.notes.push(NoteSpec {
                        pitch: pitch as u8,
                        start: beat,
                        length: length.max(1.0 / 64.0),
                        velocity: v,
                    });
                    if ties.contains(&"start") {
                        tied.insert(key, out.notes.len() - 1);
                    }
                }
                _ => {}
            }
        }
        // A measure is as long as its longest voice (so a pickup bar is short); an empty one
        // is a full bar.
        let len = if longest > 0.0 {
            longest / divisions
        } else {
            bar_beats
        };
        measure_start += len;
    }
    out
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

/// Reads a MusicXML score into commands that add it to `project`.
pub fn import(project: &Project, bytes: &[u8], opts: &ImportOptions) -> Result<Import> {
    let text = score_text(bytes)?;
    let doc = roxmltree::Document::parse_with_options(
        &text,
        roxmltree::ParsingOptions {
            allow_dtd: true,
            ..Default::default()
        },
    )
    .map_err(|e| invalid(e.to_string()))?;
    let root = doc.root_element();
    match root.tag_name().name() {
        "score-partwise" => {}
        "score-timewise" => {
            return Err(invalid(
                "a score-timewise file: save it as partwise (the usual MusicXML) first",
            ))
        }
        other => return Err(invalid(format!("not a MusicXML score (<{other}>)"))),
    }
    let mut warnings = Vec::new();
    let title = child(root, "work")
        .and_then(|w| text_of(w, "work-title"))
        .or_else(|| text_of(root, "movement-title"));
    let application = child(root, "identification")
        .and_then(|i| child(i, "encoding"))
        .and_then(|e| text_of(e, "software"));
    let mut names: HashMap<String, String> = HashMap::new();
    if let Some(list) = child(root, "part-list") {
        for sp in list.children().filter(|c| c.has_tag_name("score-part")) {
            if let (Some(id), Some(name)) = (sp.attribute("id"), text_of(sp, "part-name")) {
                names.insert(id.to_string(), name);
            }
        }
    }
    let parts: Vec<PartIn> = root
        .children()
        .filter(|c| c.has_tag_name("part"))
        .enumerate()
        .map(|(i, p)| {
            let id = p.attribute("id").unwrap_or("");
            let name = names
                .get(id)
                .cloned()
                .unwrap_or_else(|| format!("Part {}", i + 1));
            read_part(p, name)
        })
        .collect();
    if parts.is_empty() {
        return Err(invalid("the score has no parts"));
    }
    let whole = opts
        .whole_project
        .unwrap_or(opts.at == 0.0 && project.tracks.is_empty() && project.clips.is_empty());

    let mut scratch = project.clone();
    let mut commands = Vec::new();
    let mut run = |scratch: &mut Project, cmd: Command| -> Result<Vec<Id>> {
        let out = apply(scratch, &cmd).map_err(|e| invalid(e.to_string()))?;
        commands.push(cmd);
        Ok(out.created)
    };
    let at = opts.at.max(0.0);
    // Score-wide marks come from the first part that has them.
    let mut tempi: Vec<(f64, f64)> = parts
        .iter()
        .find(|p| !p.tempi.is_empty())
        .map(|p| p.tempi.clone())
        .unwrap_or_default();
    tempi.retain(|(_, t)| (10.0..=1000.0).contains(t));
    tempi.sort_by(|a, b| a.0.total_cmp(&b.0));
    let tempo_bpm = tempi.first().map(|t| t.1);
    if whole {
        if let Some(name) = &title {
            run(&mut scratch, Command::SetProjectName { name: name.clone() })?;
        }
        if let Some(key) = parts.iter().find_map(|p| p.key.clone()) {
            run(
                &mut scratch,
                Command::SetProjectInfo {
                    artist: None,
                    genre: None,
                    key: Some(key),
                    notes: None,
                    tags: None,
                },
            )?;
        }
        if let Some((n, d)) = parts.iter().find_map(|p| p.time_sig) {
            run(
                &mut scratch,
                Command::SetTimeSignature {
                    numerator: n,
                    denominator: d,
                },
            )?;
        }
        let mut last = None;
        for (i, &(beat, bpm)) in tempi.iter().enumerate() {
            if last == Some(bpm) {
                continue;
            }
            if i == 0 || beat <= 1e-9 {
                run(&mut scratch, Command::SetTempo { bpm })?;
            } else {
                run(
                    &mut scratch,
                    Command::AddTempoChange {
                        beat: beat + at,
                        bpm,
                    },
                )?;
            }
            last = Some(bpm);
        }
        if let Some(p) = parts.iter().find(|p| !p.marks.is_empty()) {
            for (beat, name) in &p.marks {
                run(
                    &mut scratch,
                    Command::AddMarker {
                        beat: beat + at,
                        name: Some(name.clone()),
                        color: None,
                    },
                )?;
            }
        }
    }

    let instrument = match opts.instrument.as_deref() {
        Some("") => None,
        Some(k) => Some(k.to_string()),
        None => default_instrument(&["synth.poly"]),
    };
    let (num, den) = scratch.time_signature;
    let bar = (num.max(1) as f64 * 4.0 / den.max(1) as f64).max(0.25);
    let mut notes_total = 0;
    let mut length_beats: Beats = 0.0;
    let mut grace = 0;
    let mut tracks = 0;
    for p in &parts {
        grace += p.grace;
        let track = run(
            &mut scratch,
            Command::AddTrack {
                name: p.name.clone(),
                kind: TrackKind::Instrument,
                color: None,
                index: None,
            },
        )?[0];
        tracks += 1;
        if let Some(kind) = &instrument {
            run(
                &mut scratch,
                Command::SetInstrument {
                    track,
                    kind: kind.clone(),
                    name: None,
                },
            )?;
        }
        if p.notes.is_empty() {
            continue;
        }
        let end = p
            .notes
            .iter()
            .map(|n| n.start + n.length)
            .fold(0.0, f64::max);
        let length = ((end / bar).ceil() * bar).max(bar);
        length_beats = length_beats.max(at + length);
        let clip = run(
            &mut scratch,
            Command::AddMidiClip {
                track,
                start: at,
                length,
                name: Some(p.name.clone()),
            },
        )?[0];
        notes_total += p.notes.len();
        run(
            &mut scratch,
            Command::AddNotes {
                clip,
                notes: p.notes.clone(),
            },
        )?;
    }
    if grace > 0 {
        warnings.push(format!("{grace} grace note(s) are left out"));
    }
    Ok(Import {
        commands,
        name: title,
        application,
        tempo_bpm,
        tracks,
        notes: notes_total,
        warnings,
        length_beats,
    })
}

/// [`import`] from a file (`.musicxml`, `.xml` or `.mxl`).
pub fn import_file(project: &Project, path: &Path, opts: &ImportOptions) -> Result<Import> {
    let bytes = std::fs::read(path).map_err(io_err(path))?;
    import(project, &bytes, opts).map_err(|e| match e {
        Error::Invalid { reason, .. } => Error::Invalid {
            path: path.to_path_buf(),
            reason,
        },
        e => e,
    })
}

#[cfg(test)]
mod tests;
