//! MIDI controller curves inside a MIDI clip: pitch bend, channel aftertouch and control
//! changes (mod wheel, expression, ...). Each clip holds at most one lane per controller; a
//! lane is breakpoints joined by straight lines, in the clip's own time.

use crate::model::Beats;
use serde::{Deserialize, Serialize};

/// What a [`ControllerLane`] drives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Controller {
    /// The pitch wheel: -1 (full down) to 1 (full up), 0 = centre.
    PitchBend,
    /// Channel pressure (aftertouch): 0 to 1.
    Aftertouch,
    /// A control change by number (1 = mod wheel, 11 = expression, 64 = sustain): 0 to 1.
    Cc { number: u8 },
}

impl Controller {
    /// The value range the controller takes.
    pub fn range(self) -> (f32, f32) {
        match self {
            Controller::PitchBend => (-1.0, 1.0),
            _ => (0.0, 1.0),
        }
    }

    /// The value it rests at when nothing moves it.
    pub fn neutral(self) -> f32 {
        match self {
            Controller::Cc { number: 7 } => 100.0 / 127.0,
            Controller::Cc { number: 11 } => 1.0,
            _ => 0.0,
        }
    }

    /// A short name for logs and lists ("Pitch bend", "CC1 Mod wheel").
    pub fn label(self) -> String {
        match self {
            Controller::PitchBend => "Pitch bend".into(),
            Controller::Aftertouch => "Aftertouch".into(),
            Controller::Cc { number } => match cc_name(number) {
                Some(n) => format!("CC{number} {n}"),
                None => format!("CC{number}"),
            },
        }
    }
}

/// The usual name of a control change number, for the common ones.
pub fn cc_name(number: u8) -> Option<&'static str> {
    Some(match number {
        1 => "Mod wheel",
        2 => "Breath",
        4 => "Foot",
        5 => "Portamento time",
        7 => "Volume",
        8 => "Balance",
        10 => "Pan",
        11 => "Expression",
        64 => "Sustain",
        65 => "Portamento",
        66 => "Sostenuto",
        67 => "Soft pedal",
        71 => "Resonance",
        72 => "Release",
        73 => "Attack",
        74 => "Cutoff",
        _ => return None,
    })
}

/// One breakpoint of a lane.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ControlPoint {
    /// Beats from the clip's start.
    pub beat: Beats,
    /// In the controller's range (see [`Controller::range`]).
    pub value: f32,
}

/// A controller's curve in a clip: before the first point it holds the first value, after the
/// last the last; between two points the value moves in a straight line. Two points on one beat
/// make a step.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ControllerLane {
    pub controller: Controller,
    /// Sorted by beat, never empty.
    pub points: Vec<ControlPoint>,
}

impl ControllerLane {
    /// The value at `beat` (clip time). Does not allocate.
    pub fn value_at(&self, beat: Beats) -> f32 {
        value_at(&self.points, beat).unwrap_or(self.controller.neutral())
    }
}

/// The value of a sorted point list at `beat`; `None` for no points.
pub fn value_at(points: &[ControlPoint], beat: Beats) -> Option<f32> {
    let first = points.first()?;
    if beat <= first.beat {
        // On a step at the first beat, the later point is the value from there on.
        let i = points.partition_point(|p| p.beat <= beat);
        return Some(if i > 0 {
            points[i - 1].value
        } else {
            first.value
        });
    }
    let i = points.partition_point(|p| p.beat <= beat);
    if i >= points.len() {
        return Some(points[points.len() - 1].value);
    }
    let (a, b) = (points[i - 1], points[i]);
    let span = b.beat - a.beat;
    if span <= 0.0 {
        return Some(b.value);
    }
    let t = ((beat - a.beat) / span) as f32;
    Some(a.value + (b.value - a.value) * t)
}

/// Checks and tidies a lane's points: finite beats from 0, values in range, sorted by beat
/// (points on one beat keep their order).
pub fn validate_points(
    controller: Controller,
    points: &[ControlPoint],
) -> Result<Vec<ControlPoint>, String> {
    if let Controller::Cc { number } = controller {
        if number > 127 {
            return Err(format!("controller number {number} outside 0..127"));
        }
    }
    let (lo, hi) = controller.range();
    for p in points {
        if !p.beat.is_finite() || p.beat < 0.0 {
            return Err(format!("control point at beat {} before the clip", p.beat));
        }
        if !p.value.is_finite() || p.value < lo || p.value > hi {
            return Err(format!(
                "{} value {} outside {lo}..{hi}",
                controller.label(),
                p.value
            ));
        }
    }
    let mut out = points.to_vec();
    out.sort_by(|a, b| a.beat.total_cmp(&b.beat));
    Ok(out)
}

/// The part of `lanes` between clip beats `from` and `from + length`, moved to start at 0: the
/// points inside, with the curve's value at both edges so the part sounds as it did.
pub fn slice_lanes(lanes: &[ControllerLane], from: Beats, length: Beats) -> Vec<ControllerLane> {
    let to = from + length;
    lanes
        .iter()
        .map(|l| {
            let mut points = vec![ControlPoint {
                beat: 0.0,
                value: l.value_at(from),
            }];
            points.extend(
                l.points
                    .iter()
                    .filter(|p| p.beat > from && p.beat < to)
                    .map(|p| ControlPoint {
                        beat: p.beat - from,
                        value: p.value,
                    }),
            );
            if l.points.iter().any(|p| p.beat >= to) {
                points.push(ControlPoint {
                    beat: length,
                    value: l.value_at(to),
                });
            }
            ControllerLane {
                controller: l.controller,
                points,
            }
        })
        .collect()
}

/// The lanes of clips joined into one: `parts` are (offset of the part in the joined clip, its
/// length, its lanes), in order. Each controller gets one lane; a part without it rests at the
/// neutral value.
pub fn join_lanes(parts: &[(Beats, Beats, &[ControllerLane])]) -> Vec<ControllerLane> {
    let mut controllers: Vec<Controller> = parts
        .iter()
        .flat_map(|(_, _, ls)| ls.iter().map(|l| l.controller))
        .collect();
    controllers.sort();
    controllers.dedup();
    controllers
        .into_iter()
        .map(|c| {
            let mut points = Vec::new();
            for (offset, length, lanes) in parts {
                // Each part holds its own curve up to its end, so the next part steps from there.
                let part = match lanes.iter().find(|l| l.controller == c) {
                    Some(l) => {
                        let mut ps = slice_lanes(std::slice::from_ref(l), 0.0, *length)
                            .remove(0)
                            .points;
                        if ps.last().is_some_and(|p| p.beat < *length) {
                            ps.push(ControlPoint {
                                beat: *length,
                                value: l.value_at(*length),
                            });
                        }
                        ps
                    }
                    None => vec![
                        ControlPoint {
                            beat: 0.0,
                            value: c.neutral(),
                        },
                        ControlPoint {
                            beat: *length,
                            value: c.neutral(),
                        },
                    ],
                };
                points.extend(part.into_iter().map(|p| ControlPoint {
                    beat: p.beat + offset,
                    value: p.value,
                }));
            }
            ControllerLane {
                controller: c,
                points,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pt(beat: Beats, value: f32) -> ControlPoint {
        ControlPoint { beat, value }
    }

    fn lane(points: Vec<ControlPoint>) -> ControllerLane {
        ControllerLane {
            controller: Controller::PitchBend,
            points,
        }
    }

    #[test]
    fn values_hold_outside_and_ramp_between() {
        let l = lane(vec![pt(1.0, 0.0), pt(3.0, 1.0)]);
        assert_eq!(l.value_at(0.0), 0.0);
        assert_eq!(l.value_at(2.0), 0.5);
        assert_eq!(l.value_at(5.0), 1.0);
        // Two points on one beat are a step.
        let s = lane(vec![pt(0.0, 0.0), pt(2.0, 0.0), pt(2.0, 1.0)]);
        assert_eq!(s.value_at(1.999), 0.0);
        assert_eq!(s.value_at(2.0), 1.0);
        assert_eq!(value_at(&[], 1.0), None);
    }

    #[test]
    fn points_are_checked_and_sorted() {
        let ok = validate_points(Controller::PitchBend, &[pt(2.0, -1.0), pt(1.0, 1.0)]).unwrap();
        assert_eq!(ok, vec![pt(1.0, 1.0), pt(2.0, -1.0)]);
        assert!(validate_points(Controller::Cc { number: 1 }, &[pt(0.0, -0.5)]).is_err());
        assert!(validate_points(Controller::Aftertouch, &[pt(-1.0, 0.5)]).is_err());
        assert!(validate_points(Controller::Cc { number: 200 }, &[]).is_err());
        assert!(validate_points(Controller::PitchBend, &[pt(f64::NAN, 0.0)]).is_err());
    }

    #[test]
    fn a_slice_keeps_the_curve_at_its_edges() {
        let l = lane(vec![pt(0.0, 0.0), pt(4.0, 1.0)]);
        let s = slice_lanes(&[l], 1.0, 2.0).remove(0);
        assert_eq!(s.points, vec![pt(0.0, 0.25), pt(2.0, 0.75)]);
    }

    #[test]
    fn joined_lanes_rest_where_a_part_has_none() {
        let a = [lane(vec![pt(0.0, 1.0)])];
        let joined = join_lanes(&[(0.0, 2.0, &a[..]), (2.0, 2.0, &[][..])]);
        assert_eq!(joined.len(), 1);
        let j = &joined[0];
        assert_eq!(j.value_at(1.0), 1.0);
        assert_eq!(j.value_at(2.0), 0.0);
    }
}
