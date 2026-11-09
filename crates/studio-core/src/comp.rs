//! Comping: the best parts of a clip's takes, swiped together into one performance.
//!
//! A comp is a list of segments, each naming the take that plays over a span of the clip.
//! - A MIDI clip gets a "Comp" take holding the notes of each segment's take that start inside
//!   it (cut at the segment's end); it becomes the active take, and comping again rewrites it.
//!   The segments are kept on that take, so the UI can show which lane each part came from.
//! - An audio clip cannot play two places of a file at once, so it is cut into one clip per
//!   segment, each playing its own take and keeping every take (shifted to its span), so each
//!   piece can still switch takes. Gaps between segments are left empty. The pieces are cuts,
//!   so they leave the clip's link group; a MIDI comp reaches its linked copies.

use crate::command::CommandError;
use crate::model::*;
use serde::{Deserialize, Serialize};

/// One part of a comp: `start..end` (beats from the clip's start) plays `take`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CompSegment {
    pub take: Id,
    pub start: Beats,
    pub end: Beats,
}

const EPS: f64 = 1e-9;

/// The fade at each seam where two audio pieces meet, so a cut does not click.
const SEAM_SECONDS: f64 = 0.005;

/// The segments checked, clamped to the clip and sorted; overlapping segments are an error.
fn checked(clip: &Clip, segments: &[CompSegment]) -> Result<Vec<CompSegment>, CommandError> {
    let invalid = |m: String| Err(CommandError::Invalid(m));
    if segments.is_empty() {
        return invalid("a comp needs at least one segment".into());
    }
    let mut out = Vec::with_capacity(segments.len());
    for s in segments {
        if !s.start.is_finite() || !s.end.is_finite() || s.end <= s.start {
            return invalid("comp segments need a finite start before their end".into());
        }
        let Some(t) = clip.takes.iter().find(|t| t.id == s.take) else {
            return invalid(format!("clip {} has no take {}", clip.id, s.take));
        };
        if !t.comp.is_empty() {
            return invalid("a comp is made of takes, not of another comp".into());
        }
        let (start, end) = (s.start.max(0.0), s.end.min(clip.length));
        if end - start > EPS {
            out.push(CompSegment {
                take: s.take,
                start,
                end,
            });
        }
    }
    if out.is_empty() {
        return invalid("the comp segments lie outside the clip".into());
    }
    out.sort_by(|a, b| a.start.total_cmp(&b.start));
    if out.windows(2).any(|w| w[1].start < w[0].end - EPS) {
        return invalid("comp segments overlap".into());
    }
    Ok(out)
}

/// `CompTakes`: builds a comp of `clip`'s takes (see the module docs).
pub(crate) fn comp_takes(
    p: &mut Project,
    clip: Id,
    segments: &[CompSegment],
    created: &mut Vec<Id>,
) -> Result<(), CommandError> {
    let c = p.clip(clip).ok_or(CommandError::NoClip(clip))?;
    if c.takes.is_empty() {
        return Err(CommandError::Invalid(format!(
            "clip {:?} has no takes to comp",
            c.name
        )));
    }
    let segments = checked(c, segments)?;
    // Edits made since the active take was loaded belong to it.
    let c = p.clip_mut(clip).unwrap();
    if let Some(active) = c.active_take {
        let content = c.content.clone();
        if let Some(t) = c.takes.iter_mut().find(|t| t.id == active) {
            t.content = content;
        }
    }
    match p.clip(clip).unwrap().content {
        ClipContent::Midi { .. } => comp_midi(p, clip, segments, created),
        ClipContent::Audio { .. } => comp_audio(p, clip, &segments, created),
    }
}

fn comp_midi(
    p: &mut Project,
    clip: Id,
    segments: Vec<CompSegment>,
    created: &mut Vec<Id>,
) -> Result<(), CommandError> {
    let c = p.clip(clip).unwrap();
    let mut picked = Vec::new();
    for s in &segments {
        let take = c.takes.iter().find(|t| t.id == s.take).unwrap();
        let ClipContent::Midi { notes } = &take.content else {
            return Err(CommandError::Invalid(
                "a MIDI clip's takes must be MIDI".into(),
            ));
        };
        for n in notes {
            if n.start >= s.start - EPS && n.start < s.end - EPS {
                picked.push((
                    n.pitch,
                    n.start,
                    n.length.min(s.end - n.start),
                    n.velocity,
                    n.muted,
                ));
            }
        }
    }
    let mut notes: Vec<Note> = picked
        .into_iter()
        .map(|(pitch, start, length, velocity, muted)| Note {
            id: p.alloc_id(),
            pitch,
            start,
            length,
            velocity,
            muted,
        })
        .collect();
    notes.sort_by(|a, b| a.start.total_cmp(&b.start).then(a.pitch.cmp(&b.pitch)));
    let content = ClipContent::Midi { notes };
    let existing = p
        .clip(clip)
        .unwrap()
        .takes
        .iter()
        .find(|t| !t.comp.is_empty())
        .map(|t| t.id);
    let id = match existing {
        Some(id) => id,
        None => {
            let id = p.alloc_id();
            created.push(id);
            p.clip_mut(clip).unwrap().takes.push(Take {
                id,
                name: "Comp".into(),
                content: content.clone(),
                comp: Vec::new(),
            });
            id
        }
    };
    let c = p.clip_mut(clip).unwrap();
    let t = c.takes.iter_mut().find(|t| t.id == id).unwrap();
    t.content = content.clone();
    t.comp = segments;
    c.content = content;
    c.active_take = Some(id);
    Ok(())
}

fn comp_audio(
    p: &mut Project,
    clip: Id,
    segments: &[CompSegment],
    created: &mut Vec<Id>,
) -> Result<(), CommandError> {
    let index = p.clips.iter().position(|c| c.id == clip).unwrap();
    let original = p.clips[index].clone();
    let t0 = p.beats_to_seconds(original.start);
    let mut pieces = Vec::with_capacity(segments.len());
    for s in segments {
        let shift = p.beats_to_seconds(original.start + s.start) - t0;
        // The clip's own edges keep their fades; each seam gets a short one, at most half a piece.
        let piece_start = original.start + s.start;
        let seam = (p.seconds_to_beats(p.beats_to_seconds(piece_start) + SEAM_SECONDS)
            - piece_start)
            .min((s.end - s.start) / 2.0);
        let keeps_start = s.start <= EPS;
        let keeps_end = s.end >= original.length - EPS;
        let mut takes = Vec::with_capacity(original.takes.len());
        let mut active = None;
        for t in &original.takes {
            let mut content = t.content.clone();
            match &mut content {
                ClipContent::Audio {
                    offset_seconds,
                    fade_in_beats,
                    fade_out_beats,
                    ..
                } => {
                    *offset_seconds += shift;
                    if !keeps_start {
                        *fade_in_beats = seam;
                    }
                    if !keeps_end {
                        *fade_out_beats = seam;
                    }
                }
                ClipContent::Midi { .. } => {
                    return Err(CommandError::Invalid(
                        "an audio clip's takes must be audio".into(),
                    ))
                }
            }
            let id = p.alloc_id();
            if t.id == s.take {
                active = Some(id);
            }
            takes.push(Take {
                id,
                name: t.name.clone(),
                content,
                comp: Vec::new(),
            });
        }
        let active = active.unwrap();
        let id = p.alloc_id();
        created.push(id);
        pieces.push(Clip {
            id,
            track: original.track,
            name: original.name.clone(),
            start: original.start + s.start,
            length: s.end - s.start,
            content: takes
                .iter()
                .find(|t| t.id == active)
                .unwrap()
                .content
                .clone(),
            takes,
            active_take: Some(active),
            // A piece is a cut of the clip: no longer the linked pattern.
            link: None,
            // Audio takes: no controller lanes.
            controllers: Vec::new(),
            // Each piece plays the clip envelopes over its own span.
            envelopes: crate::envelopes::slice(&original.envelopes, s.start, s.end),
        });
    }
    p.clips.splice(index..=index, pieces);
    Ok(())
}

/// `RenameTake`: a take's name, trimmed and not empty.
pub(crate) fn rename_take(
    p: &mut Project,
    clip: Id,
    take: Id,
    name: &str,
) -> Result<(), CommandError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(CommandError::Invalid("a take needs a name".into()));
    }
    let c = p.clip_mut(clip).ok_or(CommandError::NoClip(clip))?;
    let t = c
        .takes
        .iter_mut()
        .find(|t| t.id == take)
        .ok_or_else(|| CommandError::Invalid(format!("clip {clip} has no take {take}")))?;
    t.name = name.to_string();
    Ok(())
}

/// `FlattenTakes`: the clip keeps what plays and forgets its takes.
pub(crate) fn flatten_takes(p: &mut Project, clip: Id) -> Result<(), CommandError> {
    let c = p.clip_mut(clip).ok_or(CommandError::NoClip(clip))?;
    if c.takes.is_empty() {
        return Err(CommandError::Invalid(format!(
            "clip {:?} has no takes to flatten",
            c.name
        )));
    }
    c.takes.clear();
    c.active_take = None;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Actor, Command, NoteSpec, Session, Source};

    fn track(s: &mut Session, kind: TrackKind) -> Id {
        s.execute(
            &Actor::human(),
            Source::Ui,
            Command::AddTrack {
                name: "T".into(),
                kind,
                color: None,
                index: None,
            },
        )
        .unwrap()
        .created[0]
    }

    fn n(pitch: u8, start: f64, length: f64) -> NoteSpec {
        NoteSpec {
            pitch,
            start,
            length,
            velocity: 0.8,
        }
    }

    fn seg(take: Id, start: f64, end: f64) -> CompSegment {
        CompSegment { take, start, end }
    }

    fn notes(s: &Session, clip: Id) -> Vec<(u8, f64, f64)> {
        match &s.project().clip(clip).unwrap().content {
            ClipContent::Midi { notes } => {
                notes.iter().map(|n| (n.pitch, n.start, n.length)).collect()
            }
            ClipContent::Audio { .. } => panic!("not midi"),
        }
    }

    #[test]
    fn a_midi_comp_takes_each_part_from_its_take_and_comping_again_rewrites_it() {
        let mut s = Session::new(Project::default());
        let me = Actor::human();
        let t = track(&mut s, TrackKind::Instrument);
        let clip = s
            .execute(
                &me,
                Source::Ui,
                Command::RecordMidi {
                    track: t,
                    start: 0.0,
                    length: 4.0,
                    mode: RecordMode::Overdub,
                    takes: vec![
                        vec![n(60, 0.0, 0.5), n(62, 1.5, 1.0), n(64, 3.0, 0.5)],
                        vec![n(72, 0.0, 0.5), n(74, 2.0, 0.5), n(76, 3.0, 0.5)],
                    ],
                },
            )
            .unwrap()
            .created[0];
        let takes: Vec<Id> = s
            .project()
            .clip(clip)
            .unwrap()
            .takes
            .iter()
            .map(|t| t.id)
            .collect();
        let comp = |a: Id, b: Id| Command::CompTakes {
            clip,
            segments: vec![seg(b, 2.0, 9.0), seg(a, 0.0, 2.0)],
        };
        let out = s
            .execute(&me, Source::Ui, comp(takes[0], takes[1]))
            .unwrap();
        // Take 1 until beat 2 (its held note cut there), take 2 after; clamped to the clip.
        assert_eq!(
            notes(&s, clip),
            vec![
                (60, 0.0, 0.5),
                (62, 1.5, 0.5),
                (74, 2.0, 0.5),
                (76, 3.0, 0.5)
            ]
        );
        let c = s.project().clip(clip).unwrap();
        assert_eq!(c.takes.len(), 3);
        let comp_take = &c.takes[2];
        assert_eq!(
            (comp_take.name.as_str(), Some(comp_take.id)),
            ("Comp", c.active_take)
        );
        assert_eq!(
            comp_take.comp,
            vec![seg(takes[0], 0.0, 2.0), seg(takes[1], 2.0, 4.0)]
        );
        assert_eq!(out.created, vec![comp_take.id]);

        // Comping again rewrites the same comp take; the takes are left as they were.
        s.execute(&me, Source::Ui, comp(takes[1], takes[0]))
            .unwrap();
        let c = s.project().clip(clip).unwrap();
        assert_eq!(c.takes.len(), 3);
        assert_eq!(notes(&s, clip), vec![(72, 0.0, 0.5), (64, 3.0, 0.5)]);
        // A comp of a comp, overlaps and unknown takes are refused; undo goes back step by step.
        let comp_id = c.takes[2].id;
        for bad in [
            vec![seg(comp_id, 0.0, 1.0)],
            vec![seg(takes[0], 0.0, 2.0), seg(takes[1], 1.0, 3.0)],
            vec![seg(999, 0.0, 1.0)],
            vec![seg(takes[0], 5.0, 6.0)],
            vec![],
        ] {
            let cmd = Command::CompTakes {
                clip,
                segments: bad,
            };
            assert!(s.execute(&me, Source::Ui, cmd).is_err());
        }
        assert!(s.undo(&me, Source::Ui));
        assert_eq!(notes(&s, clip).len(), 4);
        assert!(s.undo(&me, Source::Ui));
        let c = s.project().clip(clip).unwrap();
        assert_eq!((c.takes.len(), c.active_take), (2, Some(takes[1])));
    }

    #[test]
    fn takes_are_renamed_and_flattened_into_what_plays() {
        let mut s = Session::new(Project::default());
        let me = Actor::human();
        let t = track(&mut s, TrackKind::Instrument);
        let clip = s
            .execute(
                &me,
                Source::Ui,
                Command::RecordMidi {
                    track: t,
                    start: 0.0,
                    length: 4.0,
                    mode: RecordMode::Overdub,
                    takes: vec![vec![n(60, 0.0, 0.5)], vec![n(62, 1.0, 0.5)]],
                },
            )
            .unwrap()
            .created[0];
        let take = s.project().clip(clip).unwrap().takes[0].id;
        let rename = |name: &str| Command::RenameTake {
            clip,
            take,
            name: name.into(),
        };
        s.execute(&me, Source::Ui, rename("  Keeper ")).unwrap();
        assert_eq!(s.project().clip(clip).unwrap().takes[0].name, "Keeper");
        assert!(s.execute(&me, Source::Ui, rename(" ")).is_err());
        s.execute(&me, Source::Ui, Command::FlattenTakes { clip })
            .unwrap();
        let c = s.project().clip(clip).unwrap();
        assert!(c.takes.is_empty() && c.active_take.is_none());
        assert_eq!(notes(&s, clip), vec![(62, 1.0, 0.5)]);
        assert!(s
            .execute(&me, Source::Ui, Command::FlattenTakes { clip })
            .is_err());
        assert!(s.undo(&me, Source::Ui));
        assert_eq!(s.project().clip(clip).unwrap().takes.len(), 2);
    }

    #[test]
    fn an_audio_comp_cuts_the_clip_into_pieces_that_keep_their_takes() {
        let mut s = Session::new(Project::default());
        let me = Actor::human();
        let t = track(&mut s, TrackKind::Audio);
        let clip = s
            .execute(
                &me,
                Source::Ui,
                Command::RecordAudio {
                    track: t,
                    start: 4.0,
                    length: 8.0,
                    source: "recordings/vox.wav".into(),
                    mode: RecordMode::Overdub,
                    takes: vec![
                        AudioTake {
                            offset_seconds: 0.0,
                        },
                        AudioTake {
                            offset_seconds: 10.0,
                        },
                    ],
                },
            )
            .unwrap()
            .created[0];
        let takes: Vec<Id> = s
            .project()
            .clip(clip)
            .unwrap()
            .takes
            .iter()
            .map(|t| t.id)
            .collect();
        s.execute(
            &me,
            Source::Ui,
            Command::CompTakes {
                clip,
                segments: vec![seg(takes[0], 0.0, 2.0), seg(takes[1], 4.0, 8.0)],
            },
        )
        .unwrap();
        let p = s.project();
        assert!(p.clip(clip).is_none());
        assert_eq!(p.clips.len(), 2);
        let beat = p.beats_to_seconds(1.0) - p.beats_to_seconds(0.0);
        let offset = |c: &Clip| match c.content {
            ClipContent::Audio { offset_seconds, .. } => offset_seconds,
            _ => panic!(),
        };
        let (a, b) = (&p.clips[0], &p.clips[1]);
        assert_eq!((a.start, a.length, b.start, b.length), (4.0, 2.0, 8.0, 4.0));
        assert!((offset(a) - 0.0).abs() < 1e-9);
        assert!((offset(b) - (10.0 + 4.0 * beat)).abs() < 1e-9);
        // The clip's own start keeps its fade-in; the seam at the cut gets a short fade-out
        // on the left piece and fade-in on the right, and the clip's end keeps its fade-out.
        let fades = |c: &Clip| match c.content {
            ClipContent::Audio {
                fade_in_beats,
                fade_out_beats,
                ..
            } => (fade_in_beats, fade_out_beats),
            _ => panic!(),
        };
        let ((a_in, a_out), (b_in, b_out)) = (fades(a), fades(b));
        assert_eq!(a_in, 0.0);
        assert!(a_out > 0.0 && a_out < 1.0, "{a_out}");
        assert!(b_in > 0.0 && b_in < 1.0, "{b_in}");
        assert_eq!(b_out, 0.0);
        // Each piece still has both takes, shifted to its span, and plays the one it was given.
        assert_eq!(b.takes.len(), 2);
        assert_eq!(b.active_take, Some(b.takes[1].id));
        assert_ne!(b.takes[0].id, a.takes[0].id);
        let other = b.takes[0].id;
        let piece = b.id;
        s.execute(
            &me,
            Source::Ui,
            Command::SelectTake {
                clip: piece,
                take: other,
            },
        )
        .unwrap();
        assert!((offset(s.project().clip(piece).unwrap()) - 4.0 * beat).abs() < 1e-9);
        assert!(s.undo(&me, Source::Ui));
        assert!(s.undo(&me, Source::Ui));
        assert_eq!(s.project().clips.len(), 1);
        assert!(s.project().clip(clip).is_some());
    }
}
