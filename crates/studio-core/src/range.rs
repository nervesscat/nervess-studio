//! Range ("razor") edits: a stretch of time on chosen tracks only, rather than the whole song.
//! What lies in the range is the parts of those tracks' clips inside it (clips are cut at its
//! edges) and their automation: the track's volume and pan lanes and the lanes of the devices
//! on it. Markers, tempo and the other tracks are never touched.

use crate::command::{check_time, slice, CommandError, CUT_EPS};
use crate::model::*;

/// The tracks a range covers: at least one, each once, all existing.
fn check_tracks(p: &Project, tracks: &[Id]) -> Result<(), CommandError> {
    if tracks.is_empty() {
        return Err(CommandError::Invalid(
            "a range covers one track or more".into(),
        ));
    }
    for (i, t) in tracks.iter().enumerate() {
        p.track(*t).ok_or(CommandError::NoTrack(*t))?;
        if tracks[..i].contains(t) {
            return Err(CommandError::Invalid(format!("track {t} is listed twice")));
        }
    }
    Ok(())
}

/// Whether a lane's target belongs to `track`: its fader, its pan or one of its devices.
fn on_track(p: &Project, target: &AutomationTarget, track: Id) -> bool {
    match target {
        AutomationTarget::TrackVolume { track: t }
        | AutomationTarget::TrackPan { track: t }
        | AutomationTarget::SendLevel { track: t, .. } => *t == track,
        AutomationTarget::MasterVolume => false,
        AutomationTarget::DeviceParam { device, .. } => p.track(track).is_some_and(|t| {
            t.instrument.as_ref().is_some_and(|d| d.id == *device)
                || t.bus.effects.iter().any(|d| d.id == *device)
        }),
    }
}

/// The value of a lane at `beat` (as the engine plays it); `None` for a lane with no points.
fn value_at(points: &[AutomationPoint], beat: Beats) -> Option<f32> {
    let i = points.partition_point(|q| q.beat <= beat);
    if i == 0 {
        return points.first().map(|q| q.value);
    }
    if i == points.len() {
        return Some(points[i - 1].value);
    }
    let (a, b) = (&points[i - 1], &points[i]);
    let mut t = ((beat - a.beat) / (b.beat - a.beat)).clamp(0.0, 1.0) as f32;
    if a.curve != 0.0 {
        t = t.powf(4f32.powf(a.curve));
    }
    Some(a.value + (b.value - a.value) * t)
}

fn point(beat: Beats, value: f32) -> AutomationPoint {
    AutomationPoint {
        beat,
        value,
        curve: 0.0,
        shape: CurveShape::Linear,
    }
}

/// Whether a lane has anything in `a..=b` or runs across it.
fn reaches(points: &[AutomationPoint], a: Beats, b: Beats) -> bool {
    match (points.first(), points.last()) {
        (Some(f), Some(l)) => f.beat <= b && l.beat >= a,
        _ => false,
    }
}

/// Takes the points out of `a..=b`, holding what plays outside: a point at each edge keeps the
/// value the lane had there.
fn clear_points(points: &mut Vec<AutomationPoint>, a: Beats, b: Beats) {
    if !reaches(points, a, b) {
        return;
    }
    let (va, vb) = (value_at(points, a).unwrap(), value_at(points, b).unwrap());
    let i = points.partition_point(|q| q.beat < a);
    let j = points.partition_point(|q| q.beat <= b);
    points.splice(i..j, [point(a, va), point(b, vb)]);
}

/// The lane's shape over `a..=b`, from `a`'s value to `b`'s, moved to start at `to`.
fn copy_points(points: &[AutomationPoint], a: Beats, b: Beats, to: Beats) -> Vec<AutomationPoint> {
    if !reaches(points, a, b) {
        return Vec::new();
    }
    let mut out = vec![point(a, value_at(points, a).unwrap())];
    out.extend(points.iter().filter(|q| q.beat > a && q.beat < b).cloned());
    if let Some(last) = out.last_mut() {
        // The segment into `b` keeps its shape only if `b` was a point; otherwise it is cut.
        if !points.iter().any(|q| q.beat == b) && last.beat < b {
            last.curve = 0.0;
            last.shape = CurveShape::Linear;
        }
    }
    out.push(point(b, value_at(points, b).unwrap()));
    for q in &mut out {
        q.beat += to - a;
    }
    out
}

/// `ClearRange`: what the tracks hold in `start..end` goes; nothing moves.
pub(crate) fn clear(
    p: &mut Project,
    start: Beats,
    end: Beats,
    tracks: &[Id],
    created: &mut Vec<Id>,
) -> Result<(), CommandError> {
    check_time(start, end - start)?;
    check_tracks(p, tracks)?;
    cut_clips(p, start, end, tracks, false, created);
    for i in 0..p.automation.len() {
        if tracks
            .iter()
            .any(|t| on_track(p, &p.automation[i].target, *t))
        {
            clear_points(&mut p.automation[i].points, start, end);
        }
    }
    Ok(())
}

/// `RemoveRange`: like a clear, then what follows on the tracks moves earlier to close the gap
/// (a ripple delete).
pub(crate) fn remove(
    p: &mut Project,
    start: Beats,
    end: Beats,
    tracks: &[Id],
    created: &mut Vec<Id>,
) -> Result<(), CommandError> {
    check_time(start, end - start)?;
    check_tracks(p, tracks)?;
    let d = end - start;
    cut_clips(p, start, end, tracks, true, created);
    for i in 0..p.automation.len() {
        if !tracks
            .iter()
            .any(|t| on_track(p, &p.automation[i].target, *t))
        {
            continue;
        }
        let pts = &mut p.automation[i].points;
        if !reaches(pts, start, end) {
            continue;
        }
        let (va, vb) = (value_at(pts, start).unwrap(), value_at(pts, end).unwrap());
        pts.retain(|q| q.beat < start || q.beat > end);
        for q in pts.iter_mut().filter(|q| q.beat > end) {
            q.beat -= d;
        }
        let at = pts.partition_point(|q| q.beat < start);
        if va == vb {
            pts.insert(at, point(start, va));
        } else {
            // What was before keeps its value up to the cut, what follows starts with its own.
            pts.splice(at..at, [point(start, va), point(start, vb)]);
        }
    }
    Ok(())
}

/// Cuts the tracks' clips at the range's edges and drops what lies inside; with `close`, what
/// lies after moves earlier by the range's length.
fn cut_clips(
    p: &mut Project,
    a: Beats,
    b: Beats,
    tracks: &[Id],
    close: bool,
    created: &mut Vec<Id>,
) {
    let d = if close { b - a } else { 0.0 };
    let clips = std::mem::take(&mut p.clips);
    for c in clips {
        let end = c.start + c.length;
        if !tracks.contains(&c.track) || end <= a + CUT_EPS {
            p.clips.push(c);
        } else if c.start >= b - CUT_EPS {
            p.clips.push(Clip {
                start: c.start - d,
                ..c
            });
        } else {
            let mut id = Some(c.id);
            if c.start < a - CUT_EPS {
                let left = slice(p, &c, c.start, a, id.take());
                p.clips.push(left);
            }
            if end > b + CUT_EPS {
                let keep = id.take();
                let mut right = slice(p, &c, b, end, keep);
                if keep.is_none() {
                    created.push(right.id);
                }
                right.start -= d;
                p.clips.push(right);
            }
        }
    }
}

/// The lane on `to` that matches `target` on `from`: the same fader or pan, or the same param of
/// the device in the same place (instrument, or effect slot) when it is the same kind of device.
fn mapped_target(
    p: &Project,
    target: &AutomationTarget,
    from: Id,
    to: Id,
) -> Option<AutomationTarget> {
    if from == to {
        return Some(target.clone());
    }
    match target {
        AutomationTarget::TrackVolume { .. } => Some(AutomationTarget::TrackVolume { track: to }),
        AutomationTarget::TrackPan { .. } => Some(AutomationTarget::TrackPan { track: to }),
        AutomationTarget::SendLevel { target, .. } => Some(AutomationTarget::SendLevel {
            track: to,
            target: *target,
        }),
        AutomationTarget::MasterVolume => None,
        AutomationTarget::DeviceParam { device, param } => {
            let (f, t) = (p.track(from)?, p.track(to)?);
            let mapped = match &f.instrument {
                Some(d) if d.id == *device => t.instrument.as_ref().filter(|x| x.kind == d.kind),
                _ => {
                    let i = f.bus.effects.iter().position(|d| d.id == *device)?;
                    let kind = &f.bus.effects[i].kind;
                    t.bus.effects.get(i).filter(|x| &x.kind == kind)
                }
            }?;
            Some(AutomationTarget::DeviceParam {
                device: mapped.id,
                param: param.clone(),
            })
        }
    }
}

/// The value a target has with no automation, where the project knows it.
fn manual_value(p: &Project, target: &AutomationTarget) -> Option<f32> {
    match target {
        AutomationTarget::TrackVolume { track } => p.track(*track).map(|t| t.bus.volume_db),
        AutomationTarget::TrackPan { track } => p.track(*track).map(|t| t.bus.pan),
        AutomationTarget::MasterVolume => Some(p.master.volume_db),
        AutomationTarget::SendLevel { track, target } => p
            .track(*track)?
            .sends
            .iter()
            .find(|s| s.target == *target)
            .map(|s| s.level_db),
        AutomationTarget::DeviceParam { device, param } => {
            p.device(*device).and_then(|d| d.params.get(param).copied())
        }
    }
}

/// `CopyRange`: what `tracks` hold in `start..end` replaces what `to_tracks` (the same tracks if
/// empty; one for one, of the same kind) hold from `to` for as long.
pub(crate) fn copy(
    p: &mut Project,
    start: Beats,
    end: Beats,
    tracks: &[Id],
    to: Beats,
    to_tracks: &[Id],
    created: &mut Vec<Id>,
) -> Result<(), CommandError> {
    check_time(start, end - start)?;
    check_time(to, end - start)?;
    check_tracks(p, tracks)?;
    let dest: Vec<Id> = if to_tracks.is_empty() {
        tracks.to_vec()
    } else {
        check_tracks(p, to_tracks)?;
        if to_tracks.len() != tracks.len() {
            return Err(CommandError::Invalid(format!(
                "{} tracks copied onto {}: give one destination per track",
                tracks.len(),
                to_tracks.len()
            )));
        }
        to_tracks.to_vec()
    };
    for (s, t) in tracks.iter().zip(&dest) {
        let (ks, kt) = (p.track(*s).unwrap().kind, p.track(*t).unwrap().kind);
        if ks != kt {
            return Err(CommandError::Invalid(format!(
                "track {s} ({ks:?}) cannot be copied onto track {t} ({kt:?})"
            )));
        }
    }
    let d = end - start;
    // Everything is taken from the project as it was, so a copy may overlap its source.
    let sources: Vec<(Clip, Id)> = p
        .clips
        .iter()
        .filter(|c| c.start < end - CUT_EPS && c.start + c.length > start + CUT_EPS)
        .filter_map(|c| {
            let i = tracks.iter().position(|t| *t == c.track)?;
            Some((c.clone(), dest[i]))
        })
        .collect();
    let mut parts = Vec::new();
    for (c, track) in sources {
        let mut part = slice(
            p,
            &c,
            c.start.max(start),
            (c.start + c.length).min(end),
            None,
        );
        part.start += to - start;
        part.track = track;
        parts.push(part);
    }
    let mut shapes: Vec<(AutomationTarget, Vec<AutomationPoint>)> = Vec::new();
    for l in &p.automation {
        for (s, t) in tracks.iter().zip(&dest) {
            if !on_track(p, &l.target, *s) {
                continue;
            }
            let pts = copy_points(&l.points, start, end, to);
            if let (false, Some(target)) = (pts.is_empty(), mapped_target(p, &l.target, *s, *t)) {
                shapes.push((target, pts));
            }
        }
    }
    cut_clips(p, to, to + d, &dest, false, created);
    for part in parts {
        created.push(part.id);
        p.clips.push(part);
    }
    for (target, shape) in shapes {
        let lane = match p.automation.iter().position(|l| l.target == target) {
            Some(i) => i,
            None => {
                // A new lane holds the target's own value around the copy.
                let Some(v) = manual_value(p, &target) else {
                    continue;
                };
                let id = p.alloc_id();
                p.automation.push(AutomationLane {
                    id,
                    target,
                    points: vec![point(to, v), point(to + d, v)],
                    enabled: true,
                });
                created.push(id);
                p.automation.len() - 1
            }
        };
        let pts = &mut p.automation[lane].points;
        if let (Some(va), Some(vb)) = (value_at(pts, to), value_at(pts, to + d)) {
            // Around the copy the lane keeps the values it had there.
            let i = pts.partition_point(|q| q.beat < to);
            let j = pts.partition_point(|q| q.beat <= to + d);
            pts.splice(i..j, [point(to, va), point(to + d, vb)]);
        }
        // Between the held edges (if any): the copied shape, stepping in and out of it.
        let i = pts.partition_point(|q| q.beat <= to);
        pts.splice(i..i, shape);
        pts.dedup_by(|x, y| x.beat == y.beat && x.value == y.value);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::*;

    fn run(s: &mut Session, c: Command) -> Outcome {
        s.execute(&Actor::human(), Source::Ui, c).unwrap()
    }

    fn track(s: &mut Session, name: &str) -> Id {
        run(
            s,
            Command::AddTrack {
                name: name.into(),
                kind: TrackKind::Instrument,
                color: None,
                index: None,
            },
        )
        .created[0]
    }

    /// A clip of `len` beats at `at` with one note on each beat.
    fn clip(s: &mut Session, track: Id, at: Beats, len: Beats, pitch: u8) -> Id {
        let c = run(
            s,
            Command::AddMidiClip {
                track,
                start: at,
                length: len,
                name: None,
            },
        )
        .created[0];
        let notes = (0..len as usize)
            .map(|i| NoteSpec {
                pitch,
                start: i as f64,
                length: 0.5,
                velocity: 0.8,
            })
            .collect();
        run(s, Command::AddNotes { clip: c, notes });
        c
    }

    /// (start, length, note count) of a track's clips, in time order.
    fn spans(s: &Session, track: Id) -> Vec<(Beats, Beats, usize)> {
        let mut v: Vec<_> = s
            .project()
            .clips
            .iter()
            .filter(|c| c.track == track)
            .map(|c| {
                let n = match &c.content {
                    ClipContent::Midi { notes } => notes.len(),
                    _ => 0,
                };
                (c.start, c.length, n)
            })
            .collect();
        v.sort_by(|a, b| a.0.total_cmp(&b.0));
        v
    }

    fn volume_lane(s: &mut Session, track: Id, points: &[(Beats, f32)]) -> Id {
        run(
            s,
            Command::AddAutomationLane {
                target: AutomationTarget::TrackVolume { track },
                points: points
                    .iter()
                    .map(|(beat, value)| AutomationPoint {
                        beat: *beat,
                        value: *value,
                        curve: 0.0,
                        shape: CurveShape::Linear,
                    })
                    .collect(),
            },
        )
        .created[0]
    }

    fn points(s: &Session, lane: Id) -> Vec<(Beats, f32)> {
        s.project()
            .automation_lane(lane)
            .unwrap()
            .points
            .iter()
            .map(|q| (q.beat, q.value))
            .collect()
    }

    #[test]
    fn clearing_a_range_cuts_only_the_chosen_tracks_and_undoes() {
        let mut s = Session::new(Project::default());
        let (a, b) = (track(&mut s, "Drums"), track(&mut s, "Bass"));
        clip(&mut s, a, 0.0, 8.0, 36);
        clip(&mut s, b, 0.0, 8.0, 40);
        let lane = volume_lane(&mut s, a, &[(0.0, -12.0), (8.0, 0.0)]);
        let before = s.project().clone();
        let out = run(
            &mut s,
            Command::ClearRange {
                start: 2.0,
                end: 4.0,
                tracks: vec![a],
            },
        );
        assert_eq!(spans(&s, a), vec![(0.0, 2.0, 2), (4.0, 4.0, 4)]);
        assert_eq!(out.created.len(), 1, "the right part is a new clip");
        assert_eq!(spans(&s, b), vec![(0.0, 8.0, 8)], "other tracks untouched");
        // The ramp keeps its values at the edges; inside it is a straight line between them.
        assert_eq!(
            points(&s, lane),
            vec![(0.0, -12.0), (2.0, -9.0), (4.0, -6.0), (8.0, 0.0)]
        );
        assert!(s.undo(&Actor::human(), Source::Ui));
        assert_eq!(s.project(), &before);
    }

    #[test]
    fn a_ripple_delete_closes_the_gap_on_its_tracks_only() {
        let mut s = Session::new(Project::default());
        let (a, b) = (track(&mut s, "Drums"), track(&mut s, "Bass"));
        clip(&mut s, a, 0.0, 4.0, 36);
        clip(&mut s, a, 4.0, 4.0, 38);
        clip(&mut s, a, 8.0, 4.0, 42);
        clip(&mut s, b, 8.0, 4.0, 40);
        run(
            &mut s,
            Command::AddMarker {
                beat: 8.0,
                name: Some("Drop".into()),
                color: None,
            },
        );
        let lane = volume_lane(
            &mut s,
            a,
            &[(0.0, -6.0), (4.0, -6.0), (8.0, 0.0), (12.0, 0.0)],
        );
        run(
            &mut s,
            Command::RemoveRange {
                start: 4.0,
                end: 8.0,
                tracks: vec![a],
            },
        );
        assert_eq!(spans(&s, a), vec![(0.0, 4.0, 4), (4.0, 4.0, 4)]);
        assert_eq!(spans(&s, b), vec![(8.0, 4.0, 4)]);
        assert_eq!(s.project().markers[0].beat, 8.0, "markers stay");
        assert_eq!(
            points(&s, lane),
            vec![(0.0, -6.0), (4.0, -6.0), (4.0, 0.0), (8.0, 0.0)]
        );
    }

    #[test]
    fn copying_a_range_replaces_the_destination_and_follows_onto_other_tracks() {
        let mut s = Session::new(Project::default());
        let (a, b) = (track(&mut s, "Lead"), track(&mut s, "Lead 2"));
        clip(&mut s, a, 0.0, 4.0, 60);
        clip(&mut s, b, 0.0, 16.0, 72);
        let lane = volume_lane(&mut s, a, &[(0.0, -12.0), (4.0, 0.0)]);
        // Bar 1 of Lead onto Lead 2 at bar 3: Lead 2's own notes there are replaced.
        let out = run(
            &mut s,
            Command::CopyRange {
                start: 0.0,
                end: 4.0,
                tracks: vec![a],
                to: 8.0,
                to_tracks: vec![b],
            },
        );
        assert_eq!(
            spans(&s, b),
            vec![(0.0, 8.0, 8), (8.0, 4.0, 4), (12.0, 4.0, 4)]
        );
        let pasted = s
            .project()
            .clips
            .iter()
            .find(|c| c.track == b && c.start == 8.0)
            .unwrap();
        match &pasted.content {
            ClipContent::Midi { notes } => assert!(notes.iter().all(|n| n.pitch == 60)),
            _ => unreachable!(),
        }
        // Lead 2 had no volume lane: one is made, at its fader's value around the copy.
        let made = s
            .project()
            .lane_for(&AutomationTarget::TrackVolume { track: b })
            .unwrap();
        assert!(out.created.contains(&made.id));
        let shape: Vec<_> = made.points.iter().map(|q| (q.beat, q.value)).collect();
        assert_eq!(shape, vec![(8.0, 0.0), (8.0, -12.0), (12.0, 0.0)]);
        // A copy right after itself on the same track is a duplicate.
        run(
            &mut s,
            Command::CopyRange {
                start: 0.0,
                end: 4.0,
                tracks: vec![a],
                to: 4.0,
                to_tracks: vec![],
            },
        );
        assert_eq!(spans(&s, a), vec![(0.0, 4.0, 4), (4.0, 4.0, 4)]);
        assert_eq!(
            points(&s, lane),
            vec![(0.0, -12.0), (4.0, 0.0), (4.0, -12.0), (8.0, 0.0)]
        );
    }

    #[test]
    fn bad_ranges_change_nothing() {
        let mut s = Session::new(Project::default());
        let a = track(&mut s, "Keys");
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
        clip(&mut s, a, 0.0, 4.0, 60);
        let before = s.project().clone();
        let me = Actor::human();
        for bad in [
            Command::ClearRange {
                start: 2.0,
                end: 1.0,
                tracks: vec![a],
            },
            Command::ClearRange {
                start: 0.0,
                end: 1.0,
                tracks: vec![],
            },
            Command::RemoveRange {
                start: 0.0,
                end: 1.0,
                tracks: vec![a, a],
            },
            Command::CopyRange {
                start: 0.0,
                end: 4.0,
                tracks: vec![a],
                to: 4.0,
                to_tracks: vec![audio],
            },
            Command::CopyRange {
                start: 0.0,
                end: 4.0,
                tracks: vec![a],
                to: f64::NAN,
                to_tracks: vec![],
            },
        ] {
            assert!(s.execute(&me, Source::Ui, bad).is_err());
        }
        assert_eq!(s.project(), &before);
    }
}
