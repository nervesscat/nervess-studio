//! MIDI file import (to commands) and export (from the project), with `midly`.
//!
//! Import never touches the project: it returns the [`Command`]s that add the file's tracks,
//! clips and notes, built against a scratch copy so the ids they refer to line up when the
//! caller runs them as one `Session::execute_batch` (one undo step, logged like any edit).

use crate::{Error, Result};
use midly::num::{u15, u24, u28, u4, u7};
use midly::{Format, Header, MetaMessage, MidiMessage, Smf, Timing, TrackEvent, TrackEventKind};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, VecDeque};
use std::path::Path;
use studio_core::{
    apply, Beats, ClipContent, Command, ControlPoint, Controller, Id, NoteSpec, Project, TrackKind,
};

/// Ticks per quarter note in exported files.
pub const PPQ: u16 = 480;
/// The General MIDI drum channel (10, zero-based 9).
const DRUM_CHANNEL: u8 = 9;

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct ImportOptions {
    /// Where the clips start, in beats.
    pub at: Beats,
    /// Instrument for the new tracks (default `synth.poly`, else the first registered synth).
    pub instrument: Option<String>,
    /// Instrument for General MIDI drum-channel tracks (default `synth.drums` if registered).
    pub drum_instrument: Option<String>,
    /// Take the file's tempo, time signature and markers (default: when importing at beat 0 into a
    /// project without clips).
    pub set_tempo: Option<bool>,
}

/// What an import will do: the commands, and a summary for the caller to report.
#[derive(Debug, Clone, Serialize)]
pub struct Import {
    pub commands: Vec<Command>,
    pub tracks: usize,
    pub notes: usize,
    /// Controller messages (CC, pitch bend, channel aftertouch) brought in as clip lanes.
    pub controller_events: usize,
    /// The tempo taken from the file, when it was.
    pub tempo_bpm: Option<f64>,
    /// The tempo the file was written at, taken or not.
    pub file_tempo_bpm: Option<f64>,
    pub length_beats: Beats,
    /// Marker meta events brought in as markers (with the tempo, into an empty project).
    pub markers: usize,
}

/// A part of the file that becomes one track: one MIDI track's notes on one channel.
struct Part {
    name: String,
    channel: u8,
    notes: Vec<NoteSpec>,
    /// Each controller's messages as (beat, value in the lane's range), in time order.
    controllers: BTreeMap<Controller, Vec<(Beats, f32)>>,
}

/// Reads a standard MIDI file into commands that add it to `project`.
pub fn import(project: &Project, bytes: &[u8], opts: &ImportOptions) -> Result<Import> {
    let invalid = |reason: String| Error::Invalid {
        path: "midi file".into(),
        reason,
    };
    let smf = Smf::parse(bytes).map_err(|e| invalid(e.to_string()))?;

    // Every tempo event as (tick, microseconds per beat), in time order.
    let mut tempos: Vec<(u64, u32)> = Vec::new();
    // Every time signature as (tick, numerator, denominator), in time order.
    let mut meters: Vec<(u64, u8, u8)> = Vec::new();
    // Every marker (and cue point) as (tick, text), in time order.
    let mut markers: Vec<(u64, String)> = Vec::new();
    for track in &smf.tracks {
        let mut tick: u64 = 0;
        for ev in track {
            tick += ev.delta.as_int() as u64;
            match ev.kind {
                TrackEventKind::Meta(MetaMessage::Tempo(t)) => tempos.push((tick, t.as_int())),
                TrackEventKind::Meta(MetaMessage::TimeSignature(n, d, _, _)) => {
                    if let Some(den) = 1u8.checked_shl(d as u32).filter(|_| d < 8 && n > 0) {
                        meters.push((tick, n, den));
                    }
                }
                TrackEventKind::Meta(MetaMessage::Marker(t) | MetaMessage::CuePoint(t)) => {
                    let t = String::from_utf8_lossy(t).trim().to_string();
                    if !t.is_empty() {
                        markers.push((tick, t));
                    }
                }
                _ => {}
            }
        }
    }
    tempos.sort_by_key(|(tick, _)| *tick);
    meters.sort_by_key(|(tick, ..)| *tick);
    markers.sort();
    markers.dedup();
    let bpm_of = |us: u32| 60_000_000.0 / us.max(1) as f64;
    let file_bpm = tempos.first().map(|(_, us)| bpm_of(*us));
    let ticks_per_beat = match smf.header.timing {
        Timing::Metrical(ppq) => ppq.as_int().max(1) as f64,
        Timing::Timecode(fps, sub) => {
            // Ticks per second, then per beat at the file's (or project's) tempo.
            let tps = fps.as_f32() as f64 * sub.max(1) as f64;
            tps * 60.0 / file_bpm.unwrap_or(project.tempo_bpm)
        }
    };
    let note = |key: u8, on: u64, vel: u8, off: u64| NoteSpec {
        pitch: key,
        start: on as f64 / ticks_per_beat,
        length: (off.saturating_sub(on) as f64 / ticks_per_beat).max(1.0 / 64.0),
        velocity: vel as f32 / 127.0,
    };

    let mut parts: Vec<Part> = Vec::new();
    for (ti, track) in smf.tracks.iter().enumerate() {
        let mut name = None;
        let mut tick: u64 = 0;
        // Open notes per (channel, key), first in first out so overlapping repeats pair in order.
        let mut open: BTreeMap<(u8, u8), VecDeque<(u64, u8)>> = BTreeMap::new();
        let mut by_channel: BTreeMap<u8, Vec<NoteSpec>> = BTreeMap::new();
        type Lanes = BTreeMap<Controller, Vec<(Beats, f32)>>;
        let mut lanes_by_channel: BTreeMap<u8, Lanes> = BTreeMap::new();
        for ev in track {
            tick += ev.delta.as_int() as u64;
            match ev.kind {
                TrackEventKind::Meta(MetaMessage::TrackName(n)) if name.is_none() => {
                    let n = String::from_utf8_lossy(n).trim().to_string();
                    if !n.is_empty() {
                        name = Some(n);
                    }
                }
                TrackEventKind::Midi { channel, message } => {
                    let ch = channel.as_int();
                    if let Some((c, v)) = controller_value(message) {
                        lanes_by_channel
                            .entry(ch)
                            .or_default()
                            .entry(c)
                            .or_default()
                            .push((tick as f64 / ticks_per_beat, v));
                    }
                    match message {
                        MidiMessage::NoteOn { key, vel } if vel.as_int() > 0 => {
                            open.entry((ch, key.as_int()))
                                .or_default()
                                .push_back((tick, vel.as_int()));
                        }
                        // Note-off, or note-on with velocity 0.
                        MidiMessage::NoteOn { key, .. } | MidiMessage::NoteOff { key, .. } => {
                            let k = key.as_int();
                            if let Some((on, vel)) =
                                open.get_mut(&(ch, k)).and_then(VecDeque::pop_front)
                            {
                                by_channel
                                    .entry(ch)
                                    .or_default()
                                    .push(note(k, on, vel, tick));
                            }
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }
        // Notes never released end with the track.
        for ((ch, key), ons) in open {
            for (on, vel) in ons {
                let off = tick.max(on + 1);
                by_channel
                    .entry(ch)
                    .or_default()
                    .push(note(key, on, vel, off));
            }
        }
        // A channel with only controller data is a part too (a bend or CC lane on its own).
        for ch in lanes_by_channel.keys() {
            by_channel.entry(*ch).or_default();
        }
        let several = by_channel.len() > 1;
        for (ch, mut notes) in by_channel {
            let controllers = lanes_by_channel.remove(&ch).unwrap_or_default();
            notes.sort_by(|a, b| a.start.total_cmp(&b.start).then(a.pitch.cmp(&b.pitch)));
            let base = name.clone().unwrap_or_else(|| {
                if ch == DRUM_CHANNEL {
                    "Drums".into()
                } else {
                    format!("MIDI {}", ti + 1)
                }
            });
            let name = if several {
                format!("{base} (ch {})", ch + 1)
            } else {
                base
            };
            parts.push(Part {
                name,
                channel: ch,
                notes,
                controllers,
            });
        }
    }
    if parts.is_empty() {
        return Err(invalid("no notes or controller data in the file".into()));
    }

    let melodic = opts
        .instrument
        .clone()
        .or_else(|| default_instrument(&["synth.poly"]));
    let drums = opts
        .drum_instrument
        .clone()
        .or_else(|| default_instrument(&["synth.drums", "synth.drum"]))
        .or_else(|| melodic.clone());

    let mut scratch = project.clone();
    let mut commands = Vec::new();
    let mut run = |scratch: &mut Project, cmd: Command| -> Result<Vec<Id>> {
        let out = apply(scratch, &cmd).map_err(|e| invalid(e.to_string()))?;
        commands.push(cmd);
        Ok(out.created)
    };

    let set_tempo = opts
        .set_tempo
        .unwrap_or(opts.at == 0.0 && project.clips.is_empty());
    let mut tempo_bpm = None;
    let mut markers_added = 0;
    if set_tempo {
        let round = |bpm: f64| (bpm * 1000.0).round() / 1000.0;
        if let Some(bpm) = file_bpm.filter(|b| (20.0..=999.0).contains(b)) {
            let bpm = round(bpm);
            run(&mut scratch, Command::SetTempo { bpm })?;
            tempo_bpm = Some(bpm);
        }
        // Later tempo events become the project's tempo changes (beats are ticks over PPQ, so
        // only for metrical files; a timecode file's beats already assume one tempo).
        if let (Timing::Metrical(_), Some(mut last)) = (smf.header.timing, tempo_bpm) {
            for &(tick, us) in tempos.iter().skip(1) {
                let bpm = round(bpm_of(us));
                let beat = opts.at + tick as f64 / ticks_per_beat;
                if tick == 0 || bpm == last || !(20.0..=999.0).contains(&bpm) {
                    continue;
                }
                run(&mut scratch, Command::AddTempoChange { beat, bpm })?;
                last = bpm;
            }
        }
        // The first time signature is the project's; later ones are its meter changes.
        let mut meter = None;
        for &(tick, numerator, denominator) in &meters {
            let beat = opts.at + tick as f64 / ticks_per_beat;
            if meter.is_none() {
                run(
                    &mut scratch,
                    Command::SetTimeSignature {
                        numerator,
                        denominator,
                    },
                )?;
            } else if meter != Some((numerator, denominator)) && beat > 0.0 {
                run(
                    &mut scratch,
                    Command::AddMeterChange {
                        beat,
                        numerator,
                        denominator,
                    },
                )?;
            } else {
                continue;
            }
            meter = Some((numerator, denominator));
        }
        // Markers become the project's markers (a MIDI file of a whole song has its sections).
        for (tick, name) in &markers {
            run(
                &mut scratch,
                Command::AddMarker {
                    beat: opts.at + *tick as f64 / ticks_per_beat,
                    name: Some(name.clone()),
                    color: None,
                },
            )?;
            markers_added += 1;
        }
    }

    let (num, den) = scratch.time_signature;
    let bar = (num.max(1) as f64 * 4.0 / den.max(1) as f64).max(0.25);
    let mut notes_total = 0;
    let mut controller_total = 0;
    let mut length_beats: Beats = 0.0;
    for part in &parts {
        let end = part
            .notes
            .iter()
            .map(|n| n.start + n.length)
            .chain(
                part.controllers
                    .values()
                    .flat_map(|v| v.last().map(|(b, _)| b + 1.0 / 64.0)),
            )
            .fold(0.0, f64::max);
        let length = ((end / bar).ceil() * bar).max(bar);
        controller_total += part.controllers.values().map(Vec::len).sum::<usize>();
        length_beats = length_beats.max(length);
        notes_total += part.notes.len();

        let track = run(
            &mut scratch,
            Command::AddTrack {
                name: part.name.clone(),
                kind: TrackKind::Instrument,
                color: None,
                index: None,
            },
        )?[0];
        let kind = if part.channel == DRUM_CHANNEL {
            drums.clone()
        } else {
            melodic.clone()
        };
        if let Some(kind) = kind {
            run(
                &mut scratch,
                Command::SetInstrument {
                    track,
                    kind,
                    name: None,
                },
            )?;
        }
        let clip = run(
            &mut scratch,
            Command::AddMidiClip {
                track,
                start: opts.at.max(0.0),
                length,
                name: Some(part.name.clone()),
            },
        )?[0];
        if !part.notes.is_empty() {
            run(
                &mut scratch,
                Command::AddNotes {
                    clip,
                    notes: part.notes.clone(),
                },
            )?;
        }
        for (controller, values) in &part.controllers {
            run(
                &mut scratch,
                Command::SetControllerLane {
                    clip,
                    controller: *controller,
                    points: step_points(values),
                },
            )?;
        }
    }

    Ok(Import {
        commands,
        tracks: parts.len(),
        notes: notes_total,
        controller_events: controller_total,
        tempo_bpm,
        file_tempo_bpm: file_bpm,
        length_beats,
        markers: markers_added,
    })
}

/// A controller message as the lane it belongs to and its value in that lane's range. Mode
/// messages (CC 120-127: all notes off, reset) are not controller data.
fn controller_value(m: MidiMessage) -> Option<(Controller, f32)> {
    Some(match m {
        MidiMessage::Controller { controller, value } if controller.as_int() < 120 => (
            Controller::Cc {
                number: controller.as_int(),
            },
            value.as_int() as f32 / 127.0,
        ),
        MidiMessage::PitchBend { bend } => (Controller::PitchBend, bend.as_int() as f32 / 8192.0),
        MidiMessage::ChannelAftertouch { vel } => {
            (Controller::Aftertouch, vel.as_int() as f32 / 127.0)
        }
        _ => return None,
    })
}

/// Messages as a lane that holds each value until the next one: a step at every message (two
/// points on its beat: the value before, then the new one).
fn step_points(values: &[(Beats, f32)]) -> Vec<ControlPoint> {
    let mut points: Vec<ControlPoint> = Vec::with_capacity(values.len() * 2);
    for &(beat, value) in values {
        match points.last() {
            Some(last) if last.value == value => continue,
            Some(last) if last.beat == beat => {
                // Several messages on one tick: the last one counts.
                let n = points.len();
                points[n - 1].value = value;
                continue;
            }
            Some(last) => {
                let held = last.value;
                points.push(ControlPoint { beat, value: held });
            }
            None => {}
        }
        points.push(ControlPoint { beat, value });
    }
    points
}

/// A lane as the messages that play it, in its own beats: one at each step and at the start,
/// and along a slope one each time the 7-bit (or 14-bit, for bend) value changes, at most one
/// every 1/64 beat.
pub(crate) fn lane_messages(
    controller: Controller,
    points: &[ControlPoint],
    length: Beats,
) -> Vec<(Beats, MidiMessage)> {
    let to_message = |v: f32| match controller {
        Controller::PitchBend => MidiMessage::PitchBend {
            bend: midly::PitchBend::from_int(
                ((v.clamp(-1.0, 1.0) * 8192.0).round() as i16).clamp(-8192, 8191),
            ),
        },
        Controller::Aftertouch => MidiMessage::ChannelAftertouch {
            vel: u7::new((v.clamp(0.0, 1.0) * 127.0).round() as u8),
        },
        Controller::Cc { number } => MidiMessage::Controller {
            controller: u7::new(number.min(119)),
            value: u7::new((v.clamp(0.0, 1.0) * 127.0).round() as u8),
        },
    };
    let mut out: Vec<(Beats, MidiMessage)> = Vec::new();
    let mut push = |out: &mut Vec<(Beats, MidiMessage)>, beat: Beats, v: f32| {
        if beat >= length {
            return;
        }
        let m = to_message(v);
        if out.last().is_some_and(|(_, last)| *last == m) {
            return;
        }
        out.push((beat.max(0.0), m));
    };
    let Some(first) = points.first() else {
        return out;
    };
    // Before its first point a lane holds that value: from the clip's start, unless that is
    // the controller's rest value anyway (then from where the lane begins).
    let start = if first.value == controller.neutral() {
        first.beat
    } else {
        0.0
    };
    push(&mut out, start, first.value);
    for w in points.windows(2) {
        let (a, b) = (w[0], w[1]);
        if b.beat <= a.beat || a.value == b.value {
            push(&mut out, b.beat, b.value);
            continue;
        }
        let step = 1.0 / 64.0;
        let mut t = a.beat + step;
        while t < b.beat {
            let v = a.value + (b.value - a.value) * ((t - a.beat) / (b.beat - a.beat)) as f32;
            push(&mut out, t, v);
            t += step;
        }
        push(&mut out, b.beat, b.value);
    }
    out
}

/// The first of `preferred` that is registered, else the first registered synth.
pub(crate) fn default_instrument(preferred: &[&str]) -> Option<String> {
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

pub fn import_file(project: &Project, path: &Path, opts: &ImportOptions) -> Result<Import> {
    let bytes = std::fs::read(path).map_err(crate::io_err(path))?;
    import(project, &bytes, opts).map_err(|e| match e {
        Error::Invalid { reason, .. } => Error::Invalid {
            path: path.to_path_buf(),
            reason,
        },
        e => e,
    })
}

/// Writes the project's MIDI clips as a standard MIDI file (format 1, [`PPQ`] ticks per beat):
/// a conductor track with tempo, time signature and markers, then one track per instrument track with
/// notes (only `tracks`, when given). Notes past a clip's end are cut to it.
pub fn export(project: &Project, tracks: Option<&[Id]>) -> Vec<u8> {
    let ppq = PPQ as f64;
    let to_tick = |b: Beats| (b.max(0.0) * ppq).round() as u64;
    let mut out_tracks: Vec<Vec<TrackEvent>> = Vec::new();

    let (num, den) = project.time_signature;
    let den_pow = (den.max(1) as f32).log2().round() as u8;
    let tempo = |bpm: f64| {
        let us = (60_000_000.0 / bpm.max(1.0)).round() as u32;
        MetaMessage::Tempo(u24::new(us.min(0xFF_FFFF)))
    };
    let mut conductor = vec![
        meta(MetaMessage::TrackName(project.name.as_bytes())),
        meta(tempo(project.tempo_bpm)),
        meta(MetaMessage::TimeSignature(num, den_pow, 24, 8)),
    ];
    // The tempo map and the meter changes, in time order.
    let mut changes: Vec<(u64, MetaMessage)> = project
        .tempo_changes
        .iter()
        .map(|c| (to_tick(c.beat), tempo(c.bpm)))
        .chain(project.meter_changes.iter().map(|c| {
            let pow = (c.denominator.max(1) as f32).log2().round() as u8;
            (
                to_tick(c.beat),
                MetaMessage::TimeSignature(c.numerator, pow, 24, 8),
            )
        }))
        .chain(
            project
                .markers
                .iter()
                .map(|m| (to_tick(m.beat), MetaMessage::Marker(m.name.as_bytes()))),
        )
        .collect();
    changes.sort_by_key(|(t, _)| *t);
    let mut tick = 0u64;
    for (at, m) in changes {
        let at = at.max(tick);
        conductor.push(TrackEvent {
            delta: u28::new((at - tick).min(0x0FFF_FFFF) as u32),
            kind: TrackEventKind::Meta(m),
        });
        tick = at;
    }
    conductor.push(meta(MetaMessage::EndOfTrack));
    out_tracks.push(conductor);

    let mut channel = 0u8;
    for track in &project.tracks {
        if track.kind != TrackKind::Instrument || tracks.is_some_and(|t| !t.contains(&track.id)) {
            continue;
        }
        let is_drums = track
            .instrument
            .as_ref()
            .is_some_and(|d| d.kind.contains("drum"));
        // A track that plays a hardware synth (synth.external) goes out on that synth's
        // channel, with its bank and program at the start, so a hardware sequencer plays it
        // the same.
        let external = track
            .instrument
            .as_ref()
            .filter(|d| d.kind == "synth.external");
        let param = |id: &str| external.and_then(|d| d.params.get(id).copied());
        let ch = if let Some(d) = external {
            (d.params
                .get("channel")
                .copied()
                .unwrap_or(1.0)
                .round()
                .clamp(1.0, 16.0) as u8)
                - 1
        } else if is_drums {
            DRUM_CHANNEL
        } else {
            let c = channel;
            channel = (channel + 1) % 16;
            if channel == DRUM_CHANNEL {
                channel += 1;
            }
            c
        };
        // (tick, order, message): at one tick note-offs go first, then controller data (so a
        // bend is in place for the note), then note-ons.
        let mut events: Vec<(u64, u8, MidiMessage)> = Vec::new();
        for clip in project.clips.iter().filter(|c| c.track == track.id) {
            let ClipContent::Midi { notes } = &clip.content else {
                continue;
            };
            for lane in &clip.controllers {
                for (beat, m) in lane_messages(lane.controller, &lane.points, clip.length) {
                    events.push((to_tick(clip.start + beat), 1, m));
                }
            }
            for n in notes.iter().filter(|n| !n.muted && n.start < clip.length) {
                let on = to_tick(clip.start + n.start);
                let off = to_tick(clip.start + (n.start + n.length).min(clip.length)).max(on + 1);
                let vel = (n.velocity.clamp(0.0, 1.0) * 127.0).round().max(1.0) as u8;
                let key = u7::new(n.pitch.min(127));
                events.push((
                    on,
                    2,
                    MidiMessage::NoteOn {
                        key,
                        vel: u7::new(vel),
                    },
                ));
                let off_msg = MidiMessage::NoteOff {
                    key,
                    vel: u7::new(64),
                };
                events.push((off, 0, off_msg));
            }
        }
        if events.is_empty() && tracks.is_none() {
            continue;
        }
        // Stable: messages of one kind at one tick keep their order (a lane's steps).
        events.sort_by_key(|&(t, order, m)| {
            let key = match m {
                MidiMessage::NoteOn { key, .. } | MidiMessage::NoteOff { key, .. } => key.as_int(),
                _ => 0,
            };
            (t, order, key)
        });
        let midi_at_start = |message| TrackEvent {
            delta: u28::new(0),
            kind: TrackEventKind::Midi {
                channel: u4::new(ch),
                message,
            },
        };
        let mut patch = Vec::new();
        if let Some(bank) = param("bank").map(|b| b.round() as u16).filter(|b| *b > 0) {
            let b = bank - 1;
            for (controller, value) in [(0u8, (b >> 7) as u8), (32, (b & 0x7f) as u8)] {
                patch.push(midi_at_start(MidiMessage::Controller {
                    controller: u7::new(controller),
                    value: u7::new(value & 0x7f),
                }));
            }
        }
        if let Some(program) = param("program")
            .map(|p| p.round() as u16)
            .filter(|p| *p > 0)
        {
            patch.push(midi_at_start(MidiMessage::ProgramChange {
                program: u7::new((program - 1).min(127) as u8),
            }));
        }
        let mut evs = vec![meta(MetaMessage::TrackName(track.name.as_bytes()))];
        evs.extend(patch);
        let mut last = 0u64;
        for (t, _, message) in events {
            let delta = u28::new((t - last).min(0x0FFF_FFFF) as u32);
            last = t;
            evs.push(TrackEvent {
                delta,
                kind: TrackEventKind::Midi {
                    channel: u4::new(ch),
                    message,
                },
            });
        }
        evs.push(meta(MetaMessage::EndOfTrack));
        out_tracks.push(evs);
    }

    let mut smf = Smf::new(Header::new(
        Format::Parallel,
        Timing::Metrical(u15::new(PPQ)),
    ));
    smf.tracks = out_tracks;
    let mut bytes = Vec::new();
    // Writing to a Vec cannot fail.
    let _ = smf.write_std(&mut bytes);
    bytes
}

pub fn export_file(project: &Project, tracks: Option<&[Id]>, path: &Path) -> Result<()> {
    crate::write_atomic(path, &export(project, tracks))
}

fn meta(m: MetaMessage<'_>) -> TrackEvent<'_> {
    TrackEvent {
        delta: u28::new(0),
        kind: TrackEventKind::Meta(m),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(pitch: u8, start: f64, length: f64, velocity: f32) -> NoteSpec {
        NoteSpec {
            pitch,
            start,
            length,
            velocity,
        }
    }

    fn song() -> Project {
        let mut p = Project::default();
        p.tempo_bpm = 100.0;
        p.time_signature = (3, 4);
        let track = apply(
            &mut p,
            &Command::AddTrack {
                name: "Lead".into(),
                kind: TrackKind::Instrument,
                color: None,
                index: None,
            },
        )
        .unwrap()
        .created[0];
        let clip = apply(
            &mut p,
            &Command::AddMidiClip {
                track,
                start: 2.0,
                length: 3.0,
                name: None,
            },
        )
        .unwrap()
        .created[0];
        let notes = vec![
            n(60, 0.0, 0.5, 0.8),
            n(64, 0.5, 1.5, 0.5),
            // Runs past the clip's end: cut to it.
            n(67, 2.5, 4.0, 1.0),
        ];
        apply(&mut p, &Command::AddNotes { clip, notes }).unwrap();
        p
    }

    #[test]
    fn the_tempo_map_goes_out_and_comes_back() {
        let mut song = song();
        for (beat, bpm) in [(8.0, 120.0), (16.5, 90.5)] {
            apply(&mut song, &Command::AddTempoChange { beat, bpm }).unwrap();
        }
        let bytes = export(&song, None);
        let smf = Smf::parse(&bytes).unwrap();
        let tempos = smf.tracks[0]
            .iter()
            .filter(|e| matches!(e.kind, TrackEventKind::Meta(MetaMessage::Tempo(_))))
            .count();
        assert_eq!(tempos, 3, "the start and both changes");

        let imp = import(&Project::default(), &bytes, &ImportOptions::default()).unwrap();
        let mut p = Project::default();
        for c in &imp.commands {
            apply(&mut p, c).unwrap();
        }
        assert_eq!(p.tempo_bpm, 100.0);
        let got: Vec<(f64, f64)> = p.tempo_changes.iter().map(|c| (c.beat, c.bpm)).collect();
        assert_eq!(got, vec![(8.0, 120.0), (16.5, 90.5)]);
        // Into a project that keeps its own tempo, the file's map is left out too.
        let opts = ImportOptions {
            set_tempo: Some(false),
            ..Default::default()
        };
        let imp = import(&Project::default(), &bytes, &opts).unwrap();
        assert!(!imp
            .commands
            .iter()
            .any(|c| matches!(c, Command::AddTempoChange { .. })));
    }

    #[test]
    fn meter_changes_go_out_and_come_back() {
        let mut song = song();
        apply(
            &mut song,
            &Command::AddMeterChange {
                beat: 9.0,
                numerator: 7,
                denominator: 8,
            },
        )
        .unwrap();
        apply(
            &mut song,
            &Command::AddMeterChange {
                beat: 12.5,
                numerator: 4,
                denominator: 4,
            },
        )
        .unwrap();
        apply(
            &mut song,
            &Command::AddTempoChange {
                beat: 9.0,
                bpm: 140.0,
            },
        )
        .unwrap();
        let bytes = export(&song, None);
        let imp = import(&Project::default(), &bytes, &ImportOptions::default()).unwrap();
        let mut p = Project::default();
        for c in &imp.commands {
            apply(&mut p, c).unwrap();
        }
        assert_eq!(p.time_signature, (3, 4));
        assert_eq!(p.meter_changes, song.meter_changes);
        assert_eq!(p.meter_at(10.0), (7, 8));
        assert_eq!(p.meter_at(20.0), (4, 4));
        assert_eq!(p.tempo_changes, song.tempo_changes);
        // Exported again, the file is the same.
        assert_eq!(export(&p, None).len(), bytes.len());
    }

    #[test]
    fn export_then_import_keeps_notes_tempo_and_meter() {
        let bytes = export(&song(), None);
        let imp = import(&Project::default(), &bytes, &ImportOptions::default()).unwrap();
        assert_eq!(imp.tracks, 1);
        assert_eq!(imp.notes, 3);
        assert_eq!(imp.tempo_bpm, Some(100.0));

        let mut p = Project::default();
        for c in &imp.commands {
            apply(&mut p, c).unwrap();
        }
        assert_eq!(p.tempo_bpm, 100.0);
        assert_eq!(p.time_signature, (3, 4));
        assert_eq!(p.tracks[0].name, "Lead");
        assert!(p.tracks[0].instrument.is_some());
        let ClipContent::Midi { notes } = &p.clips[0].content else {
            panic!("not a MIDI clip");
        };
        // One clip from beat 0: the notes keep their song times (clip at 2 + offsets).
        let got: Vec<(u8, f64, f64)> = notes.iter().map(|n| (n.pitch, n.start, n.length)).collect();
        assert_eq!(got, vec![(60, 2.0, 0.5), (64, 2.5, 1.5), (67, 4.5, 0.5)]);
        assert!((notes[1].velocity - 0.5).abs() < 0.01);
        // Bars of 3 beats; the notes end at 5, so two bars.
        assert_eq!(p.clips[0].length, 6.0);
    }

    #[test]
    fn muted_notes_are_left_out_of_the_export() {
        let mut p = song();
        let ClipContent::Midi { notes } = &p.clips[0].content else {
            panic!("not a MIDI clip");
        };
        let (clip, muted) = (p.clips[0].id, notes[1].id);
        let cmd = Command::SetNotesMuted {
            clip,
            notes: vec![muted],
            muted: true,
        };
        apply(&mut p, &cmd).unwrap();
        let imp = import(
            &Project::default(),
            &export(&p, None),
            &ImportOptions::default(),
        )
        .unwrap();
        assert_eq!(imp.notes, 2, "the muted E4 is not in the file");
    }

    #[test]
    fn imports_into_an_existing_project_without_touching_it() {
        let base = song();
        let bytes = export(&base, None);
        let opts = ImportOptions {
            at: 8.0,
            ..Default::default()
        };
        let imp = import(&base, &bytes, &opts).unwrap();
        // The tempo is left alone when importing into a project that has clips.
        assert!(imp.tempo_bpm.is_none());
        assert_eq!(imp.file_tempo_bpm, Some(100.0));
        let mut p = base.clone();
        for c in &imp.commands {
            apply(&mut p, c).unwrap();
        }
        assert_eq!(p.tracks.len(), 2);
        assert_eq!(p.clips[1].start, 8.0);
        assert!(import(&base, b"not midi", &opts).is_err());
    }
}
