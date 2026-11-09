//! Linked clips: copies of one pattern that share their content. An edit to the notes (or the
//! audio settings) of one linked clip is an edit to all of them; each keeps its own place,
//! length, track and name. [`Clip::link`] names the group; a group of one is no group.
//!
//! Linked clips hold equal content but their notes keep ids of their own, so a note id still
//! names one note in one clip. Cutting a linked clip (a split, a trim of its start, a time edit
//! across it, a join) makes the parts unique: they no longer hold the pattern.

use crate::command::{Command, CommandError, Outcome};
use crate::model::*;
use std::collections::BTreeMap;

/// `LinkClips`: the clips take the first one's content and join its link group (a new one if
/// it has none). They must all be MIDI or all audio.
pub(crate) fn link(p: &mut Project, clips: &[Id]) -> Result<(), CommandError> {
    let mut ids: Vec<Id> = Vec::new();
    for id in clips {
        p.clip(*id).ok_or(CommandError::NoClip(*id))?;
        if !ids.contains(id) {
            ids.push(*id);
        }
    }
    if ids.len() < 2 {
        return Err(CommandError::Invalid(
            "linking takes two clips or more".into(),
        ));
    }
    let first = p.clip(ids[0]).unwrap().clone();
    let midi = matches!(first.content, ClipContent::Midi { .. });
    if ids
        .iter()
        .any(|id| matches!(p.clip(*id).unwrap().content, ClipContent::Midi { .. }) != midi)
    {
        return Err(CommandError::Invalid(
            "MIDI and audio clips do not link".into(),
        ));
    }
    let group = match first.link {
        Some(g) => g,
        None => p.alloc_id(),
    };
    // Whole groups join: a clip already linked brings its siblings along.
    let joining: Vec<Option<Id>> = ids.iter().map(|id| p.clip(*id).unwrap().link).collect();
    for c in p.clips.iter_mut() {
        if ids.contains(&c.id) || (c.link.is_some() && joining.contains(&c.link)) {
            c.link = Some(group);
        }
    }
    sync_from(p, first.id);
    Ok(())
}

/// `MakeClipUnique`: the clip leaves its link group, keeping the content it has (a clip that is
/// not linked is already unique: nothing changes).
pub(crate) fn make_unique(p: &mut Project, clip: Id) -> Result<(), CommandError> {
    p.clip_mut(clip).ok_or(CommandError::NoClip(clip))?.link = None;
    Ok(())
}

/// The other clips in `clip`'s link group.
pub fn siblings(p: &Project, clip: Id) -> Vec<Id> {
    let Some(g) = p.clip(clip).and_then(|c| c.link) else {
        return Vec::new();
    };
    p.clips
        .iter()
        .filter(|c| c.link == Some(g) && c.id != clip)
        .map(|c| c.id)
        .collect()
}

/// Copies `clip`'s content to the other clips of its group. A sibling's notes keep their ids in
/// order where it has enough of them; any more get new ones.
pub(crate) fn sync_from(p: &mut Project, clip: Id) {
    let others = siblings(p, clip);
    if others.is_empty() {
        return;
    }
    let content = p.clip(clip).unwrap().content.clone();
    let controllers = p.clip(clip).unwrap().controllers.clone();
    for id in others {
        let old: Vec<Id> = match &p.clip(id).unwrap().content {
            ClipContent::Midi { notes } => notes.iter().map(|n| n.id).collect(),
            ClipContent::Audio { .. } => Vec::new(),
        };
        let mut new = content.clone();
        if let ClipContent::Midi { notes } = &mut new {
            for (i, n) in notes.iter_mut().enumerate() {
                n.id = match old.get(i) {
                    Some(id) => *id,
                    None => p.alloc_id(),
                };
            }
        }
        let c = p.clip_mut(id).unwrap();
        c.content = new;
        c.controllers = controllers.clone();
    }
    crate::envelopes::sync_links(p, clip);
}

/// Whether two contents are the same pattern: equal but for their notes' ids.
pub(crate) fn same_content(a: &ClipContent, b: &ClipContent) -> bool {
    match (a, b) {
        (ClipContent::Midi { notes: x }, ClipContent::Midi { notes: y }) => {
            x.len() == y.len()
                && x.iter()
                    .zip(y)
                    .all(|(m, n)| Note { id: 0, ..m.clone() } == Note { id: 0, ..n.clone() })
        }
        _ => a == b,
    }
}

fn unlink(p: &mut Project, clip: Id) {
    if let Some(c) = p.clip_mut(clip) {
        c.link = None;
    }
}

/// After every command: content edits reach the whole group, cuts make their parts unique, and
/// a group left with one clip is dissolved.
pub(crate) fn follow(p: &mut Project, cmd: &Command, out: &Outcome) {
    use Command::*;
    if !p.clips.iter().any(|c| c.link.is_some()) {
        return;
    }
    match cmd {
        AddNotes { clip, .. }
        | UpdateNote { clip, .. }
        | RemoveNotes { clip, .. }
        | SetNotesMuted { clip, .. }
        | SetNotes { clip, .. }
        | SetControllerLane { clip, .. }
        | TransformNotes { clip, .. }
        | SetAudioClip { clip, .. }
        | SetAudioWarp { clip, .. }
        | SetAudioPitch { clip, .. }
        | AddWarpMarker { clip, .. }
        | MoveWarpMarker { clip, .. }
        | RemoveWarpMarker { clip, .. }
        | SetAudioClipProps { clip, .. }
        | SetClipGainEnvelope { clip, .. }
        | SelectTake { clip, .. }
        | RemoveTake { clip, .. }
        | CompTakes { clip, .. } => sync_from(p, *clip),
        SetClipEnvelope { clip, .. } | RemoveClipEnvelope { clip, .. } => {
            crate::envelopes::sync_links(p, *clip)
        }
        RecordMidi {
            track,
            start,
            length,
            ..
        } => {
            // The pattern recorded into, if it was there before: its copies hear the take too.
            let into = p
                .clips
                .iter()
                .find(|c| {
                    c.track == *track
                        && c.link.is_some()
                        && !out.created.contains(&c.id)
                        && c.start <= *start + 1e-9
                        && c.start + c.length > *start
                        && c.start < start + length
                })
                .map(|c| c.id);
            if let Some(id) = into {
                sync_from(p, id);
            }
        }
        TrimClipStart { clip, .. } => unlink(p, *clip),
        JoinClips { clips } => {
            for c in clips {
                unlink(p, *c);
            }
        }
        _ => {}
    }
    tidy(p);
}

/// Dissolves link groups held by a single clip.
fn tidy(p: &mut Project) {
    let mut count: BTreeMap<Id, usize> = BTreeMap::new();
    for g in p.clips.iter().filter_map(|c| c.link) {
        *count.entry(g).or_default() += 1;
    }
    for c in p.clips.iter_mut() {
        if c.link.is_some_and(|g| count[&g] < 2) {
            c.link = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::*;

    fn run(s: &mut Session, c: Command) -> Outcome {
        s.execute(&Actor::human(), Source::Ui, c).unwrap()
    }

    fn pitches(s: &Session, clip: Id) -> Vec<u8> {
        match &s.project().clip(clip).unwrap().content {
            ClipContent::Midi { notes } => notes.iter().map(|n| n.pitch).collect(),
            _ => panic!("expected MIDI"),
        }
    }

    fn note(pitch: u8, start: Beats) -> NoteSpec {
        NoteSpec {
            pitch,
            start,
            length: 0.5,
            velocity: 0.8,
        }
    }

    /// A track with a 4-beat clip of two notes and two plain copies of it at 4 and 8.
    fn pattern() -> (Session, [Id; 3]) {
        let mut s = Session::new(Project::default());
        let t = run(
            &mut s,
            Command::AddTrack {
                name: "Bass".into(),
                kind: TrackKind::Instrument,
                color: None,
                index: None,
            },
        )
        .created[0];
        let a = run(
            &mut s,
            Command::AddMidiClip {
                track: t,
                start: 0.0,
                length: 4.0,
                name: None,
            },
        )
        .created[0];
        run(
            &mut s,
            Command::AddNotes {
                clip: a,
                notes: vec![note(36, 0.0), note(43, 2.0)],
            },
        );
        let dup = |s: &mut Session, at| {
            run(
                s,
                Command::DuplicateClip {
                    clip: a,
                    start: Some(at),
                    track: None,
                },
            )
            .created[0]
        };
        let b = dup(&mut s, 4.0);
        let c = dup(&mut s, 8.0);
        (s, [a, b, c])
    }

    #[test]
    fn linked_clips_share_their_controller_lanes() {
        use crate::{ControlPoint, Controller};
        let (mut s, [a, b, c]) = pattern();
        run(&mut s, Command::LinkClips { clips: vec![a, b] });
        run(
            &mut s,
            Command::SetControllerLane {
                clip: a,
                controller: Controller::PitchBend,
                points: vec![ControlPoint {
                    beat: 1.0,
                    value: 0.5,
                }],
            },
        );
        let lanes = |id| s.project().clip(id).unwrap().controllers.clone();
        assert_eq!(lanes(b), lanes(a));
        assert_eq!(lanes(b).len(), 1);
        assert!(lanes(c).is_empty(), "an unlinked copy keeps its own");
    }

    #[test]
    fn muting_a_note_in_one_linked_clip_mutes_it_in_all() {
        let (mut s, [a, b, c]) = pattern();
        run(&mut s, Command::LinkClips { clips: vec![a, b] });
        let muted = |s: &Session, id| match &s.project().clip(id).unwrap().content {
            ClipContent::Midi { notes } => notes.iter().map(|n| n.muted).collect::<Vec<_>>(),
            _ => unreachable!(),
        };
        let first = match &s.project().clip(a).unwrap().content {
            ClipContent::Midi { notes } => notes[0].id,
            _ => unreachable!(),
        };
        run(
            &mut s,
            Command::SetNotesMuted {
                clip: a,
                notes: vec![first],
                muted: true,
            },
        );
        assert_eq!(muted(&s, a), vec![true, false]);
        assert_eq!(muted(&s, b), vec![true, false]);
        assert_eq!(
            muted(&s, c),
            vec![false, false],
            "an unlinked copy plays on"
        );
    }

    #[test]
    fn an_edit_to_one_linked_clip_reaches_all_and_undoes_in_one_step() {
        let (mut s, [a, b, c]) = pattern();
        run(&mut s, Command::LinkClips { clips: vec![a, b] });
        let p = s.project();
        assert!(p.clip(a).unwrap().link.is_some());
        assert_eq!(p.clip(a).unwrap().link, p.clip(b).unwrap().link);
        assert_eq!(p.clip(c).unwrap().link, None);
        run(
            &mut s,
            Command::AddNotes {
                clip: b,
                notes: vec![note(48, 3.0)],
            },
        );
        assert_eq!(pitches(&s, a), vec![36, 43, 48]);
        assert_eq!(pitches(&s, b), vec![36, 43, 48]);
        assert_eq!(
            pitches(&s, c),
            vec![36, 43],
            "an unlinked copy stays as it was"
        );
        // Note ids stay unique: each linked clip keeps its own.
        let ids = |id| match &s.project().clip(id).unwrap().content {
            ClipContent::Midi { notes } => notes.iter().map(|n| n.id).collect::<Vec<_>>(),
            _ => unreachable!(),
        };
        assert!(ids(a).iter().all(|n| !ids(b).contains(n)));
        // Transposing the original moves the copy too.
        run(
            &mut s,
            Command::TransformNotes {
                clip: a,
                notes: vec![],
                transform: NoteTransform::Transpose { semitones: 2 },
            },
        );
        assert_eq!(pitches(&s, b), vec![38, 45, 50]);
        assert!(s.undo(&Actor::human(), Source::Ui));
        assert_eq!(pitches(&s, a), vec![36, 43, 48]);
        assert_eq!(pitches(&s, b), vec![36, 43, 48]);
    }

    #[test]
    fn linking_takes_the_first_clips_content_and_joins_whole_groups() {
        let (mut s, [a, b, c]) = pattern();
        run(
            &mut s,
            Command::SetNotes {
                clip: c,
                notes: vec![note(60, 0.0)],
            },
        );
        run(&mut s, Command::LinkClips { clips: vec![a, b] });
        run(&mut s, Command::LinkClips { clips: vec![c, a] });
        let p = s.project();
        let g = p.clip(c).unwrap().link;
        assert!(g.is_some());
        assert!([a, b].iter().all(|id| p.clip(*id).unwrap().link == g));
        assert_eq!(pitches(&s, a), vec![60]);
        assert_eq!(pitches(&s, b), vec![60], "b came along with a's group");
        assert_eq!(super::siblings(s.project(), a).len(), 2);
    }

    #[test]
    fn make_unique_and_cuts_leave_the_pattern() {
        let (mut s, [a, b, c]) = pattern();
        run(
            &mut s,
            Command::LinkClips {
                clips: vec![a, b, c],
            },
        );
        run(&mut s, Command::MakeClipUnique { clip: c });
        assert_eq!(s.project().clip(c).unwrap().link, None);
        run(
            &mut s,
            Command::SetNotes {
                clip: c,
                notes: vec![],
            },
        );
        assert_eq!(pitches(&s, a), vec![36, 43]);
        // A split part is unique; the last one left in the group is no longer linked.
        let right = run(&mut s, Command::SplitClip { clip: b, at: 6.0 }).created[0];
        let p = s.project();
        assert_eq!(p.clip(right).unwrap().link, None);
        assert_eq!(p.clip(b).unwrap().link, None);
        assert_eq!(p.clip(a).unwrap().link, None, "a group of one dissolves");
        let err = s
            .execute(
                &Actor::human(),
                Source::Ui,
                Command::MakeClipUnique { clip: 999 },
            )
            .unwrap_err();
        assert_eq!(err, CommandError::NoClip(999));
    }

    #[test]
    fn duplicated_time_copies_stay_linked_and_mixed_kinds_are_refused() {
        let (mut s, [a, b, _]) = pattern();
        run(&mut s, Command::LinkClips { clips: vec![a, b] });
        // The copy of a whole linked clip is in the pattern too.
        let made = run(
            &mut s,
            Command::DuplicateTime {
                start: 0.0,
                end: 4.0,
            },
        )
        .created;
        let copy = made[0];
        assert_eq!(
            s.project().clip(copy).unwrap().link,
            s.project().clip(a).unwrap().link
        );
        let first = match &s.project().clip(copy).unwrap().content {
            ClipContent::Midi { notes } => notes[0].id,
            _ => unreachable!(),
        };
        run(
            &mut s,
            Command::RemoveNotes {
                clip: copy,
                notes: vec![first],
            },
        );
        assert_eq!(pitches(&s, a), vec![43]);
        assert_eq!(pitches(&s, b), vec![43]);
        let audio = run(
            &mut s,
            Command::AddTrack {
                name: "Vox".into(),
                kind: TrackKind::Audio,
                color: None,
                index: None,
            },
        )
        .created[0];
        let clip = run(
            &mut s,
            Command::AddAudioClip {
                track: audio,
                start: 0.0,
                length: 4.0,
                source: "vox.wav".into(),
                name: None,
            },
        )
        .created[0];
        let err = s
            .execute(
                &Actor::human(),
                Source::Ui,
                Command::LinkClips {
                    clips: vec![a, clip],
                },
            )
            .unwrap_err();
        assert!(matches!(err, CommandError::Invalid(_)));
    }
}
