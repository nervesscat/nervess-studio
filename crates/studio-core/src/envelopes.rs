//! Clip envelopes: automation a clip carries (see [`ClipEnvelope`]). Their points are relative
//! to the clip's start, so they move and copy with the clip as they are; cuts (splits, trims,
//! time edits, joins) cut them with the clip's content, and a clip that lands on another track
//! takes its envelopes along to the matching targets there (the new track's volume and pan, its
//! device of the same kind in the same place), dropping the ones that have no match.
//!
//! Linked clips share their envelopes as they share their content: each sibling holds the
//! pattern's envelopes aimed at its own track.

use crate::command::CommandError;
use crate::model::*;

/// `SetClipEnvelope`: adds or replaces the clip's envelope for `target`; no points removes it.
pub(crate) fn set(
    p: &mut Project,
    clip: Id,
    target: &AutomationTarget,
    points: &[AutomationPoint],
    mode: ClipEnvelopeMode,
) -> Result<(), CommandError> {
    let track = p.clip(clip).ok_or(CommandError::NoClip(clip))?.track;
    check_target(p, track, target)?;
    let points = points_for(target, mode, points)?;
    let c = p.clip_mut(clip).unwrap();
    let at = c.envelopes.iter().position(|e| &e.target == target);
    match (at, points.is_empty()) {
        (Some(i), true) => {
            c.envelopes.remove(i);
        }
        (None, true) => {}
        (Some(i), false) => {
            c.envelopes[i].points = points;
            c.envelopes[i].mode = mode;
        }
        (None, false) => c.envelopes.push(ClipEnvelope {
            target: target.clone(),
            points,
            mode,
        }),
    }
    Ok(())
}

/// `RemoveClipEnvelope`.
pub(crate) fn remove(
    p: &mut Project,
    clip: Id,
    target: &AutomationTarget,
) -> Result<(), CommandError> {
    let c = p.clip_mut(clip).ok_or(CommandError::NoClip(clip))?;
    let before = c.envelopes.len();
    c.envelopes.retain(|e| &e.target != target);
    if c.envelopes.len() == before {
        return Err(CommandError::Invalid(
            "the clip has no envelope for that target".into(),
        ));
    }
    Ok(())
}

/// A clip on `track` may automate that track's volume and pan and its devices' params.
fn check_target(p: &Project, track: Id, target: &AutomationTarget) -> Result<(), CommandError> {
    let ok = match target {
        AutomationTarget::TrackVolume { track: t } | AutomationTarget::TrackPan { track: t } => {
            *t == track
        }
        AutomationTarget::MasterVolume | AutomationTarget::SendLevel { .. } => false,
        AutomationTarget::DeviceParam { device, param } => {
            if param.is_empty() {
                return Err(CommandError::Invalid("no parameter given".into()));
            }
            p.device(*device).ok_or(CommandError::NoDevice(*device))?;
            on_track(p, track, *device)
        }
    };
    if ok {
        Ok(())
    } else {
        Err(CommandError::Invalid(
            "a clip envelope automates its own track or that track's devices".into(),
        ))
    }
}

fn on_track(p: &Project, track: Id, device: Id) -> bool {
    p.track(track).is_some_and(|t| {
        t.instrument.as_ref().is_some_and(|d| d.id == device)
            || t.bus.effects.iter().any(|d| d.id == device)
    })
}

fn valid(p: &Project, track: Id, target: &AutomationTarget) -> bool {
    check_target(p, track, target).is_ok()
}

/// Validated, sorted points. Absolute values are kept in the target's range like a lane's;
/// offsets (modulate) in the range a difference can span.
fn points_for(
    target: &AutomationTarget,
    mode: ClipEnvelopeMode,
    points: &[AutomationPoint],
) -> Result<Vec<AutomationPoint>, CommandError> {
    match mode {
        ClipEnvelopeMode::Absolute => crate::command::automation_points(target, points),
        ClipEnvelopeMode::Modulate => {
            // Checked and sorted as a param's (which are not clamped), then held to ±span.
            let free = AutomationTarget::DeviceParam {
                device: 0,
                param: String::new(),
            };
            let mut out = crate::command::automation_points(&free, points)?;
            let span = match target {
                AutomationTarget::TrackVolume { .. }
                | AutomationTarget::MasterVolume
                | AutomationTarget::SendLevel { .. } => 168.0,
                AutomationTarget::TrackPan { .. } => 2.0,
                AutomationTarget::DeviceParam { .. } => f32::MAX,
            };
            for q in &mut out {
                q.value = q.value.clamp(-span, span);
            }
            Ok(out)
        }
    }
}

fn hold(beat: Beats, value: f32) -> AutomationPoint {
    AutomationPoint {
        beat,
        value,
        curve: 0.0,
        shape: CurveShape::Linear,
    }
}

/// The envelopes of the part of a clip from `from` to `to` (beats relative to the clip's
/// start), relative to the part's start: what plays inside, with the values at both edges.
pub(crate) fn slice(envelopes: &[ClipEnvelope], from: Beats, to: Beats) -> Vec<ClipEnvelope> {
    envelopes
        .iter()
        .filter(|e| !e.points.is_empty())
        .map(|e| ClipEnvelope {
            points: span(&e.points, from, to)
                .into_iter()
                .map(|q| AutomationPoint {
                    beat: (q.beat - from).max(0.0),
                    ..q
                })
                .collect(),
            ..e.clone()
        })
        .collect()
}

/// The points of `from..to` (in the points' own time), with holds at the edges where the
/// curve runs on past them. Never empty for points that are not.
fn span(points: &[AutomationPoint], from: Beats, to: Beats) -> Vec<AutomationPoint> {
    let inside = |b: Beats| matches!((points.first(), points.last()), (Some(f), Some(l)) if f.beat < b && b < l.beat);
    let mut out: Vec<AutomationPoint> = points
        .iter()
        .filter(|q| q.beat >= from && q.beat <= to)
        .cloned()
        .collect();
    if inside(from) || out.is_empty() {
        out.insert(0, hold(from, automation_value(points, from)));
    }
    if inside(to) {
        out.push(hold(to, automation_value(points, to)));
    }
    out
}

/// The envelopes of a clip joined from `parts` (sorted by start) into one starting at `start`:
/// for each target, every part's envelope for it over that part, in place. Parts without one
/// hold the curve across; the mode is the first part's.
pub(crate) fn join(parts: &[Clip], start: Beats) -> Vec<ClipEnvelope> {
    let mut out: Vec<ClipEnvelope> = Vec::new();
    for c in parts {
        for e in slice(&c.envelopes, 0.0, c.length) {
            let shifted = e.points.iter().map(|q| AutomationPoint {
                beat: q.beat + c.start - start,
                ..q.clone()
            });
            match out.iter_mut().find(|o| o.target == e.target) {
                Some(o) => o.points.extend(shifted),
                None => out.push(ClipEnvelope {
                    points: shifted.collect(),
                    ..e
                }),
            }
        }
    }
    for e in &mut out {
        e.points.sort_by(|a, b| a.beat.total_cmp(&b.beat));
    }
    out
}

/// `target` (on `from`) as the matching target on track `to`: its volume or pan, or its device
/// of the same kind in the same place (the instrument, or the n-th effect of that kind).
pub(crate) fn retarget(
    p: &Project,
    target: &AutomationTarget,
    from: Id,
    to: Id,
) -> Option<AutomationTarget> {
    if from == to {
        return Some(target.clone());
    }
    let (a, b) = (p.track(from)?, p.track(to)?);
    match target {
        AutomationTarget::TrackVolume { track } if *track == from => {
            Some(AutomationTarget::TrackVolume { track: to })
        }
        AutomationTarget::TrackPan { track } if *track == from => {
            Some(AutomationTarget::TrackPan { track: to })
        }
        AutomationTarget::DeviceParam { device, param } => {
            let new = match &a.instrument {
                Some(d) if d.id == *device => b.instrument.as_ref().filter(|n| n.kind == d.kind),
                _ => {
                    let d = a.bus.effects.iter().find(|d| d.id == *device)?;
                    let nth = a
                        .bus
                        .effects
                        .iter()
                        .filter(|e| e.kind == d.kind)
                        .position(|e| e.id == d.id)?;
                    b.bus.effects.iter().filter(|e| e.kind == d.kind).nth(nth)
                }
            }?;
            Some(AutomationTarget::DeviceParam {
                device: new.id,
                param: param.clone(),
            })
        }
        _ => None,
    }
}

/// A clip's envelopes, aimed at the matching targets on track `to` (see [`retarget`]).
pub(crate) fn moved(
    p: &Project,
    envelopes: &[ClipEnvelope],
    from: Id,
    to: Id,
) -> Vec<ClipEnvelope> {
    envelopes
        .iter()
        .filter_map(|e| {
            Some(ClipEnvelope {
                target: retarget(p, &e.target, from, to)?,
                ..e.clone()
            })
        })
        .collect()
}

/// Gives the clip's link siblings its envelopes, each aimed at the sibling's own track.
pub(crate) fn sync_links(p: &mut Project, clip: Id) {
    let others = crate::links::siblings(p, clip);
    let Some(c) = p.clip(clip) else { return };
    let (track, envelopes) = (c.track, c.envelopes.clone());
    for id in others {
        let to = p.clip(id).unwrap().track;
        let new = moved(p, &envelopes, track, to);
        p.clip_mut(id).unwrap().envelopes = new;
    }
}

/// Drops envelopes whose target is no longer on their clip's track (a device removed or
/// replaced, an effect moved away).
pub(crate) fn prune(p: &mut Project) {
    if p.clips.iter().all(|c| c.envelopes.is_empty()) {
        return;
    }
    let mut clips = std::mem::take(&mut p.clips);
    for c in &mut clips {
        if !c.envelopes.is_empty() {
            let track = c.track;
            c.envelopes.retain(|e| valid(p, track, &e.target));
        }
    }
    p.clips = clips;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Actor, Command, Session, Source};

    fn pts(v: &[(f64, f32)]) -> Vec<AutomationPoint> {
        v.iter().map(|&(b, v)| hold(b, v)).collect()
    }

    fn run(s: &mut Session, c: Command) -> Vec<Id> {
        s.execute(&Actor::human(), Source::Ui, c).unwrap().created
    }

    fn try_run(s: &mut Session, c: Command) -> Result<(), CommandError> {
        s.execute(&Actor::human(), Source::Ui, c).map(|_| ())
    }

    /// Two instrument tracks with a synth and a delay each, and a 4-beat clip on the first.
    fn setup() -> (Session, [Id; 2], [Id; 2], Id) {
        let mut s = Session::new(Project::default());
        let mut tracks = [0; 2];
        let mut synths = [0; 2];
        for i in 0..2 {
            tracks[i] = run(
                &mut s,
                Command::AddTrack {
                    name: format!("T{i}"),
                    kind: TrackKind::Instrument,
                    color: None,
                    index: None,
                },
            )[0];
            synths[i] = run(
                &mut s,
                Command::SetInstrument {
                    track: tracks[i],
                    kind: "synth.fm4".into(),
                    name: None,
                },
            )[0];
        }
        let clip = run(
            &mut s,
            Command::AddMidiClip {
                track: tracks[0],
                start: 0.0,
                length: 4.0,
                name: None,
            },
        )[0];
        (s, tracks, synths, clip)
    }

    fn volume(track: Id) -> AutomationTarget {
        AutomationTarget::TrackVolume { track }
    }

    fn set(clip: Id, target: AutomationTarget, points: &[(f64, f32)]) -> Command {
        Command::SetClipEnvelope {
            clip,
            target,
            points: pts(points),
            mode: ClipEnvelopeMode::Absolute,
        }
    }

    #[test]
    fn envelopes_set_replace_remove_and_undo() {
        let (mut s, [a, b], [synth, _], clip) = setup();
        let before = s.project().clone();
        run(&mut s, set(clip, volume(a), &[(2.0, -6.0), (0.0, 0.0)]));
        let c = s.project().clip(clip).unwrap();
        assert_eq!(c.envelopes.len(), 1);
        assert_eq!(c.envelopes[0].points, pts(&[(0.0, 0.0), (2.0, -6.0)]));
        // Replaces, keeps one per target; values clamp like a lane's.
        run(&mut s, set(clip, volume(a), &[(0.0, 99.0)]));
        let c = s.project().clip(clip).unwrap();
        assert_eq!(c.envelopes[0].points, pts(&[(0.0, 24.0)]));
        let cutoff = AutomationTarget::DeviceParam {
            device: synth,
            param: "cutoff".into(),
        };
        run(
            &mut s,
            Command::SetClipEnvelope {
                clip,
                target: cutoff.clone(),
                points: pts(&[(0.0, -0.5)]),
                mode: ClipEnvelopeMode::Modulate,
            },
        );
        assert_eq!(s.project().clip(clip).unwrap().envelopes.len(), 2);
        // Only the clip's own track and its devices.
        for target in [volume(b), AutomationTarget::MasterVolume] {
            assert!(try_run(&mut s, set(clip, target, &[(0.0, 0.0)])).is_err());
        }
        assert!(try_run(&mut s, set(clip, volume(a), &[(f64::NAN, 0.0)])).is_err());
        run(
            &mut s,
            Command::RemoveClipEnvelope {
                clip,
                target: cutoff.clone(),
            },
        );
        assert!(try_run(
            &mut s,
            Command::RemoveClipEnvelope {
                clip,
                target: cutoff
            }
        )
        .is_err());
        // No points removes it.
        run(&mut s, set(clip, volume(a), &[]));
        assert!(s.project().clip(clip).unwrap().envelopes.is_empty());
        for _ in 0..5 {
            assert!(s.undo(&Actor::human(), Source::Ui));
        }
        assert_eq!(s.project(), &before);
    }

    #[test]
    fn envelopes_travel_with_moves_copies_and_cuts() {
        let (mut s, [a, b], [synth_a, synth_b], clip) = setup();
        let cutoff = |device| AutomationTarget::DeviceParam {
            device,
            param: "cutoff".into(),
        };
        run(&mut s, set(clip, volume(a), &[(0.0, 0.0), (4.0, -40.0)]));
        run(&mut s, set(clip, cutoff(synth_a), &[(0.0, 0.2)]));
        // A copy onto the other track aims at that track and its synth of the same kind.
        let copy = run(
            &mut s,
            Command::DuplicateClip {
                clip,
                start: Some(8.0),
                track: Some(b),
            },
        )[0];
        let targets: Vec<_> = s
            .project()
            .clip(copy)
            .unwrap()
            .envelopes
            .iter()
            .map(|e| e.target.clone())
            .collect();
        assert_eq!(targets, vec![volume(b), cutoff(synth_b)]);
        // A move along the track keeps them as they are (beats are the clip's own).
        let env = s.project().clip(clip).unwrap().envelopes.clone();
        run(
            &mut s,
            Command::MoveClip {
                clip,
                start: 16.0,
                track: None,
            },
        );
        assert_eq!(s.project().clip(clip).unwrap().envelopes, env);
        // A split cuts them; each part plays what it played before.
        let right = run(&mut s, Command::SplitClip { clip, at: 17.0 })[0];
        let p = s.project();
        assert_eq!(
            p.clip(clip).unwrap().envelopes[0].points,
            pts(&[(0.0, 0.0), (1.0, -10.0)])
        );
        assert_eq!(
            p.clip(right).unwrap().envelopes[0].points,
            pts(&[(0.0, -10.0), (3.0, -40.0)])
        );
        // Joined back, they are whole again.
        run(
            &mut s,
            Command::JoinClips {
                clips: vec![clip, right],
            },
        );
        let joined = &s.project().clip(clip).unwrap().envelopes[0].points;
        assert_eq!(automation_value(joined, 0.5), -5.0);
        assert_eq!(automation_value(joined, 3.0), -30.0);
        // Trimming the start keeps the curve where it was in the song.
        run(&mut s, Command::TrimClipStart { clip, start: 18.0 });
        let e = &s.project().clip(clip).unwrap().envelopes[0].points;
        assert_eq!(automation_value(e, 0.0), -20.0);
        // A device going away takes its envelopes with it.
        run(&mut s, Command::RemoveDevice { device: synth_b });
        assert_eq!(s.project().clip(copy).unwrap().envelopes.len(), 1);
    }

    #[test]
    fn linked_clips_share_their_envelopes_on_their_own_tracks() {
        let (mut s, [a, b], _, clip) = setup();
        let other = run(
            &mut s,
            Command::AddMidiClip {
                track: b,
                start: 0.0,
                length: 4.0,
                name: None,
            },
        )[0];
        run(
            &mut s,
            Command::LinkClips {
                clips: vec![clip, other],
            },
        );
        run(&mut s, set(clip, volume(a), &[(0.0, -3.0)]));
        let e = &s.project().clip(other).unwrap().envelopes;
        assert_eq!(e.len(), 1);
        assert_eq!(e[0].target, volume(b));
        assert_eq!(e[0].points, pts(&[(0.0, -3.0)]));
    }

    #[test]
    fn clips_without_envelopes_read_and_write_as_before() {
        let (s, ..) = setup();
        let json = serde_json::to_string(s.project()).unwrap();
        assert!(!json.contains("envelopes"));
        let back: Project = serde_json::from_str(&json).unwrap();
        assert_eq!(&back, s.project());
        let mode: ClipEnvelopeMode = serde_json::from_str("\"relative\"").unwrap();
        assert_eq!(mode, ClipEnvelopeMode::Modulate);
    }

    #[test]
    fn a_slice_keeps_what_plays_inside_with_its_edges() {
        let e = vec![ClipEnvelope {
            target: AutomationTarget::TrackVolume { track: 1 },
            points: pts(&[(0.0, 0.0), (4.0, -40.0)]),
            mode: ClipEnvelopeMode::Absolute,
        }];
        let right = slice(&e, 2.0, 4.0);
        assert_eq!(right[0].points, pts(&[(0.0, -20.0), (2.0, -40.0)]));
        let left = slice(&e, 0.0, 2.0);
        assert_eq!(left[0].points, pts(&[(0.0, 0.0), (2.0, -20.0)]));
        // Past the last point the value holds: one point is enough.
        assert_eq!(slice(&e, 5.0, 6.0)[0].points, pts(&[(0.0, -40.0)]));
    }
}
