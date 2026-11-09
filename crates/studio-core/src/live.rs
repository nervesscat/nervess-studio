//! What live input and recording save in the project: controller mappings (MIDI learn), the
//! metronome, and the takes of a loop recording. The live side itself (ports, the recorder, the
//! click) is `studio-io`; this is only the saved model and the commands' work on it.

use crate::command::{CommandError, NoteSpec};
use crate::model::*;
use serde::{Deserialize, Serialize};

/// A controller mapping made by MIDI learn: control change `cc` (on `channel`, or on any channel)
/// drives `target`. `min`/`max` are the part of the target's range the controller sweeps, as
/// fractions 0..1 of that range; `min > max` inverts the control.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MidiMapping {
    pub id: Id,
    /// MIDI channel 0..15, or `None` for any channel.
    pub channel: Option<u8>,
    pub cc: u8,
    pub target: MappingTarget,
    #[serde(default)]
    pub min: f32,
    #[serde(default = "one")]
    pub max: f32,
}

fn one() -> f32 {
    1.0
}

/// What a controller can drive: any device parameter or mixer control.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum MappingTarget {
    Param { device: Id, param: String },
    Bypass { device: Id },
    TrackVolume { track: Id },
    TrackPan { track: Id },
    TrackMute { track: Id },
    TrackSolo { track: Id },
    TrackArmed { track: Id },
    MasterVolume,
    Tempo,
}

impl MappingTarget {
    /// Whether what it points at still exists.
    pub fn exists(&self, p: &Project) -> bool {
        match self {
            Self::Param { device, .. } | Self::Bypass { device } => p.device(*device).is_some(),
            Self::TrackVolume { track }
            | Self::TrackPan { track }
            | Self::TrackMute { track }
            | Self::TrackSolo { track }
            | Self::TrackArmed { track } => p.track(*track).is_some(),
            Self::MasterVolume | Self::Tempo => true,
        }
    }
}

/// The metronome. It clicks only in the live output, never in a render or bounce.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Metronome {
    pub enabled: bool,
    /// Click level, -60..+6 dB.
    pub volume_db: f32,
    /// A higher, louder click on the first beat of each bar.
    pub accent: bool,
    pub sound: ClickSound,
    pub output: ClickOutput,
    /// Bars of click before a recording starts (0 = none), 0..8.
    pub count_in_bars: u8,
    /// Click only while recording or counting in.
    pub only_while_recording: bool,
}

impl Default for Metronome {
    fn default() -> Self {
        Self {
            enabled: false,
            volume_db: -6.0,
            accent: true,
            sound: ClickSound::Click,
            output: ClickOutput::Master,
            count_in_bars: 1,
            only_while_recording: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClickSound {
    /// A short filtered noise tick.
    #[default]
    Click,
    /// A sine blip (1 kHz, accent 1.5 kHz).
    Beep,
    /// A woodblock-like resonant knock.
    Wood,
}

/// Where the click goes: mixed into the master, or to its own pair of output channels (a cue
/// mix for headphones) so it never reaches the main outs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClickOutput {
    #[default]
    Master,
    /// Output channels `first` and `first + 1` (0-based) of the audio device.
    Cue { first: u16 },
}

/// One pass of a recording, kept so the human can pick the best one. A clip's `content` is the
/// working copy of its active take.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Take {
    pub id: Id,
    pub name: String,
    pub content: ClipContent,
    /// For a comp (see `comp.rs`): which take plays where. Empty for a recorded take.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub comp: Vec<crate::comp::CompSegment>,
}

/// How a recording treats what is already there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecordMode {
    /// Adds to what is there.
    #[default]
    Overdub,
    /// Clears what is there inside the recorded span first.
    Replace,
    /// Keeps every pass: recording over a clip adds the new pass as a take of it (what was
    /// there becomes "Take 1"), to pick from or comp later. An audio recording joins the audio
    /// clip that starts where it starts; elsewhere it is a new clip, as with `Overdub`.
    Takes,
}

/// One audio take: where in the recorded file it starts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AudioTake {
    pub offset_seconds: f64,
}

const EPS: f64 = 1e-9;

/// Gives a copied clip's takes (and their notes) ids of their own, keeping which one is active.
pub(crate) fn fresh_take_ids(p: &mut Project, clip: &mut Clip) {
    for t in clip.takes.iter_mut() {
        let old = t.id;
        t.id = p.alloc_id();
        if clip.active_take == Some(old) {
            clip.active_take = Some(t.id);
        }
        if let ClipContent::Midi { notes } = &mut t.content {
            for n in notes.iter_mut() {
                n.id = p.alloc_id();
            }
        }
    }
}

fn notes_of(c: &ClipContent) -> Vec<Note> {
    match c {
        ClipContent::Midi { notes } => notes.clone(),
        ClipContent::Audio { .. } => Vec::new(),
    }
}

/// `RecordMidi`: lands a MIDI recording on `track`, into the MIDI clip under `start` (extended to
/// fit) or a new clip. Each of `takes` is one pass; the last becomes the clip's content.
pub(crate) fn record_midi(
    p: &mut Project,
    track: Id,
    start: Beats,
    length: Beats,
    mode: RecordMode,
    takes: &[Vec<NoteSpec>],
    created: &mut Vec<Id>,
) -> Result<(), CommandError> {
    let t = p.track(track).ok_or(CommandError::NoTrack(track))?;
    if t.kind != TrackKind::Instrument {
        return Err(CommandError::Invalid(
            "MIDI recordings go on instrument tracks".into(),
        ));
    }
    if takes.is_empty() {
        return Err(CommandError::Invalid("a recording needs a take".into()));
    }
    let end = start + length;
    let existing = p
        .clips
        .iter()
        .rposition(|c| {
            c.track == track
                && matches!(c.content, ClipContent::Midi { .. })
                && c.start <= start + EPS
                && start < c.start + c.length - EPS
        })
        .map(|i| p.clips[i].id);
    let clip_id = match existing {
        Some(id) => id,
        None => {
            let id = p.alloc_id();
            p.clips.push(Clip {
                id,
                track,
                name: "Recording".into(),
                start,
                length,
                content: ClipContent::Midi { notes: Vec::new() },
                takes: Vec::new(),
                active_take: None,
                link: None,
                controllers: Vec::new(),
                envelopes: Vec::new(),
            });
            created.push(id);
            id
        }
    };
    let clip = p.clip_mut(clip_id).unwrap();
    // Edits made since the active take was loaded belong to it.
    if let Some(active) = clip.active_take {
        let content = clip.content.clone();
        if let Some(t) = clip.takes.iter_mut().find(|t| t.id == active) {
            t.content = content;
        }
    }
    let clip = p.clip(clip_id).unwrap();
    let offset = start - clip.start;
    let mut base = notes_of(&clip.content);
    if mode == RecordMode::Replace {
        base.retain(|n| {
            let at = clip.start + n.start;
            !(at >= start - EPS && at < end - EPS)
        });
    }
    if mode == RecordMode::Takes {
        // What was there is a take of its own; the new passes hold only what was played.
        if clip.takes.is_empty() && !base.is_empty() {
            let id = p.alloc_id();
            created.push(id);
            let clip = p.clip_mut(clip_id).unwrap();
            clip.takes.push(Take {
                id,
                name: "Take 1".into(),
                content: clip.content.clone(),
                comp: Vec::new(),
            });
            clip.active_take = Some(id);
        }
        base.clear();
    }
    let clip = p.clip(clip_id).unwrap();
    let first_number = clip.takes.len() + 1;
    let mut new_takes = Vec::with_capacity(takes.len());
    for (i, take) in takes.iter().enumerate() {
        let mut notes = base.clone();
        for n in take {
            notes.push(Note {
                id: p.alloc_id(),
                pitch: n.pitch,
                start: offset + n.start,
                length: n.length,
                velocity: n.velocity,
                muted: false,
            });
        }
        notes.sort_by(|a, b| a.start.total_cmp(&b.start).then(a.pitch.cmp(&b.pitch)));
        let id = p.alloc_id();
        created.push(id);
        new_takes.push(Take {
            id,
            name: format!("Take {}", first_number + i),
            content: ClipContent::Midi { notes },
            comp: Vec::new(),
        });
    }
    let clip = p.clip_mut(clip_id).unwrap();
    clip.length = clip.length.max(end - clip.start);
    // Takes are only worth keeping when there is a choice; one pass just becomes the content.
    let last = new_takes.last().unwrap();
    clip.content = last.content.clone();
    if new_takes.len() > 1 || !clip.takes.is_empty() {
        clip.active_take = Some(last.id);
        clip.takes.extend(new_takes);
    }
    Ok(())
}

/// `RecordAudio`: one recorded file becomes a clip at `start`; with several takes (a loop
/// recording into one long file) each take plays the file from its own offset.
#[allow(clippy::too_many_arguments)]
pub(crate) fn record_audio(
    p: &mut Project,
    track: Id,
    start: Beats,
    length: Beats,
    source: &str,
    mode: RecordMode,
    takes: &[AudioTake],
    created: &mut Vec<Id>,
) -> Result<(), CommandError> {
    let t = p.track(track).ok_or(CommandError::NoTrack(track))?;
    if t.kind != TrackKind::Audio {
        return Err(CommandError::Invalid(
            "audio recordings go on audio tracks".into(),
        ));
    }
    if source.is_empty() {
        return Err(CommandError::Invalid("no source file".into()));
    }
    let offsets: Vec<f64> = if takes.is_empty() {
        vec![0.0]
    } else {
        takes.iter().map(|t| t.offset_seconds).collect()
    };
    if offsets.iter().any(|o| !o.is_finite() || *o < 0.0) {
        return Err(CommandError::Invalid("take offsets must be >= 0".into()));
    }
    let end = start + length;
    let content = |offset_seconds: f64| ClipContent::Audio {
        source: source.to_string(),
        offset_seconds,
        gain_db: 0.0,
        fade_in_beats: 0.0,
        fade_out_beats: 0.0,
        props: Default::default(),
        warp: Default::default(),
    };
    if mode == RecordMode::Takes {
        let into = p.clips.iter().position(|c| {
            c.track == track
                && matches!(c.content, ClipContent::Audio { .. })
                && (c.start - start).abs() < EPS
        });
        if let Some(i) = into {
            let first = p.clips[i].takes.is_empty().then(|| p.alloc_id());
            let ids: Vec<Id> = offsets.iter().map(|_| p.alloc_id()).collect();
            created.extend(first.iter().chain(&ids));
            let clip = &mut p.clips[i];
            if let Some(active) = clip.active_take {
                let now = clip.content.clone();
                if let Some(t) = clip.takes.iter_mut().find(|t| t.id == active) {
                    t.content = now;
                }
            }
            if let Some(id) = first {
                clip.takes.push(Take {
                    id,
                    name: "Take 1".into(),
                    content: clip.content.clone(),
                    comp: Vec::new(),
                });
            }
            let n = clip.takes.len();
            for (k, (id, o)) in ids.iter().zip(&offsets).enumerate() {
                clip.takes.push(Take {
                    id: *id,
                    name: format!("Take {}", n + k + 1),
                    content: content(*o),
                    comp: Vec::new(),
                });
            }
            clip.content = content(*offsets.last().unwrap());
            clip.active_take = ids.last().copied();
            clip.length = clip.length.max(length);
            return Ok(());
        }
    }
    if mode == RecordMode::Replace {
        p.clips.retain(|c| {
            !(c.track == track
                && matches!(c.content, ClipContent::Audio { .. })
                && c.start >= start - EPS
                && c.start + c.length <= end + EPS)
        });
    }
    let id = p.alloc_id();
    created.push(id);
    let mut clip_takes = Vec::new();
    if offsets.len() > 1 {
        for (i, o) in offsets.iter().enumerate() {
            let tid = p.alloc_id();
            created.push(tid);
            clip_takes.push(Take {
                id: tid,
                name: format!("Take {}", i + 1),
                content: content(*o),
                comp: Vec::new(),
            });
        }
    }
    p.clips.push(Clip {
        id,
        track,
        name: "Recording".into(),
        start,
        length,
        content: content(*offsets.last().unwrap()),
        active_take: clip_takes.last().map(|t| t.id),
        takes: clip_takes,
        link: None,
        controllers: Vec::new(),
        envelopes: Vec::new(),
    });
    Ok(())
}

/// `SelectTake`: keeps the clip's current content in its active take, then loads `take`.
pub(crate) fn select_take(p: &mut Project, clip: Id, take: Id) -> Result<(), CommandError> {
    let c = p.clip_mut(clip).ok_or(CommandError::NoClip(clip))?;
    let i = c
        .takes
        .iter()
        .position(|t| t.id == take)
        .ok_or_else(|| CommandError::Invalid(format!("clip {clip} has no take {take}")))?;
    if let Some(active) = c.active_take {
        if let Some(t) = c.takes.iter_mut().find(|t| t.id == active) {
            t.content = c.content.clone();
        }
    }
    c.content = c.takes[i].content.clone();
    c.active_take = Some(take);
    Ok(())
}

/// `RemoveTake`: drops a take; removing the active one keeps the clip's content as it is.
pub(crate) fn remove_take(p: &mut Project, clip: Id, take: Id) -> Result<(), CommandError> {
    let c = p.clip_mut(clip).ok_or(CommandError::NoClip(clip))?;
    let before = c.takes.len();
    c.takes.retain(|t| t.id != take);
    if c.takes.len() == before {
        return Err(CommandError::Invalid(format!(
            "clip {clip} has no take {take}"
        )));
    }
    if c.active_take == Some(take) {
        c.active_take = None;
    }
    Ok(())
}

/// `AddMidiMapping`: one controller drives one target, so a mapping for the same CC and channel
/// replaces the old one.
pub(crate) fn add_mapping(
    p: &mut Project,
    channel: Option<u8>,
    cc: u8,
    target: &MappingTarget,
    min: f32,
    max: f32,
    created: &mut Vec<Id>,
) -> Result<(), CommandError> {
    if channel.is_some_and(|c| c > 15) {
        return Err(CommandError::Invalid("MIDI channel must be 0..15".into()));
    }
    // 120..127 are channel mode messages (All Notes Off and the like), not controls.
    if cc > 119 {
        return Err(CommandError::Invalid(
            "CC must be 0..119 (120..127 are channel mode messages)".into(),
        ));
    }
    if !(0.0..=1.0).contains(&min) || !(0.0..=1.0).contains(&max) {
        return Err(CommandError::Invalid("mapping range must be 0..1".into()));
    }
    if !target.exists(p) {
        return Err(CommandError::Invalid(
            "mapping target does not exist".into(),
        ));
    }
    p.midi_mappings
        .retain(|m| !(m.cc == cc && m.channel == channel));
    let id = p.alloc_id();
    p.midi_mappings.push(MidiMapping {
        id,
        channel,
        cc,
        target: target.clone(),
        min,
        max,
    });
    created.push(id);
    Ok(())
}

pub(crate) fn remove_mapping(p: &mut Project, mapping: Id) -> Result<(), CommandError> {
    let before = p.midi_mappings.len();
    p.midi_mappings.retain(|m| m.id != mapping);
    if p.midi_mappings.len() == before {
        return Err(CommandError::Invalid(format!("no MIDI mapping {mapping}")));
    }
    Ok(())
}

pub(crate) fn set_metronome(p: &mut Project, m: &Metronome) -> Result<(), CommandError> {
    if !m.volume_db.is_finite() {
        return Err(CommandError::Invalid("value must be finite".into()));
    }
    if m.count_in_bars > 8 {
        return Err(CommandError::Invalid("count-in is 0..8 bars".into()));
    }
    p.metronome = Metronome {
        volume_db: m.volume_db.clamp(-60.0, 6.0),
        ..m.clone()
    };
    Ok(())
}

/// Drops mappings whose track or device is gone.
pub(crate) fn prune_mappings(p: &mut Project) {
    let keep: Vec<bool> = p.midi_mappings.iter().map(|m| m.target.exists(p)).collect();
    let mut k = keep.into_iter();
    p.midi_mappings.retain(|_| k.next().unwrap());
}

#[cfg(test)]
mod tests {
    use crate::*;

    fn session() -> Session {
        Session::new(Project::default())
    }

    fn add_synth_track(s: &mut Session) -> Id {
        let me = Actor::human();
        let t = s
            .execute(
                &me,
                Source::Ui,
                Command::AddTrack {
                    name: "Lead".into(),
                    kind: TrackKind::Instrument,
                    color: None,
                    index: None,
                },
            )
            .unwrap()
            .created[0];
        s.execute(
            &me,
            Source::Ui,
            Command::SetInstrument {
                track: t,
                kind: "synth.basic".into(),
                name: None,
            },
        )
        .unwrap();
        t
    }

    fn note(pitch: u8, start: f64) -> NoteSpec {
        NoteSpec {
            pitch,
            start,
            length: 0.5,
            velocity: 0.8,
        }
    }

    fn clip_notes(s: &Session, clip: Id) -> Vec<(u8, f64)> {
        match &s.project().clip(clip).unwrap().content {
            ClipContent::Midi { notes } => notes.iter().map(|n| (n.pitch, n.start)).collect(),
            ClipContent::Audio { .. } => panic!("not midi"),
        }
    }

    #[test]
    fn duplicated_clips_and_tracks_give_takes_ids_of_their_own() {
        let mut s = session();
        let me = Actor::human();
        let t = add_synth_track(&mut s);
        let rec = Command::RecordMidi {
            track: t,
            start: 0.0,
            length: 4.0,
            mode: RecordMode::Overdub,
            takes: vec![vec![note(60, 0.0)], vec![note(62, 1.0)]],
        };
        s.execute(&me, Source::Ui, rec).unwrap();
        let clip = s.project().clips[0].id;
        s.execute(
            &me,
            Source::Ui,
            Command::DuplicateClip {
                clip,
                start: None,
                track: None,
            },
        )
        .unwrap();
        s.execute(
            &me,
            Source::Ui,
            Command::DuplicateTrack {
                track: t,
                name: None,
            },
        )
        .unwrap();
        let p = s.project();
        assert_eq!(p.clips.len(), 4);
        let mut ids = std::collections::BTreeSet::new();
        for c in &p.clips {
            assert_eq!(c.takes.len(), 2);
            assert_eq!(c.active_take, Some(c.takes[1].id));
            for t in &c.takes {
                assert!(ids.insert(t.id), "take id {} used twice", t.id);
            }
        }
    }

    #[test]
    fn a_split_or_a_join_commits_the_playing_take() {
        let mut s = session();
        let me = Actor::human();
        let t = add_synth_track(&mut s);
        let rec = Command::RecordMidi {
            track: t,
            start: 0.0,
            length: 4.0,
            mode: RecordMode::Overdub,
            takes: vec![vec![note(60, 0.0)], vec![note(62, 0.0), note(64, 3.0)]],
        };
        s.execute(&me, Source::Ui, rec).unwrap();
        let clip = s.project().clips[0].id;
        s.execute(&me, Source::Ui, Command::SplitClip { clip, at: 2.0 })
            .unwrap();
        let p = s.project();
        assert_eq!(p.clips.len(), 2);
        for c in &p.clips {
            assert!(c.takes.is_empty() && c.active_take.is_none());
        }
        // The parts play the take that was playing.
        assert_eq!(clip_notes(&s, clip), vec![(62, 0.0)]);
        // Joined again: one clip with the notes and no takes. Undo brings them back.
        let right = s.project().clips[1].id;
        s.execute(
            &me,
            Source::Ui,
            Command::JoinClips {
                clips: vec![clip, right],
            },
        )
        .unwrap();
        let c = s.project().clip(clip).unwrap();
        assert!(c.takes.is_empty());
        assert_eq!(clip_notes(&s, clip).len(), 2);
        assert!(s.undo(&me, Source::Ui));
        assert!(s.undo(&me, Source::Ui));
        assert_eq!(s.project().clip(clip).unwrap().takes.len(), 2);
    }

    #[test]
    fn a_recording_makes_a_clip_and_loop_passes_become_takes() {
        let mut s = session();
        let me = Actor::human();
        let t = add_synth_track(&mut s);
        let out = s
            .execute(
                &me,
                Source::Ui,
                Command::RecordMidi {
                    track: t,
                    start: 4.0,
                    length: 4.0,
                    mode: RecordMode::Overdub,
                    takes: vec![vec![note(60, 0.0)], vec![note(62, 1.0), note(64, 2.0)]],
                },
            )
            .unwrap();
        let clip = out.created[0];
        let c = s.project().clip(clip).unwrap();
        assert_eq!((c.start, c.length, c.takes.len()), (4.0, 4.0, 2));
        assert_eq!(c.active_take, Some(c.takes[1].id));
        assert_eq!(clip_notes(&s, clip), vec![(62, 1.0), (64, 2.0)]);

        // Edit the active take, switch to the first, switch back: the edit is kept.
        let first = c.takes[0].id;
        let second = c.takes[1].id;
        s.execute(
            &me,
            Source::Ui,
            Command::AddNotes {
                clip,
                notes: vec![note(67, 3.0)],
            },
        )
        .unwrap();
        s.execute(&me, Source::Ui, Command::SelectTake { clip, take: first })
            .unwrap();
        assert_eq!(clip_notes(&s, clip), vec![(60, 0.0)]);
        s.execute(&me, Source::Ui, Command::SelectTake { clip, take: second })
            .unwrap();
        assert_eq!(clip_notes(&s, clip).len(), 3);
        s.execute(&me, Source::Ui, Command::RemoveTake { clip, take: first })
            .unwrap();
        assert_eq!(s.project().clip(clip).unwrap().takes.len(), 1);

        // The whole recording is one undo step.
        s.undo(&me, Source::Ui);
        s.undo(&me, Source::Ui);
        s.undo(&me, Source::Ui);
        s.undo(&me, Source::Ui);
        s.undo(&me, Source::Ui);
        assert!(s.project().clips.is_empty());
    }

    #[test]
    fn recording_into_a_clip_overdubs_or_replaces_inside_the_span() {
        let mut s = session();
        let me = Actor::human();
        let t = add_synth_track(&mut s);
        let clip = s
            .execute(
                &me,
                Source::Ui,
                Command::AddMidiClip {
                    track: t,
                    start: 0.0,
                    length: 4.0,
                    name: None,
                },
            )
            .unwrap()
            .created[0];
        s.execute(
            &me,
            Source::Ui,
            Command::AddNotes {
                clip,
                notes: vec![note(48, 0.0), note(50, 2.5)],
            },
        )
        .unwrap();
        let rec = |mode| Command::RecordMidi {
            track: t,
            start: 2.0,
            length: 4.0,
            mode,
            takes: vec![vec![note(72, 0.0), note(74, 3.0)]],
        };
        s.execute(&me, Source::Ui, rec(RecordMode::Overdub))
            .unwrap();
        // Into the existing clip, extended to 6 beats, with no takes for a single pass.
        assert_eq!(s.project().clips.len(), 1);
        let c = s.project().clip(clip).unwrap();
        assert_eq!((c.length, c.takes.len()), (6.0, 0));
        assert_eq!(
            clip_notes(&s, clip),
            vec![(48, 0.0), (72, 2.0), (50, 2.5), (74, 5.0)]
        );
        s.undo(&me, Source::Ui);
        s.execute(&me, Source::Ui, rec(RecordMode::Replace))
            .unwrap();
        assert_eq!(clip_notes(&s, clip), vec![(48, 0.0), (72, 2.0), (74, 5.0)]);
    }

    #[test]
    fn takes_mode_keeps_what_was_there_and_each_pass_as_a_take() {
        let mut s = session();
        let me = Actor::human();
        let t = add_synth_track(&mut s);
        let rec = |notes: Vec<NoteSpec>| Command::RecordMidi {
            track: t,
            start: 0.0,
            length: 4.0,
            mode: RecordMode::Takes,
            takes: vec![notes],
        };
        let clip = s
            .execute(&me, Source::Ui, rec(vec![note(60, 0.0)]))
            .unwrap()
            .created[0];
        // One pass on an empty spot: a plain clip, no takes yet.
        assert!(s.project().clip(clip).unwrap().takes.is_empty());
        s.execute(&me, Source::Ui, rec(vec![note(62, 1.0)]))
            .unwrap();
        let c = s.project().clip(clip).unwrap();
        let names: Vec<&str> = c.takes.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["Take 1", "Take 2"]);
        assert_eq!(c.active_take, Some(c.takes[1].id));
        assert_eq!(
            clip_notes(&s, clip),
            vec![(62, 1.0)],
            "only what was played"
        );
        s.execute(&me, Source::Ui, rec(vec![note(64, 2.0)]))
            .unwrap();
        let c = s.project().clip(clip).unwrap();
        assert_eq!(c.takes.len(), 3);
        let first = c.takes[0].id;
        s.execute(&me, Source::Ui, Command::SelectTake { clip, take: first })
            .unwrap();
        assert_eq!(clip_notes(&s, clip), vec![(60, 0.0)]);
        assert!(s.undo(&me, Source::Ui) && s.undo(&me, Source::Ui) && s.undo(&me, Source::Ui));
        assert!(s.project().clip(clip).unwrap().takes.is_empty());
    }

    #[test]
    fn takes_mode_stacks_audio_recordings_that_start_together() {
        let mut s = session();
        let me = Actor::human();
        let t = s
            .execute(
                &me,
                Source::Ui,
                Command::AddTrack {
                    name: "Vox".into(),
                    kind: TrackKind::Audio,
                    color: None,
                    index: None,
                },
            )
            .unwrap()
            .created[0];
        let rec = |start: f64, source: &str| Command::RecordAudio {
            track: t,
            start,
            length: 4.0,
            source: source.into(),
            mode: RecordMode::Takes,
            takes: vec![],
        };
        let clip = s
            .execute(&me, Source::Ui, rec(4.0, "a.wav"))
            .unwrap()
            .created[0];
        s.execute(&me, Source::Ui, rec(4.0, "b.wav")).unwrap();
        let c = s.project().clip(clip).unwrap();
        assert_eq!(s.project().clips.len(), 1);
        assert_eq!(c.takes.len(), 2);
        let source = |c: &ClipContent| match c {
            ClipContent::Audio { source, .. } => source.clone(),
            _ => panic!(),
        };
        assert_eq!(source(&c.content), "b.wav");
        assert_eq!(source(&c.takes[0].content), "a.wav");
        // Elsewhere: a clip of its own.
        s.execute(&me, Source::Ui, rec(12.0, "c.wav")).unwrap();
        assert_eq!(s.project().clips.len(), 2);
    }

    #[test]
    fn audio_recording_with_takes_and_replace() {
        let mut s = session();
        let me = Actor::human();
        let t = s
            .execute(
                &me,
                Source::Ui,
                Command::AddTrack {
                    name: "Vox".into(),
                    kind: TrackKind::Audio,
                    color: None,
                    index: None,
                },
            )
            .unwrap()
            .created[0];
        let rec = |mode, takes| Command::RecordAudio {
            track: t,
            start: 0.0,
            length: 8.0,
            source: "recordings/vox.wav".into(),
            mode,
            takes,
        };
        s.execute(&me, Source::Ui, rec(RecordMode::Overdub, vec![]))
            .unwrap();
        let out = s
            .execute(
                &me,
                Source::Ui,
                rec(
                    RecordMode::Replace,
                    vec![
                        AudioTake {
                            offset_seconds: 0.0,
                        },
                        AudioTake {
                            offset_seconds: 4.0,
                        },
                    ],
                ),
            )
            .unwrap();
        assert_eq!(s.project().clips.len(), 1, "replace removed the first take");
        let c = s.project().clip(out.created[0]).unwrap();
        assert_eq!(c.takes.len(), 2);
        match &c.content {
            ClipContent::Audio { offset_seconds, .. } => assert_eq!(*offset_seconds, 4.0),
            _ => panic!(),
        }
        let midi = Command::RecordMidi {
            track: t,
            start: 0.0,
            length: 1.0,
            mode: RecordMode::Overdub,
            takes: vec![vec![]],
        };
        assert!(s.execute(&me, Source::Ui, midi).is_err());
    }

    #[test]
    fn midi_mappings_replace_by_cc_and_go_with_their_target() {
        let mut s = session();
        let me = Actor::human();
        let t = add_synth_track(&mut s);
        let dev = s
            .execute(
                &me,
                Source::Ui,
                Command::SetInstrument {
                    track: t,
                    kind: "synth.basic".into(),
                    name: None,
                },
            )
            .unwrap()
            .created[0];
        let map = |cc, target| Command::AddMidiMapping {
            channel: None,
            cc,
            target,
            min: None,
            max: None,
        };
        let param = MappingTarget::Param {
            device: dev,
            param: "cutoff".into(),
        };
        s.execute(&me, Source::Ui, map(74, param.clone())).unwrap();
        s.execute(
            &me,
            Source::Ui,
            map(74, MappingTarget::TrackVolume { track: t }),
        )
        .unwrap();
        s.execute(&me, Source::Ui, map(71, param)).unwrap();
        s.execute(&me, Source::Ui, map(7, MappingTarget::MasterVolume))
            .unwrap();
        assert_eq!(s.project().midi_mappings.len(), 3);
        // Channel mode messages and out-of-range CCs are not controls.
        for cc in [120, 123, 127, 200] {
            assert!(s
                .execute(&me, Source::Ui, map(cc, MappingTarget::MasterVolume))
                .is_err());
        }
        s.execute(&me, Source::Ui, map(119, MappingTarget::Tempo))
            .unwrap();
        assert!(s.undo(&me, Source::Ui));
        assert!(s
            .execute(
                &me,
                Source::Ui,
                map(1, MappingTarget::TrackPan { track: 999 })
            )
            .is_err());
        // A new instrument drops the mapping to the old one's param; removing the track the rest.
        s.execute(
            &me,
            Source::Ui,
            Command::SetInstrument {
                track: t,
                kind: "synth.basic".into(),
                name: None,
            },
        )
        .unwrap();
        assert_eq!(s.project().midi_mappings.len(), 2);
        s.execute(&me, Source::Ui, Command::RemoveTrack { track: t })
            .unwrap();
        let left: Vec<u8> = s.project().midi_mappings.iter().map(|m| m.cc).collect();
        assert_eq!(left, vec![7]);
        let id = s.project().midi_mappings[0].id;
        s.execute(&me, Source::Ui, Command::RemoveMidiMapping { mapping: id })
            .unwrap();
        assert!(s.project().midi_mappings.is_empty());
    }

    #[test]
    fn metronome_settings_save_and_old_projects_still_load() {
        let mut s = session();
        let me = Actor::human();
        let m = Metronome {
            enabled: true,
            volume_db: 40.0,
            output: ClickOutput::Cue { first: 2 },
            ..Metronome::default()
        };
        s.execute(&me, Source::Ui, Command::SetMetronome { metronome: m })
            .unwrap();
        assert!(s.project().metronome.enabled);
        assert_eq!(s.project().metronome.volume_db, 6.0);
        let json = serde_json::to_value(s.project()).unwrap();
        let back: Project = serde_json::from_value(json.clone()).unwrap();
        assert_eq!(&back, s.project());
        let mut old = json;
        let obj = old.as_object_mut().unwrap();
        obj.remove("metronome");
        obj.remove("midi_mappings");
        let back: Project = serde_json::from_value(old).unwrap();
        assert_eq!(back.metronome, Metronome::default());
    }
}
