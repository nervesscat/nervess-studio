//! Editing automation the way a pass records it: writing a span of a lane and thinning dense
//! points. Used by [`crate::Command::WriteAutomation`] and [`crate::Command::ThinAutomation`].
//!
//! Thinning tolerances are fractions of the target's range, the same for every target:
//! - volumes and send levels (dB): the range -60..24 dB; values below -60 dB count as -60, since a move down
//!   there is all but silent and a recorded fade would otherwise keep every point of its tail;
//! - pan: -1..1;
//! - device params: core does not know a param's range (its `ParamInfo`), so the span of the
//!   lane's own points (lowest to highest value) stands for it.
//!
//! So `0.01` keeps every point that is more than 1% of the range off the line through the
//! points it keeps.

use crate::model::{automation_value, AutomationPoint, AutomationTarget, Beats, CurveShape};

/// The scale thinning measures a target's values on: `(floor, span)`, values below `floor`
/// counting as `floor` and differences divided by `span`.
fn scale(target: &AutomationTarget, points: &[AutomationPoint]) -> (f32, f32) {
    match target {
        AutomationTarget::TrackVolume { .. }
        | AutomationTarget::MasterVolume
        | AutomationTarget::SendLevel { .. } => (-60.0, 84.0),
        AutomationTarget::TrackPan { .. } => (-1.0, 2.0),
        AutomationTarget::DeviceParam { .. } => {
            let lo = points.iter().map(|p| p.value).fold(f32::INFINITY, f32::min);
            let hi = points
                .iter()
                .map(|p| p.value)
                .fold(f32::NEG_INFINITY, f32::max);
            let span = hi - lo;
            (f32::NEG_INFINITY, if span > 0.0 { span } else { 1.0 })
        }
    }
}

/// Whether a point's segment to the next is a plain line (thinning can only judge those).
fn plain(p: &AutomationPoint) -> bool {
    p.shape == CurveShape::Linear && p.curve == 0.0
}

/// Simplifies `points` (sorted by beat) with Ramer–Douglas–Peucker on the value error at each
/// point's beat, `tolerance` as a fraction of the target's range (see the module docs). Never
/// removes the first or last point, either point of a step (two points at one beat), or a
/// point that starts or ends a shaped segment (a curve or a non-linear shape). `lane`: all the
/// lane's points, whose span is a device param's range.
pub fn thin(
    target: &AutomationTarget,
    points: &[AutomationPoint],
    tolerance: f32,
    lane: &[AutomationPoint],
) -> Vec<AutomationPoint> {
    let n = points.len();
    if n <= 2 {
        return points.to_vec();
    }
    let (floor, span) = scale(target, lane);
    let tol = tolerance.max(0.0) * span;
    let at = |i: usize| points[i].value.max(floor);
    let mut keep = vec![false; n];
    keep[0] = true;
    keep[n - 1] = true;
    for i in 1..n - 1 {
        let step = points[i - 1].beat == points[i].beat || points[i].beat == points[i + 1].beat;
        if step || !plain(&points[i]) || !plain(&points[i - 1]) {
            keep[i] = true;
        }
    }
    // RDP between each pair of consecutive anchors.
    let anchors: Vec<usize> = (0..n).filter(|&i| keep[i]).collect();
    let mut stack: Vec<(usize, usize)> = anchors.windows(2).map(|w| (w[0], w[1])).collect();
    while let Some((a, b)) = stack.pop() {
        if b <= a + 1 {
            continue;
        }
        let (ba, bb) = (points[a].beat, points[b].beat);
        let (va, vb) = (at(a), at(b));
        let mut worst = (0.0f32, a);
        for i in a + 1..b {
            let t = ((points[i].beat - ba) / (bb - ba)) as f32;
            let err = (at(i) - (va + (vb - va) * t)).abs();
            if err > worst.0 {
                worst = (err, i);
            }
        }
        if worst.0 > tol {
            keep[worst.1] = true;
            stack.push((a, worst.1));
            stack.push((worst.1, b));
        }
    }
    points
        .iter()
        .zip(keep)
        .filter_map(|(p, k)| k.then(|| p.clone()))
        .collect()
}

/// The value a lane approaches `beat` with from the left (at a step, the value before it).
fn value_before(points: &[AutomationPoint], beat: Beats) -> f32 {
    let i = points.partition_point(|q| q.beat < beat);
    automation_value(&points[..(i + 1).min(points.len())], beat)
}

/// One recorded pass: `old` (sorted) with the points at `from <= beat <= to` replaced by
/// `written` (sorted, all within `from..=to`). Where `old` has points, the lane stays
/// continuous at both edges: a hold point carrying the old value is put at `from` and at `to`
/// unless the written points already start / end there on that value (if they start or end
/// there on another value, the edge becomes a step). The hold at `to` takes over the shape of
/// the old segment it cuts, so a step or a line outside the pass plays as before (a shaped
/// segment cut by the pass keeps its shape, compressed to what is left of it).
pub fn write_pass(
    old: &[AutomationPoint],
    from: Beats,
    to: Beats,
    written: Vec<AutomationPoint>,
) -> Vec<AutomationPoint> {
    if old.is_empty() {
        return written;
    }
    let close = |a: f32, b: f32| (a - b).abs() <= 1e-6 * a.abs().max(b.abs()).max(1.0);
    let before = value_before(old, from);
    let after = automation_value(old, to);
    let mut out: Vec<AutomationPoint> = old.iter().filter(|q| q.beat < from).cloned().collect();
    let starts_there = written
        .first()
        .is_some_and(|q| q.beat == from && close(q.value, before));
    if !starts_there {
        out.push(AutomationPoint {
            beat: from,
            value: before,
            curve: 0.0,
            shape: CurveShape::Linear,
        });
    }
    let ends_there = written
        .last()
        .is_some_and(|q| q.beat == to && close(q.value, after));
    out.extend(written);
    // The old segment the right edge cuts: from the last old point at or before `to`.
    let cut = old.iter().rev().find(|q| q.beat <= to);
    let (curve, shape) = cut.map_or((0.0, CurveShape::Linear), |q| (q.curve, q.shape));
    match out.last_mut() {
        Some(last) if ends_there => {
            last.curve = curve;
            last.shape = shape;
        }
        _ => out.push(AutomationPoint {
            beat: to,
            value: after,
            curve,
            shape,
        }),
    }
    out.extend(old.iter().filter(|q| q.beat > to).cloned());
    out
}
