//! Controller lanes in MIDI files: a clip's curves out as pitch-bend, channel-pressure and
//! control-change messages, and those messages back in as lanes.

use studio_core::{Beats, ControlPoint, Controller, ControllerLane};

/// How finely a sloped curve is written: a message every 1/32 beat at most (only when the value
/// changes at the message's resolution).
const STEP_BEATS: Beats = 1.0 / 32.0;

/// A controller message: the 14-bit (pitch bend) or 7-bit value it carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ControlMessage {
    pub controller: Controller,
    pub raw: u16,
}

/// The message value for `value` in the controller's range.
pub fn to_raw(controller: Controller, value: f32) -> u16 {
    match controller {
        Controller::PitchBend => ((value.clamp(-1.0, 1.0) * 8192.0) + 8192.0)
            .round()
            .clamp(0.0, 16383.0) as u16,
        _ => (value.clamp(0.0, 1.0) * 127.0).round() as u16,
    }
}

/// The value a message carries, in the controller's range.
pub fn from_raw(controller: Controller, raw: u16) -> f32 {
    match controller {
        Controller::PitchBend => ((raw.min(16383) as f32 - 8192.0) / 8192.0).clamp(-1.0, 1.0),
        _ => raw.min(127) as f32 / 127.0,
    }
}

/// The messages that play `lane` for a clip at song beat `clip_start`, `length` long: (song
/// beat, message), in time order. Starts with the curve's value at the clip's start, follows
/// slopes every [`STEP_BEATS`], and returns to rest at the clip's end if it left it.
pub fn lane_messages(
    lane: &ControllerLane,
    clip_start: Beats,
    length: Beats,
) -> Vec<(Beats, ControlMessage)> {
    let c = lane.controller;
    let mut out: Vec<(Beats, ControlMessage)> = Vec::new();
    let mut last: Option<u16> = None;
    let mut emit = |beat: Beats, value: f32, out: &mut Vec<(Beats, ControlMessage)>| {
        let raw = to_raw(c, value);
        if last != Some(raw) {
            last = Some(raw);
            out.push((clip_start + beat, ControlMessage { controller: c, raw }));
        }
    };
    emit(0.0, lane.value_at(0.0), &mut out);
    let pts = &lane.points;
    for (i, p) in pts.iter().enumerate() {
        if p.beat >= length {
            break;
        }
        if i > 0 {
            let a = pts[i - 1];
            // A slope: the values along it, then the point itself.
            if p.beat > a.beat && a.value != p.value {
                let mut b = (a.beat.max(0.0) / STEP_BEATS).floor() * STEP_BEATS + STEP_BEATS;
                while b < p.beat.min(length) {
                    emit(b, lane.value_at(b), &mut out);
                    b += STEP_BEATS;
                }
            }
        }
        if p.beat > 0.0 {
            emit(p.beat, p.value, &mut out);
        }
    }
    let rest = to_raw(c, c.neutral());
    if last != Some(rest) {
        out.push((
            clip_start + length,
            ControlMessage {
                controller: c,
                raw: rest,
            },
        ));
    }
    out
}

/// Whether a control change is worth a lane on import: not bank select, data entry, (N)RPN
/// selection or channel-mode messages, which set the synth up rather than play it.
pub fn importable_cc(number: u8) -> bool {
    !matches!(number, 0 | 6 | 32 | 38 | 96..=101 | 120..=127)
}

/// Lanes from one channel's messages ((beat from the clip's start, message), in time order).
/// MIDI values hold until the next message: a held value before a change becomes a step, and
/// points in a straight line are dropped.
pub fn lanes_from_messages(messages: &[(Beats, ControlMessage)]) -> Vec<ControllerLane> {
    let mut controllers: Vec<Controller> = messages.iter().map(|(_, m)| m.controller).collect();
    controllers.sort();
    controllers.dedup();
    let mut lanes = Vec::new();
    for c in controllers {
        let mut points: Vec<ControlPoint> = Vec::new();
        for (beat, m) in messages.iter().filter(|(_, m)| m.controller == c) {
            let value = from_raw(c, m.raw);
            if let Some(prev) = points.last().copied() {
                if prev.value == value {
                    continue;
                }
                // A value held for a while, then a jump: keep it held up to the jump.
                if beat - prev.beat > STEP_BEATS * 1.5 {
                    points.push(ControlPoint {
                        beat: *beat,
                        value: prev.value,
                    });
                }
            }
            points.push(ControlPoint { beat: *beat, value });
        }
        let points = simplify(points);
        // A lane that never leaves rest says nothing.
        if points.iter().all(|p| p.value == c.neutral()) {
            continue;
        }
        lanes.push(ControllerLane {
            controller: c,
            points,
        });
    }
    lanes
}

/// Drops points that lie on the straight line between their neighbours.
fn simplify(points: Vec<ControlPoint>) -> Vec<ControlPoint> {
    let mut out: Vec<ControlPoint> = Vec::with_capacity(points.len());
    for (i, p) in points.iter().enumerate() {
        if let (Some(a), Some(b)) = (out.last(), points.get(i + 1)) {
            let span = b.beat - a.beat;
            if span > 0.0 && p.beat > a.beat && p.beat < b.beat {
                let t = ((p.beat - a.beat) / span) as f32;
                let on_line = a.value + (b.value - a.value) * t;
                if (on_line - p.value).abs() < 1.5 / 127.0 && (b.value - a.value).abs() > 0.0 {
                    continue;
                }
            }
        }
        out.push(*p);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pt(beat: Beats, value: f32) -> ControlPoint {
        ControlPoint { beat, value }
    }

    #[test]
    fn raw_values_round_trip() {
        for v in [-1.0, -0.5, 0.0, 0.25, 1.0] {
            let r = to_raw(Controller::PitchBend, v);
            assert!((from_raw(Controller::PitchBend, r) - v).abs() < 1e-3, "{v}");
        }
        assert_eq!(to_raw(Controller::PitchBend, 0.0), 8192);
        assert_eq!(to_raw(Controller::Cc { number: 1 }, 1.0), 127);
    }

    #[test]
    fn a_ramp_goes_out_as_steps_and_back_to_rest() {
        let lane = ControllerLane {
            controller: Controller::Cc { number: 1 },
            points: vec![pt(0.0, 0.0), pt(1.0, 1.0)],
        };
        let msgs = lane_messages(&lane, 4.0, 2.0);
        assert_eq!(
            msgs[0],
            (
                4.0,
                ControlMessage {
                    controller: lane.controller,
                    raw: 0
                }
            )
        );
        assert!(msgs.len() > 20, "{}", msgs.len());
        assert!(msgs.windows(2).all(|w| w[0].0 <= w[1].0));
        assert_eq!(
            msgs.last().unwrap().0,
            6.0,
            "back to rest at the clip's end"
        );
        // And back in: the ramp comes back as (about) a ramp.
        let local: Vec<_> = msgs.iter().map(|(b, m)| (b - 4.0, *m)).collect();
        let lanes = lanes_from_messages(&local);
        assert_eq!(lanes.len(), 1);
        let l = &lanes[0];
        assert!(l.points.len() < 8, "simplified: {:?}", l.points);
        assert!((l.value_at(0.5) - 0.5).abs() < 0.05);
        assert!((l.value_at(1.5) - 1.0).abs() < 0.01);
    }

    #[test]
    fn held_values_import_as_steps() {
        let c = Controller::Cc { number: 64 };
        let m = |raw| ControlMessage { controller: c, raw };
        let lanes = lanes_from_messages(&[(0.0, m(127)), (2.0, m(0))]);
        let l = &lanes[0];
        assert_eq!(l.value_at(1.9), 1.0);
        assert_eq!(l.value_at(2.0), 0.0);
        // A lane that stays at rest is left out.
        assert!(lanes_from_messages(&[(0.0, m(0))]).is_empty());
        assert!(!importable_cc(121) && importable_cc(74));
    }
}
