//! MIDI recording: notes played live, timed against the transport, become one `RecordMidi`
//! command per armed instrument track when the recording stops.
//!
//! - Overdub or replace (the command does the work on the clip).
//! - Loop recording: each time the transport wraps the loop region a new pass starts; every pass
//!   is kept as a take of one clip spanning the loop, the last one playing.
//! - Punch in/out: only notes starting inside the punch region are kept, cut at its end.
//! - Quantise-on-record, and notes played just before the start (at the end of a count-in) are
//!   pulled onto it.

use crate::quantize::Quantize;
use serde::{Deserialize, Serialize};
use studio_core::{Beats, Command, Id, NoteSpec, RecordMode};

/// How recordings are made; the studio keeps one of these and the UI edits it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RecordSettings {
    pub mode: RecordMode,
    pub quantize: Option<Quantize>,
    /// Punch in/out region in beats.
    pub punch: Option<(Beats, Beats)>,
    /// Count in with the metronome's `count_in_bars` first.
    pub count_in: bool,
    /// When the selected audio input is heard.
    pub monitor: MonitorMode,
    /// Latency compensation for recorded audio, in ms: what was played along to the speakers
    /// arrives this late (output plus input latency), so it lands this much earlier.
    pub audio_offset_ms: f64,
    /// The same for live MIDI notes (usually just the output latency).
    pub midi_offset_ms: f64,
    /// Pre-roll: recording from a stop plays this many bars before the record point first
    /// (the song, not a click), and keeps only what is played from the point on. Replaces the
    /// count-in when set.
    pub pre_roll_bars: u32,
    /// Cycle merge: a MIDI loop recording adds each pass to the ones before (building a drum
    /// loop pass by pass) instead of keeping each pass as a take.
    pub loop_merge: bool,
}

/// Pre-roll is at most this many bars.
pub const MAX_PRE_ROLL_BARS: u32 = 16;

/// When the selected audio input is heard through the speakers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MonitorMode {
    /// Never: for hardware monitoring or a mixer that already sends the input to headphones.
    #[default]
    Off,
    /// While an audio track is armed, unless the transport plays without recording (then the
    /// track's recorded audio is heard instead, as a tape machine does).
    Auto,
    /// Always.
    On,
}

/// Latency compensation is capped at one second; more is a mistake, not a sound card.
pub const MAX_OFFSET_MS: f64 = 1000.0;

impl Default for RecordSettings {
    fn default() -> Self {
        Self {
            mode: RecordMode::Overdub,
            quantize: None,
            punch: None,
            count_in: true,
            monitor: MonitorMode::Off,
            audio_offset_ms: 0.0,
            midi_offset_ms: 0.0,
            pre_roll_bars: 0,
            loop_merge: false,
        }
    }
}

impl RecordSettings {
    /// These settings with the fields of `patch` (a JSON object) changed: absent fields stay,
    /// `null` clears `quantize` and `punch`. The UI and agents both edit settings this way.
    pub fn patched(&self, patch: &serde_json::Value) -> Result<Self, String> {
        let obj = patch
            .as_object()
            .ok_or("record settings are an object of the fields to change")?;
        let mut s = *self;
        for (k, v) in obj {
            fn take<T: serde::de::DeserializeOwned>(
                k: &str,
                v: &serde_json::Value,
            ) -> Result<T, String> {
                serde_json::from_value(v.clone()).map_err(|e| format!("`{k}`: {e}"))
            }
            match k.as_str() {
                "mode" => s.mode = take(k, v)?,
                "quantize" => {
                    let q: Option<Quantize> = take(k, v)?;
                    if q.is_some_and(|q| !q.valid()) {
                        return Err("quantize needs a grid > 0".into());
                    }
                    s.quantize = q;
                }
                "punch" => {
                    let p: Option<(Beats, Beats)> = take(k, v)?;
                    if p.is_some_and(|(a, b)| {
                        !(a.is_finite() && b.is_finite() && b > a && a >= 0.0)
                    }) {
                        return Err("punch needs 0 <= in < out".into());
                    }
                    s.punch = p;
                }
                "count_in" => s.count_in = take(k, v)?,
                "loop_merge" => s.loop_merge = take(k, v)?,
                "pre_roll_bars" => {
                    let bars: u32 = take(k, v)?;
                    if bars > MAX_PRE_ROLL_BARS {
                        return Err(format!("pre_roll_bars is 0..{MAX_PRE_ROLL_BARS}"));
                    }
                    s.pre_roll_bars = bars;
                }
                "monitor" => s.monitor = take(k, v)?,
                "audio_offset_ms" | "midi_offset_ms" => {
                    let ms: f64 = take(k, v)?;
                    if !(0.0..=MAX_OFFSET_MS).contains(&ms) {
                        return Err(format!("`{k}` is 0..{MAX_OFFSET_MS} ms"));
                    }
                    if k == "audio_offset_ms" {
                        s.audio_offset_ms = ms;
                    } else {
                        s.midi_offset_ms = ms;
                    }
                }
                _ => return Err(format!("unknown record setting `{k}`")),
            }
        }
        Ok(s)
    }

    /// The audio latency compensation in seconds, kept in range.
    pub fn audio_offset_seconds(&self) -> f64 {
        offset(self.audio_offset_ms)
    }

    /// The MIDI latency compensation in seconds, kept in range.
    pub fn midi_offset_seconds(&self) -> f64 {
        offset(self.midi_offset_ms)
    }

    /// The punch region if it is a real span.
    pub fn punch(&self) -> Option<(Beats, Beats)> {
        self.punch
            .filter(|(a, b)| a.is_finite() && b.is_finite() && b > a)
    }
}

fn offset(ms: f64) -> f64 {
    if ms.is_finite() {
        ms.clamp(0.0, MAX_OFFSET_MS) / 1000.0
    } else {
        0.0
    }
}

/// How early before the start a note still counts as played on it (the end of a count-in).
const EARLY: Beats = 0.125;
const EPS: Beats = 1e-9;

#[derive(Debug, Clone, Copy, PartialEq)]
struct RecNote {
    pitch: u8,
    velocity: f32,
    start: Beats,
    end: Beats,
}

/// One recording in progress. Feed it every note with the transport position it was played at.
#[derive(Debug, Clone)]
pub struct MidiRecorder {
    tracks: Vec<Id>,
    start: Beats,
    settings: RecordSettings,
    loop_region: Option<(Beats, Beats)>,
    /// Finished passes (loop recording), then the current one.
    passes: Vec<Vec<RecNote>>,
    /// Notes sounding now: (pitch, start, velocity).
    held: Vec<(u8, Beats, f32)>,
    last: Beats,
    wrapped: bool,
    /// The transport got to the start (it runs up to it during a pre-roll).
    reached: bool,
}

impl MidiRecorder {
    /// Starts recording on `tracks` from `start` (the position the transport plays from).
    pub fn new(
        tracks: Vec<Id>,
        start: Beats,
        settings: RecordSettings,
        loop_region: Option<(Beats, Beats)>,
    ) -> Self {
        let loop_region = loop_region.filter(|(a, b)| b > a && start < *b);
        Self {
            tracks,
            start,
            settings,
            loop_region,
            passes: vec![Vec::new()],
            held: Vec::new(),
            last: start,
            wrapped: false,
            reached: false,
        }
    }

    pub fn tracks(&self) -> &[Id] {
        &self.tracks
    }

    pub fn start(&self) -> Beats {
        self.start
    }

    /// Passes recorded so far (1 until the loop wraps).
    pub fn passes(&self) -> usize {
        self.passes.len()
    }

    /// Notes recorded so far, finished or held.
    pub fn note_count(&self) -> usize {
        self.passes.iter().map(Vec::len).sum::<usize>() + self.held.len()
    }

    /// Tells the recorder where the transport is; a jump backwards inside the loop region starts
    /// a new pass. Called by `note_on`/`note_off`, and should be called regularly while
    /// recording so a pass with nothing played in it still counts.
    pub fn observe(&mut self, beat: Beats) {
        // Before the start (a pre-roll) nothing counts, not even a jump back.
        if !self.reached {
            if beat + EPS < self.start - EARLY {
                return;
            }
            self.reached = true;
        }
        if let Some((a, b)) = self.loop_region {
            if beat + EPS < self.last && beat < b && self.last >= a {
                // Wrapped: what is held ends at the loop end.
                let held = std::mem::take(&mut self.held);
                let pass = self.passes.last_mut().unwrap();
                for (pitch, start, velocity) in held {
                    pass.push(RecNote {
                        pitch,
                        velocity,
                        start,
                        end: b,
                    });
                }
                self.passes.push(Vec::new());
                self.wrapped = true;
            }
        }
        self.last = beat;
    }

    pub fn note_on(&mut self, pitch: u8, velocity: f32, beat: Beats) {
        self.observe(beat);
        if beat < self.start - EARLY && !self.wrapped {
            return;
        }
        let beat = if self.wrapped {
            beat
        } else {
            beat.max(self.start)
        };
        // A retrigger of a held pitch ends the earlier note.
        self.end_held(pitch, beat);
        self.held.push((pitch, beat, velocity.clamp(0.0, 1.0)));
    }

    pub fn note_off(&mut self, pitch: u8, beat: Beats) {
        self.observe(beat);
        self.end_held(pitch, beat);
    }

    fn end_held(&mut self, pitch: u8, beat: Beats) {
        if let Some(i) = self.held.iter().position(|h| h.0 == pitch) {
            let (pitch, start, velocity) = self.held.remove(i);
            self.passes.last_mut().unwrap().push(RecNote {
                pitch,
                velocity,
                start,
                end: beat.max(start),
            });
        }
    }

    /// Ends the recording at `end` (the transport position at stop) and returns the commands
    /// that land it, one `RecordMidi` per track; empty if nothing was played.
    pub fn finish(mut self, end: Beats) -> Vec<Command> {
        self.observe(end);
        let held = std::mem::take(&mut self.held);
        for (pitch, start, velocity) in held {
            self.passes.last_mut().unwrap().push(RecNote {
                pitch,
                velocity,
                start,
                end: end.max(start),
            });
        }
        let (mut from, mut to) = match (self.wrapped, self.loop_region) {
            (true, Some((a, b))) => (a, b),
            _ => (self.start, end.max(self.start)),
        };
        if let Some((pi, po)) = self.settings.punch() {
            from = from.max(pi);
            to = to.min(po);
        }
        if to <= from + EPS {
            return Vec::new();
        }
        let q = self.settings.quantize.filter(Quantize::valid);
        let takes: Vec<Vec<NoteSpec>> = self
            .passes
            .iter()
            .map(|pass| {
                let mut notes: Vec<NoteSpec> = pass
                    .iter()
                    .filter_map(|n| {
                        let (mut s, mut len) = (n.start, n.end - n.start);
                        if let Some(q) = q {
                            (s, len) = q.apply(s, len);
                        }
                        // Quantising can pull a note just before the span onto its start.
                        if s < from - EPS || s >= to - EPS {
                            return None;
                        }
                        let s = s.max(from);
                        let len = len.min(to - s).max(1.0 / 64.0);
                        Some(NoteSpec {
                            pitch: n.pitch,
                            start: s - from,
                            length: len,
                            velocity: n.velocity,
                        })
                    })
                    .collect();
                notes.sort_by(|a, b| a.start.total_cmp(&b.start).then(a.pitch.cmp(&b.pitch)));
                notes
            })
            .filter(|t| !t.is_empty())
            .collect();
        // Cycle merge: every pass adds up into one.
        let takes = if self.settings.loop_merge && takes.len() > 1 {
            let mut all: Vec<NoteSpec> = takes.into_iter().flatten().collect();
            all.sort_by(|a, b| a.start.total_cmp(&b.start).then(a.pitch.cmp(&b.pitch)));
            vec![all]
        } else {
            takes
        };
        if takes.is_empty() {
            return Vec::new();
        }
        self.tracks
            .iter()
            .map(|&track| Command::RecordMidi {
                track,
                start: from,
                length: to - from,
                mode: self.settings.mode,
                takes: takes.clone(),
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use studio_core::{Actor, ClipContent, Project, Session, Source, TrackKind};

    fn takes(cmds: &[Command]) -> (Beats, Beats, Vec<Vec<NoteSpec>>) {
        match &cmds[0] {
            Command::RecordMidi {
                start,
                length,
                takes,
                ..
            } => (*start, *length, takes.clone()),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn notes_land_relative_to_the_start_and_early_ones_on_it() {
        let mut r = MidiRecorder::new(vec![7], 4.0, RecordSettings::default(), None);
        r.note_on(60, 0.8, 3.95); // end of the count-in
        r.note_off(60, 4.5);
        r.note_on(64, 0.5, 2.0); // far too early: ignored
        r.note_on(67, 1.0, 5.0);
        let cmds = r.finish(6.0); // 67 still held: ends at stop
        let (start, length, t) = takes(&cmds);
        assert_eq!((start, length, t.len()), (4.0, 2.0, 1));
        let n: Vec<_> = t[0].iter().map(|n| (n.pitch, n.start, n.length)).collect();
        assert_eq!(n, vec![(60, 0.0, 0.5), (67, 1.0, 1.0)]);
    }

    #[test]
    fn loop_passes_become_takes_and_a_held_note_ends_at_the_loop_end() {
        let mut r = MidiRecorder::new(vec![1, 2], 0.0, RecordSettings::default(), Some((0.0, 4.0)));
        r.note_on(60, 1.0, 1.0);
        r.note_off(60, 2.0);
        r.note_on(62, 1.0, 3.5);
        r.observe(3.99);
        r.note_off(62, 0.25); // wrapped
        r.note_on(64, 1.0, 1.0);
        r.note_off(64, 1.5);
        r.observe(3.9);
        r.observe(0.1); // a pass with nothing in it is dropped
        let cmds = r.finish(0.5);
        assert_eq!(cmds.len(), 2, "one command per armed track");
        let (start, length, t) = takes(&cmds);
        assert_eq!((start, length), (0.0, 4.0));
        assert_eq!(t.len(), 2);
        assert_eq!(t[0][1].pitch, 62);
        assert!((t[0][1].length - 0.5).abs() < 1e-9);
        assert_eq!(t[1].len(), 1);
        assert_eq!(t[1][0].pitch, 64);
    }

    #[test]
    fn cycle_merge_adds_the_loop_passes_into_one() {
        let settings = RecordSettings {
            loop_merge: true,
            ..RecordSettings::default()
        };
        let mut r = MidiRecorder::new(vec![1], 0.0, settings, Some((0.0, 4.0)));
        r.note_on(36, 1.0, 0.0); // kick on the first pass
        r.note_off(36, 0.25);
        r.observe(3.9);
        r.note_on(38, 1.0, 1.0); // snare on the second
        r.note_off(38, 1.25);
        r.observe(3.9);
        r.note_on(42, 1.0, 0.5); // hat on the third
        r.note_off(42, 0.75);
        let cmds = r.finish(1.0);
        let (start, length, t) = takes(&cmds);
        assert_eq!(
            (start, length, t.len()),
            (0.0, 4.0, 1),
            "one take: the passes merged"
        );
        let n: Vec<_> = t[0].iter().map(|n| (n.pitch, n.start)).collect();
        assert_eq!(n, vec![(36, 0.0), (42, 0.5), (38, 1.0)]);
        assert!(
            RecordSettings::default()
                .patched(&serde_json::json!({ "loop_merge": true }))
                .unwrap()
                .loop_merge
        );
    }

    #[test]
    fn settings_patch_changes_only_what_is_given() {
        let s = RecordSettings::default()
            .patched(
                &serde_json::json!({ "monitor": "auto", "punch": [1.0, 3.0], "midi_offset_ms": 8 }),
            )
            .unwrap();
        assert_eq!(
            (s.monitor, s.punch, s.midi_offset_ms),
            (MonitorMode::Auto, Some((1.0, 3.0)), 8.0)
        );
        assert!(s.count_in);
        let s = s.patched(&serde_json::json!({ "punch": null })).unwrap();
        assert_eq!(s.punch, None);
        for bad in [
            serde_json::json!({ "punch": [3.0, 1.0] }),
            serde_json::json!({ "audio_offset_ms": 5000 }),
            serde_json::json!({ "monitor": "loud" }),
            serde_json::json!({ "nope": 1 }),
            serde_json::json!([]),
        ] {
            assert!(s.patched(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn punch_and_quantise_shape_what_is_kept() {
        let settings = RecordSettings {
            punch: Some((2.0, 3.0)),
            quantize: Some(Quantize {
                grid: 0.5,
                strength: 1.0,
                ends: false,
            }),
            ..Default::default()
        };
        let mut r = MidiRecorder::new(vec![1], 0.0, settings, None);
        for (pitch, at) in [(60, 1.0), (61, 1.9), (62, 2.6), (63, 3.2)] {
            r.note_on(pitch, 1.0, at);
            r.note_off(pitch, at + 0.75);
        }
        let (start, length, t) = takes(&r.finish(4.0));
        assert_eq!((start, length), (2.0, 1.0));
        let n: Vec<_> = t[0].iter().map(|n| (n.pitch, n.start, n.length)).collect();
        // 61 quantises onto the punch-in; 62 to 2.5 and is cut at the punch-out.
        assert_eq!(n, vec![(61, 0.0, 0.75), (62, 0.5, 0.5)]);
    }

    #[test]
    fn nothing_played_records_nothing_and_a_recording_lands_as_one_undo_step() {
        let r = MidiRecorder::new(vec![1], 0.0, RecordSettings::default(), None);
        assert!(r.finish(4.0).is_empty());

        let mut s = Session::new(Project::default());
        let me = Actor::human();
        let t = s
            .execute(
                &me,
                Source::Ui,
                Command::AddTrack {
                    name: "Keys".into(),
                    kind: TrackKind::Instrument,
                    color: None,
                    index: None,
                },
            )
            .unwrap()
            .created[0];
        let mut r = MidiRecorder::new(vec![t], 0.0, RecordSettings::default(), Some((0.0, 2.0)));
        r.note_on(60, 1.0, 0.5);
        r.note_off(60, 1.0);
        r.observe(1.9);
        r.note_on(67, 1.0, 0.5);
        r.note_off(67, 1.0);
        s.execute_batch(&me, Source::Ui, r.finish(1.5)).unwrap();
        let clip = &s.project().clips[0];
        assert_eq!(clip.takes.len(), 2);
        match &clip.content {
            ClipContent::Midi { notes } => assert_eq!(notes[0].pitch, 67),
            other => panic!("{other:?}"),
        }
        s.undo(&me, Source::Ui);
        assert!(s.project().clips.is_empty());
    }
}
