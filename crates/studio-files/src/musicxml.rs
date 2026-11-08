//! MusicXML export (`.musicxml`, `score-partwise` 4.0; or compressed, `.mxl`): the project's MIDI clips
//! as a score that MuseScore, Sibelius, Dorico, Finale and others open. One part per instrument
//! track (or the tracks chosen), in the project's time signature, tempo (and tempo changes) as
//! metronome marks, markers as rehearsal marks.
//!
//! Notes are quantised to a grid (sixteenths by default), cut at barlines into tied notes, and
//! written as standard note values (whole to the grid's value, dotted where it fits). Notes
//! that start and end together are a chord; overlapping notes go into further voices (up to
//! four; a fifth overlap cuts the voice that frees soonest). Each part gets a treble or bass
//! clef from its average pitch. Not an edit: it reads the project.

use crate::Result;
use serde::Deserialize;
use std::fmt::Write as _;
use std::path::Path;
use studio_core::{ClipContent, Id, Project, Track, TrackKind};

/// The file extension.
pub const EXTENSION: &str = "musicxml";
const MAX_VOICES: usize = 4;

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct ExportOptions {
    /// Only these tracks (instrument tracks; default every instrument track with notes).
    pub tracks: Option<Vec<Id>>,
    /// Grid steps per quarter note: 4 = sixteenths (default), 8 = thirty-seconds, 2 = eighths.
    pub grid: u32,
}

impl Default for ExportOptions {
    fn default() -> Self {
        Self {
            tracks: None,
            grid: 4,
        }
    }
}

/// What an export wrote.
#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct Export {
    pub parts: usize,
    pub measures: usize,
    pub notes: usize,
}

/// A chord (one or more pitches) or a rest, from `start` to `end` in grid steps.
#[derive(Debug, Clone)]
struct Event {
    start: u64,
    end: u64,
    pitches: Vec<u8>,
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Step, alter and octave of a MIDI note (sharps).
fn spell(pitch: u8) -> (&'static str, i8, i32) {
    const NAMES: [(&str, i8); 12] = [
        ("C", 0),
        ("C", 1),
        ("D", 0),
        ("D", 1),
        ("E", 0),
        ("F", 0),
        ("F", 1),
        ("G", 0),
        ("G", 1),
        ("A", 0),
        ("A", 1),
        ("B", 0),
    ];
    let (step, alter) = NAMES[(pitch % 12) as usize];
    (step, alter, pitch as i32 / 12 - 1)
}

/// The note value of a duration in grid steps, if it is one: (type, dotted).
fn note_type(steps: u64, grid: u64) -> Option<(&'static str, bool)> {
    // Durations in quarters × 32, so every value up to a 128th is an integer.
    let q32 = steps * 32 / grid;
    if steps * 32 % grid != 0 {
        return None;
    }
    const TYPES: [(u64, &str); 8] = [
        (128, "whole"),
        (64, "half"),
        (32, "quarter"),
        (16, "eighth"),
        (8, "16th"),
        (4, "32nd"),
        (2, "64th"),
        (1, "128th"),
    ];
    for (len, name) in TYPES {
        if q32 == len {
            return Some((name, false));
        }
        if q32 == len + len / 2 && len >= 2 {
            return Some((name, true));
        }
    }
    None
}

/// Splits a duration into note values, largest first (each one a [`note_type`]).
fn split_duration(mut steps: u64, grid: u64) -> Vec<u64> {
    let mut out = Vec::new();
    let candidates: Vec<u64> = (1..=grid * 4)
        .rev()
        .filter(|&s| note_type(s, grid).is_some())
        .collect();
    while steps > 0 {
        let s = candidates
            .iter()
            .copied()
            .find(|&c| c <= steps)
            .unwrap_or(steps);
        out.push(s);
        steps -= s;
    }
    out
}

/// The notes of a track as grid events (absolute steps), by voice.
fn voices(project: &Project, track: &Track, grid: u64) -> (Vec<Vec<Event>>, usize) {
    let mut notes: Vec<(u64, u64, u8)> = Vec::new();
    for c in project.clips.iter().filter(|c| c.track == track.id) {
        let ClipContent::Midi { notes: ns } = &c.content else {
            continue;
        };
        for n in ns.iter().filter(|n| n.start < c.length && n.start >= 0.0) {
            let a = c.start + n.start;
            let b = c.start + (n.start + n.length).min(c.length);
            if a < 0.0 {
                continue;
            }
            let s = (a * grid as f64).round() as u64;
            let e = ((b * grid as f64).round() as u64).max(s + 1);
            notes.push((s, e, n.pitch));
        }
    }
    let count = notes.len();
    notes.sort_by(|x, y| x.0.cmp(&y.0).then(y.1.cmp(&x.1)).then(x.2.cmp(&y.2)));
    notes.dedup();
    // Chords: same start and end.
    let mut chords: Vec<Event> = Vec::new();
    for (s, e, p) in notes {
        match chords.last_mut() {
            Some(c) if c.start == s && c.end == e => {
                if !c.pitches.contains(&p) {
                    c.pitches.push(p);
                }
            }
            _ => chords.push(Event {
                start: s,
                end: e,
                pitches: vec![p],
            }),
        }
    }
    let mut voices: Vec<Vec<Event>> = Vec::new();
    for c in chords {
        let free = voices
            .iter()
            .position(|v| v.last().is_none_or(|l| l.end <= c.start));
        match free {
            Some(i) => voices[i].push(c),
            None if voices.len() < MAX_VOICES => voices.push(vec![c]),
            None => {
                // Cut the voice that frees soonest at this chord.
                let i = (0..voices.len())
                    .min_by_key(|&i| voices[i].last().map_or(0, |l| l.end))
                    .expect("voices");
                let last = voices[i].last_mut().expect("not empty");
                last.end = c.start.max(last.start + 1);
                if last.end <= c.start {
                    voices[i].push(c);
                }
            }
        }
    }
    (voices, count)
}

struct Writer {
    out: String,
}

impl Writer {
    fn line(&mut self, depth: usize, s: &str) {
        for _ in 0..depth {
            self.out.push_str("  ");
        }
        self.out.push_str(s);
        self.out.push('\n');
    }
}

/// One measure of one voice: notes (cut at the measure, tied across) and rests filling it.
fn write_voice(
    w: &mut Writer,
    events: &[Event],
    voice: usize,
    m_start: u64,
    m_len: u64,
    grid: u64,
    divisions: u64,
) -> usize {
    let m_end = m_start + m_len;
    let mut written = 0;
    let mut at = m_start;
    let rest = |w: &mut Writer, len: u64, whole: bool| {
        if whole {
            w.line(3, "<note>");
            w.line(4, "<rest measure=\"yes\"/>");
            w.line(
                4,
                &format!("<duration>{}</duration>", len * divisions / grid),
            );
            w.line(4, &format!("<voice>{voice}</voice>"));
            w.line(3, "</note>");
            return;
        }
        for part in split_duration(len, grid) {
            let (ty, dot) = note_type(part, grid).unwrap_or(("16th", false));
            w.line(3, "<note>");
            w.line(4, "<rest/>");
            w.line(
                4,
                &format!("<duration>{}</duration>", part * divisions / grid),
            );
            w.line(4, &format!("<voice>{voice}</voice>"));
            w.line(4, &format!("<type>{ty}</type>"));
            if dot {
                w.line(4, "<dot/>");
            }
            w.line(3, "</note>");
        }
    };
    let in_measure: Vec<&Event> = events
        .iter()
        .filter(|e| e.start < m_end && e.end > m_start)
        .collect();
    if in_measure.is_empty() {
        rest(w, m_len, true);
        return 0;
    }
    for e in in_measure {
        let s = e.start.max(m_start);
        let t = e.end.min(m_end);
        if s > at {
            rest(w, s - at, false);
        }
        let parts = split_duration(t - s, grid);
        let n = parts.len();
        for (i, part) in parts.into_iter().enumerate() {
            let tie_in = i > 0 || e.start < m_start;
            let tie_out = i + 1 < n || e.end > m_end;
            let (ty, dot) = note_type(part, grid).unwrap_or(("16th", false));
            let mut pitches = e.pitches.clone();
            pitches.sort_unstable();
            for (k, &p) in pitches.iter().enumerate() {
                let (step, alter, octave) = spell(p);
                w.line(3, "<note>");
                if k > 0 {
                    w.line(4, "<chord/>");
                }
                w.line(4, "<pitch>");
                w.line(5, &format!("<step>{step}</step>"));
                if alter != 0 {
                    w.line(5, &format!("<alter>{alter}</alter>"));
                }
                w.line(5, &format!("<octave>{octave}</octave>"));
                w.line(4, "</pitch>");
                w.line(
                    4,
                    &format!("<duration>{}</duration>", part * divisions / grid),
                );
                if tie_in {
                    w.line(4, "<tie type=\"stop\"/>");
                }
                if tie_out {
                    w.line(4, "<tie type=\"start\"/>");
                }
                w.line(4, &format!("<voice>{voice}</voice>"));
                w.line(4, &format!("<type>{ty}</type>"));
                if dot {
                    w.line(4, "<dot/>");
                }
                if alter != 0 {
                    w.line(4, "<accidental>sharp</accidental>");
                }
                if tie_in || tie_out {
                    w.line(4, "<notations>");
                    if tie_in {
                        w.line(5, "<tied type=\"stop\"/>");
                    }
                    if tie_out {
                        w.line(5, "<tied type=\"start\"/>");
                    }
                    w.line(4, "</notations>");
                }
                w.line(3, "</note>");
                if !tie_in {
                    written += 1;
                }
            }
        }
        at = t;
    }
    if at < m_end {
        rest(w, m_end - at, false);
    }
    written
}

/// Writes the project's MIDI clips as MusicXML.
pub fn export(project: &Project, opts: &ExportOptions) -> (String, Export) {
    let (num, den) = project.time_signature;
    let (num, den) = (num.max(1) as u64, den.max(1) as u64);
    // Enough grid steps a quarter that a bar is a whole number of them.
    let mut grid = opts.grid.clamp(1, 32) as u64;
    while (num * 4 * grid) % den != 0 {
        grid *= 2;
    }
    let m_len = num * 4 * grid / den;
    // MusicXML divisions per quarter: the grid, doubled so a dotted grid value fits too.
    let divisions = grid * 2;

    let tracks: Vec<&Track> = project
        .tracks
        .iter()
        .filter(|t| t.kind == TrackKind::Instrument)
        .filter(|t| opts.tracks.as_ref().is_none_or(|ids| ids.contains(&t.id)))
        .collect();
    let mut parts: Vec<(&Track, Vec<Vec<Event>>)> = Vec::new();
    let mut total = 0;
    for t in tracks {
        let (v, n) = voices(project, t, grid);
        if v.is_empty() && opts.tracks.is_none() {
            continue;
        }
        total += n;
        parts.push((t, v));
    }
    let end = parts
        .iter()
        .flat_map(|(_, vs)| vs.iter().flatten())
        .map(|e| e.end)
        .max()
        .unwrap_or(0);
    let measures = (end.div_ceil(m_len)).max(1);

    let mut w = Writer { out: String::new() };
    w.line(
        0,
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"no\"?>",
    );
    w.line(0, "<!DOCTYPE score-partwise PUBLIC \"-//Recordare//DTD MusicXML 4.0 Partwise//EN\" \"http://www.musicxml.org/dtds/partwise.dtd\">");
    w.line(0, "<score-partwise version=\"4.0\">");
    w.line(1, "<work>");
    w.line(
        2,
        &format!("<work-title>{}</work-title>", esc(&project.name)),
    );
    w.line(1, "</work>");
    w.line(1, "<identification>");
    w.line(2, "<encoding>");
    w.line(
        3,
        &format!(
            "<software>nervess-studio {}</software>",
            env!("CARGO_PKG_VERSION")
        ),
    );
    w.line(2, "</encoding>");
    w.line(1, "</identification>");
    w.line(1, "<part-list>");
    for (i, (t, _)) in parts.iter().enumerate() {
        w.line(2, &format!("<score-part id=\"P{}\">", i + 1));
        w.line(3, &format!("<part-name>{}</part-name>", esc(&t.name)));
        w.line(2, "</score-part>");
    }
    w.line(1, "</part-list>");

    let to_step = |beat: f64| (beat.max(0.0) * grid as f64).round() as u64;
    for (i, (_, vs)) in parts.iter().enumerate() {
        let pitches: Vec<u32> = vs
            .iter()
            .flatten()
            .flat_map(|e| e.pitches.iter().map(|&p| p as u32))
            .collect();
        let bass = !pitches.is_empty() && pitches.iter().sum::<u32>() / (pitches.len() as u32) < 57;
        w.line(1, &format!("<part id=\"P{}\">", i + 1));
        for m in 0..measures {
            let m_start = m * m_len;
            w.line(2, &format!("<measure number=\"{}\">", m + 1));
            if m == 0 {
                w.line(3, "<attributes>");
                w.line(4, &format!("<divisions>{divisions}</divisions>"));
                w.line(4, "<key><fifths>0</fifths></key>");
                w.line(
                    4,
                    &format!("<time><beats>{num}</beats><beat-type>{den}</beat-type></time>"),
                );
                if bass {
                    w.line(4, "<clef><sign>F</sign><line>4</line></clef>");
                } else {
                    w.line(4, "<clef><sign>G</sign><line>2</line></clef>");
                }
                w.line(3, "</attributes>");
            }
            if i == 0 {
                // Tempo and markers, on the first part, where they fall in the bar.
                let mut directions: Vec<(u64, String)> = Vec::new();
                let tempi = std::iter::once((0.0, project.tempo_bpm))
                    .chain(project.tempo_changes.iter().map(|c| (c.beat, c.bpm)));
                for (beat, bpm) in tempi {
                    let s = to_step(beat);
                    if s / m_len == m {
                        let bpm = (bpm * 100.0).round() / 100.0;
                        directions.push((
                            s - m_start,
                            format!(
                                "<direction-type><metronome><beat-unit>quarter</beat-unit><per-minute>{bpm}</per-minute></metronome></direction-type><sound tempo=\"{bpm}\"/>"
                            ),
                        ));
                    }
                }
                for mk in &project.markers {
                    let s = to_step(mk.beat);
                    if s / m_len == m {
                        directions.push((
                            s - m_start,
                            format!(
                                "<direction-type><rehearsal>{}</rehearsal></direction-type>",
                                esc(&mk.name)
                            ),
                        ));
                    }
                }
                for (offset, body) in directions {
                    w.line(3, "<direction placement=\"above\">");
                    w.line(4, &body);
                    if offset > 0 {
                        w.line(
                            4,
                            &format!("<offset>{}</offset>", offset * divisions / grid),
                        );
                    }
                    w.line(3, "</direction>");
                }
            }
            let empty: Vec<Event> = Vec::new();
            let n_voices = vs.len().max(1);
            for v in 0..n_voices {
                if v > 0 {
                    w.line(3, "<backup>");
                    w.line(
                        4,
                        &format!("<duration>{}</duration>", m_len * divisions / grid),
                    );
                    w.line(3, "</backup>");
                }
                let events = vs.get(v).unwrap_or(&empty);
                write_voice(&mut w, events, v + 1, m_start, m_len, grid, divisions);
            }
            if m + 1 == measures {
                w.line(
                    3,
                    "<barline location=\"right\"><bar-style>light-heavy</bar-style></barline>",
                );
            }
            w.line(2, "</measure>");
        }
        w.line(1, "</part>");
    }
    w.line(0, "</score-partwise>");
    let report = Export {
        parts: parts.len(),
        measures: measures as usize,
        notes: total,
    };
    let mut out = w.out;
    if !out.ends_with('\n') {
        let _ = writeln!(out);
    }
    (out, report)
}

/// The compressed form's extension: a zip of the score and a container naming it.
pub const COMPRESSED_EXTENSION: &str = "mxl";

/// [`export`] as a compressed `.mxl`: a zip whose first entry is the `mimetype`, stored, then
/// `META-INF/container.xml` naming the score, then the score (deflated), as MusicXML 4.0 asks.
pub fn export_mxl(project: &Project, opts: &ExportOptions) -> Result<(Vec<u8>, Export)> {
    use std::io::Write;
    let (xml, report) = export(project, opts);
    let err = |e: String| crate::Error::Invalid {
        path: "mxl".into(),
        reason: e,
    };
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let stored =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let deflated = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    let mut put = |name: &str, opts, bytes: &[u8]| -> Result<()> {
        zip.start_file(name, opts).map_err(|e| err(e.to_string()))?;
        zip.write_all(bytes).map_err(|e| err(e.to_string()))
    };
    put("mimetype", stored, b"application/vnd.recordare.musicxml")?;
    put(
        "META-INF/container.xml",
        deflated,
        concat!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n",
            "<container>\n",
            "  <rootfiles>\n",
            "    <rootfile full-path=\"score.musicxml\" media-type=\"application/vnd.recordare.musicxml+xml\"/>\n",
            "  </rootfiles>\n",
            "</container>\n"
        )
        .as_bytes(),
    )?;
    put("score.musicxml", deflated, xml.as_bytes())?;
    let bytes = zip.finish().map_err(|e| err(e.to_string()))?.into_inner();
    Ok((bytes, report))
}

/// [`export`] to a file (written atomically): compressed when the path ends in `.mxl`.
pub fn export_file(project: &Project, opts: &ExportOptions, path: &Path) -> Result<Export> {
    let compressed = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(COMPRESSED_EXTENSION));
    if compressed {
        let (bytes, report) = export_mxl(project, opts)?;
        crate::write_atomic(path, &bytes)?;
        return Ok(report);
    }
    let (xml, report) = export(project, opts);
    crate::write_atomic(path, xml.as_bytes())?;
    Ok(report)
}

#[cfg(test)]
mod tests;
