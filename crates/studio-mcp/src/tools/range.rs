//! Range ("razor") edits: a stretch of time on some tracks only, with their clips and automation:
//! clear it, ripple-delete it, copy it elsewhere (onto other tracks too) or move it. Each tool
//! call is one undoable step. Markers, tempo and the tracks not named never move.

use crate::notation::{format_position, position_arg, Bars};
use crate::plan::{reply, Plan};
use crate::{args, resolve, Ctx, Tool};
use serde_json::{json, Value};
use studio_core::{Beats, Command, Id, Project, TrackKind};

fn range_props() -> Value {
    json!({
        "start": { "type": ["number", "string"], "description": "Beats or \"bar.beat\"" },
        "end": { "type": ["number", "string"], "description": "Beats or \"bar.beat\"" },
        "tracks": { "description": "Track names or ids, or \"all\" (every track that holds clips: instrument and audio tracks)" },
    })
}

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "clear_range",
            description: "Clear `start`..`end` on the `tracks` given: the parts of their clips inside go (clips are cut at the edges) and their automation there (volume, pan, device params) becomes a line between the values at the edges. Nothing moves; other tracks, markers and tempo are untouched. One undoable step.",
            input_schema: || json!({ "type": "object", "properties": range_props(), "required": ["start", "end", "tracks"] }),
            call: clear_range,
        },
        Tool {
            name: "ripple_delete",
            description: "Ripple-delete `start`..`end` on the `tracks` given: clear it, then everything after it on those tracks (clips and automation) moves earlier to close the gap. Other tracks, markers and tempo stay where they are. One undoable step.",
            input_schema: || json!({ "type": "object", "properties": range_props(), "required": ["start", "end", "tracks"] }),
            call: ripple_delete,
        },
        Tool {
            name: "copy_range",
            description: "Copy `start`..`end` of the `tracks` given (clips and automation) so it starts at `to` (beats or \"bar.beat\"; default `end`, a duplicate right after it), `times` times end to end (default 1), replacing what the destination held. `to_tracks` (names or ids, one per source track, same kinds) pastes onto other tracks; device automation follows to the device in the same slot when it is the same kind. One undoable step. Answers where the copies end.",
            input_schema: || {
                let mut p = range_props();
                p["to"] = json!({ "type": ["number", "string"] });
                p["times"] = json!({ "type": "integer", "minimum": 1, "maximum": 64 });
                p["to_tracks"] = json!({ "type": "array", "items": { "type": ["integer", "string"] } });
                json!({ "type": "object", "properties": p, "required": ["start", "end", "tracks"] })
            },
            call: copy_range,
        },
        Tool {
            name: "move_range",
            description: "Move `start`..`end` of the `tracks` given (clips and automation) so it starts at `to`, optionally onto `to_tracks` (one per source track, same kinds): a cut and paste. The destination's own material there is replaced and the source is left empty. One undoable step.",
            input_schema: || {
                let mut p = range_props();
                p["to"] = json!({ "type": ["number", "string"] });
                p["to_tracks"] = json!({ "type": "array", "items": { "type": ["integer", "string"] } });
                json!({ "type": "object", "properties": p, "required": ["start", "end", "tracks", "to"] })
            },
            call: move_range,
        },
    ]
}

/// A list of tracks: names or ids, or "all" (the tracks that can hold clips).
fn tracks_arg(p: &Project, a: &Value, key: &str) -> Result<Vec<Id>, String> {
    match a.get(key) {
        None | Some(Value::Null) => Err(format!(
            "`{key}` is required: track names or ids, or \"all\""
        )),
        Some(Value::String(s)) if s.eq_ignore_ascii_case("all") => Ok(p
            .tracks
            .iter()
            .filter(|t| matches!(t.kind, TrackKind::Instrument | TrackKind::Audio))
            .map(|t| t.id)
            .collect()),
        Some(Value::Array(list)) => {
            let mut out = Vec::new();
            for v in list {
                let id = resolve::track(p, v)?;
                if !out.contains(&id) {
                    out.push(id);
                }
            }
            Ok(out)
        }
        Some(v) => resolve::track(p, v).map(|id| vec![id]),
    }
}

struct Range {
    start: Beats,
    end: Beats,
    tracks: Vec<Id>,
    ruler: Bars,
}

fn range(p: &Project, a: &Value) -> Result<Range, String> {
    let ruler = Bars::of(p);
    let start = position_arg(a, "start", &ruler)?.ok_or("`start` is required")?;
    let end = position_arg(a, "end", &ruler)?.ok_or("`end` is required")?;
    if end <= start {
        return Err("`end` must come after `start`".into());
    }
    let tracks = tracks_arg(p, a, "tracks")?;
    if tracks.is_empty() {
        return Err("no tracks to edit".into());
    }
    Ok(Range {
        start,
        end,
        tracks,
        ruler,
    })
}

fn names(p: &Project, ids: &[Id]) -> Vec<String> {
    ids.iter()
        .filter_map(|id| p.track(*id).map(|t| t.name.clone()))
        .collect()
}

fn clear_range(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let r = range(ctx.session.project(), a)?;
    let mut plan = Plan::new(ctx);
    plan.push(Command::ClearRange {
        start: r.start,
        end: r.end,
        tracks: r.tracks.clone(),
    })?;
    plan.commit(ctx)?;
    let p = ctx.session.project();
    let out = json!({
        "cleared": { "from": format_position(r.start, &r.ruler), "to": format_position(r.end, &r.ruler) },
        "tracks": names(p, &r.tracks),
    });
    Ok(reply(ctx, out))
}

fn ripple_delete(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let r = range(ctx.session.project(), a)?;
    let mut plan = Plan::new(ctx);
    plan.push(Command::RemoveRange {
        start: r.start,
        end: r.end,
        tracks: r.tracks.clone(),
    })?;
    plan.commit(ctx)?;
    let p = ctx.session.project();
    let out = json!({
        "removed": r.end - r.start,
        "from": format_position(r.start, &r.ruler),
        "tracks": names(p, &r.tracks),
    });
    Ok(reply(ctx, out))
}

fn to_tracks(p: &Project, a: &Value, r: &Range) -> Result<Vec<Id>, String> {
    match a.get("to_tracks") {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(_) => {
            let t = tracks_arg(p, a, "to_tracks")?;
            if t.len() != r.tracks.len() {
                return Err(format!(
                    "`to_tracks` names {} tracks for {} source tracks: give one each",
                    t.len(),
                    r.tracks.len()
                ));
            }
            Ok(if t == r.tracks { Vec::new() } else { t })
        }
    }
}

fn copy_range(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let r = range(p, a)?;
    let to = position_arg(a, "to", &r.ruler)?.unwrap_or(r.end);
    let dest = to_tracks(p, a, &r)?;
    let times = args::opt_u64(a, "times")?.unwrap_or(1);
    if !(1..=64).contains(&times) {
        return Err("`times` must be 1..64".into());
    }
    let d = r.end - r.start;
    let mut plan = Plan::new(ctx);
    for i in 0..times {
        plan.push(Command::CopyRange {
            start: r.start,
            end: r.end,
            tracks: r.tracks.clone(),
            to: to + i as f64 * d,
            to_tracks: dest.clone(),
        })?;
    }
    plan.commit(ctx)?;
    let p = ctx.session.project();
    let onto = if dest.is_empty() { &r.tracks } else { &dest };
    let out = json!({
        "from": format_position(to, &r.ruler),
        "end": format_position(to + times as f64 * d, &r.ruler),
        "tracks": names(p, onto),
    });
    Ok(reply(ctx, out))
}

fn move_range(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let r = range(p, a)?;
    let to = position_arg(a, "to", &r.ruler)?.ok_or("`to` is required")?;
    let dest = to_tracks(p, a, &r)?;
    let d = r.end - r.start;
    let mut plan = Plan::new(ctx);
    plan.push(Command::CopyRange {
        start: r.start,
        end: r.end,
        tracks: r.tracks.clone(),
        to,
        to_tracks: dest.clone(),
    })?;
    // Clear the source, except where the copy itself now lies on the same tracks.
    let mut clear = vec![(r.start, r.end)];
    if dest.is_empty() {
        clear = vec![(r.start, r.end.min(to)), (r.start.max(to + d), r.end)];
    }
    for (s, e) in clear.into_iter().filter(|(s, e)| e - s > 1e-9) {
        plan.push(Command::ClearRange {
            start: s,
            end: e,
            tracks: r.tracks.clone(),
        })?;
    }
    plan.commit(ctx)?;
    let p = ctx.session.project();
    let onto = if dest.is_empty() { &r.tracks } else { &dest };
    let out = json!({
        "from": format_position(to, &r.ruler),
        "end": format_position(to + d, &r.ruler),
        "tracks": names(p, onto),
    });
    Ok(reply(ctx, out))
}

#[cfg(test)]
mod tests {
    use crate::testing::Studio;
    use serde_json::json;

    /// (start, length) of a track's clips by name, in time order.
    fn spans(s: &Studio, track: &str) -> Vec<(f64, f64)> {
        let p = s.project();
        let t = p.tracks.iter().find(|t| t.name == track).unwrap().id;
        let mut v: Vec<_> = p
            .clips
            .iter()
            .filter(|c| c.track == t)
            .map(|c| (c.start, c.length))
            .collect();
        v.sort_by(|a, b| a.0.total_cmp(&b.0));
        v
    }

    fn studio() -> Studio {
        let mut s = Studio::new();
        for name in ["Drums", "Bass"] {
            s.ok(
                "create_track",
                json!({ "name": name, "instrument": "synth.basic" }),
            );
            s.ok(
                "add_clip",
                json!({ "track": name, "start": 0, "length": 16, "notes": "C3:1 C3:1 C3:1 C3:1 C3:1 C3:1 C3:1 C3:1 C3:1 C3:1 C3:1 C3:1 C3:1 C3:1 C3:1 C3:1" }),
            );
        }
        s
    }

    #[test]
    fn razor_edits_touch_only_the_tracks_named() {
        let mut s = studio();
        s.ok(
            "clear_range",
            json!({ "start": "2.1", "end": "3.1", "tracks": ["Drums"] }),
        );
        assert_eq!(spans(&s, "Drums"), vec![(0.0, 4.0), (8.0, 8.0)]);
        assert_eq!(spans(&s, "Bass"), vec![(0.0, 16.0)]);
        s.ok(
            "ripple_delete",
            json!({ "start": "1.1", "end": "2.1", "tracks": ["Drums"] }),
        );
        assert_eq!(spans(&s, "Drums"), vec![(4.0, 8.0)]);
        // Bar 1 of the bass, twice, onto the drums at bar 1: replaces nothing but the gap.
        let v = s.ok(
            "copy_range",
            json!({ "start": 0, "end": 4, "tracks": ["Bass"], "to": 0, "to_tracks": ["Drums"] }),
        );
        assert_eq!(v["end"], "2.1");
        assert_eq!(spans(&s, "Drums"), vec![(0.0, 4.0), (4.0, 8.0)]);
        let err = s
            .call(
                "copy_range",
                json!({ "start": 0, "end": 4, "tracks": ["Bass"], "to_tracks": ["Drums", "Bass"] }),
            )
            .unwrap_err();
        assert!(err.contains("one each"), "{err}");
    }

    #[test]
    fn moving_a_range_leaves_the_source_empty_even_when_it_overlaps() {
        let mut s = studio();
        s.ok(
            "move_range",
            json!({ "start": 0, "end": 8, "tracks": "all", "to": 4 }),
        );
        for t in ["Drums", "Bass"] {
            // 0..4 is empty, the moved 8 beats sit at 4..12, the old 12..16 tail follows.
            assert_eq!(spans(&s, t), vec![(4.0, 8.0), (12.0, 4.0)], "{t}");
        }
    }
}
