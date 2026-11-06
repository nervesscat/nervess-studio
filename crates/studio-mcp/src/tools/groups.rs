//! Group (folder) tracks: tracks mixed through a shared bus before the master, like a DAW's
//! folder or bus track. `group_tracks` makes one around some tracks, `set_track_group` moves
//! tracks in or out, `ungroup` dissolves one. Each is one undoable step.

use crate::plan::{reply, Plan};
use crate::{args, resolve, Ctx, Tool};
use serde_json::{json, Value};
use studio_core::{Command, Id, Project, TrackKind};

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "group_tracks",
            description: "Put tracks into a new group (folder) track in one undoable step: the group's bus (effects, fader, pan, mute, solo) then mixes them before the master, e.g. all drums through one bus compressor. `tracks` are ids or names (in their order; the group goes where the first is); `name` default \"Group <n>\". Return tracks cannot be grouped. Add effects to the group with add_effect on its id, set its level with mix. Returns the group's id and members.",
            input_schema: || json!({ "type": "object", "properties": {
                "tracks": { "type": "array", "items": { "type": ["integer", "string"] }, "description": "Track ids or names" },
                "name": { "type": "string", "description": "Group name, e.g. \"Drums\"" },
            }, "required": ["tracks"] }),
            call: group_tracks,
        },
        Tool {
            name: "set_track_group",
            description: "Move `tracks` (ids or names) into the group track `group` (id or name), or out of any group with `group: null` (they then go straight to the master). One undoable step. Returns each group's members.",
            input_schema: || json!({ "type": "object", "properties": {
                "tracks": { "type": "array", "items": { "type": ["integer", "string"] } },
                "group": { "type": ["integer", "string", "null"], "description": "Group track id or name; null to ungroup" },
            }, "required": ["tracks", "group"] }),
            call: set_track_group,
        },
        Tool {
            name: "ungroup",
            description: "Dissolve a group track in one undoable step: its tracks move to the group's own parent (or the master) and the group track is removed with its effects, unless `keep: true` keeps the empty group. Returns the tracks that were in it.",
            input_schema: || json!({ "type": "object", "properties": {
                "group": { "type": ["integer", "string"], "description": "Group track id or name" },
                "keep": { "type": "boolean", "description": "Keep the empty group track; default false" },
            }, "required": ["group"] }),
            call: ungroup,
        },
    ]
}

fn tracks_arg(p: &Project, a: &Value) -> Result<Vec<Id>, String> {
    let list = a
        .get("tracks")
        .and_then(Value::as_array)
        .ok_or("`tracks` is a list of track ids or names")?;
    let mut ids: Vec<Id> = Vec::new();
    for v in list {
        let id = resolve::track(p, v)?;
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    if ids.is_empty() {
        return Err("`tracks` is empty".into());
    }
    Ok(ids)
}

fn group_arg(p: &Project, v: &Value) -> Result<Id, String> {
    let id = resolve::track(p, v)?;
    if p.track(id).is_some_and(|t| t.kind != TrackKind::Group) {
        let name = &p.track(id).unwrap().name;
        return Err(format!("track {id} ({name:?}) is not a group track"));
    }
    Ok(id)
}

/// The group with its members, by id and name.
fn group_json(p: &Project, group: Id) -> Value {
    let members: Vec<Value> = p
        .tracks
        .iter()
        .filter(|t| t.group == Some(group))
        .map(|t| json!({ "id": t.id, "name": t.name }))
        .collect();
    json!({
        "group": group,
        "name": p.track(group).map(|t| t.name.as_str()),
        "tracks": members,
    })
}

fn group_tracks(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let tracks = tracks_arg(p, a)?;
    let name = args::opt_str(a, "name")?
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .map(String::from);
    let mut plan = Plan::new(ctx);
    let group = plan.create(Command::GroupTracks { tracks, name })?;
    plan.commit(ctx)?;
    let out = group_json(ctx.session.project(), group);
    Ok(reply(ctx, out))
}

fn set_track_group(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let tracks = tracks_arg(p, a)?;
    let group = match a.get("group") {
        None => return Err("missing `group` (a group track, or null to ungroup)".into()),
        Some(Value::Null) => None,
        Some(v) => Some(group_arg(p, v)?),
    };
    let before: Vec<Id> = tracks.iter().filter_map(|t| p.track(*t)?.group).collect();
    let mut plan = Plan::new(ctx);
    for &track in &tracks {
        plan.push(Command::SetTrackGroup { track, group })?;
    }
    plan.commit(ctx)?;
    let p = ctx.session.project();
    let mut groups: Vec<Id> = before.into_iter().chain(group).collect();
    groups.sort_unstable();
    groups.dedup();
    let out = json!({
        "tracks": tracks,
        "group": group,
        "groups": groups.iter().map(|&g| group_json(p, g)).collect::<Vec<_>>(),
    });
    Ok(reply(ctx, out))
}

fn ungroup(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let group = group_arg(p, a.get("group").ok_or("missing `group`")?)?;
    let keep = args::bool_or(a, "keep", false)?;
    let parent = p.track(group).and_then(|g| g.group);
    let members: Vec<Id> = p
        .tracks
        .iter()
        .filter(|t| t.group == Some(group))
        .map(|t| t.id)
        .collect();
    let freed = group_json(p, group);
    let mut plan = Plan::new(ctx);
    for &track in &members {
        plan.push(Command::SetTrackGroup {
            track,
            group: parent,
        })?;
    }
    if !keep {
        plan.push(Command::RemoveTrack { track: group })?;
    }
    if plan.is_empty() {
        return Ok(reply(ctx, json!({ "tracks": [], "removed": false })));
    }
    plan.commit(ctx)?;
    let out = json!({
        "tracks": freed["tracks"],
        "to": parent,
        "removed": !keep,
    });
    Ok(reply(ctx, out))
}

#[cfg(test)]
mod tests {
    use crate::testing::Studio;
    use serde_json::json;
    use studio_core::TrackKind;

    fn three_tracks(s: &mut Studio) {
        for name in ["Kick", "Snare", "Bass"] {
            s.ok(
                "create_track",
                json!({ "name": name, "instrument": "basic", "notes": "C3" }),
            );
        }
    }

    fn group_of(s: &Studio, name: &str) -> Option<u64> {
        s.project()
            .tracks
            .iter()
            .find(|t| t.name == name)
            .unwrap()
            .group
    }

    #[test]
    fn groups_moves_and_ungroups_tracks() {
        let mut s = Studio::new();
        three_tracks(&mut s);
        let r = s.ok(
            "group_tracks",
            json!({ "tracks": ["Kick", "Snare"], "name": "Drums" }),
        );
        let g = r["group"].as_u64().unwrap();
        assert_eq!(r["name"], "Drums");
        assert_eq!(r["tracks"].as_array().unwrap().len(), 2);
        assert_eq!(s.project().track(g).unwrap().kind, TrackKind::Group);
        assert_eq!(
            (group_of(&s, "Kick"), group_of(&s, "Bass")),
            (Some(g), None)
        );

        let listed = s.ok("list_tracks", json!({}));
        let kick = listed["tracks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == "Kick")
            .cloned();
        assert_eq!(kick.map(|k| k["group"].clone()), Some(json!(g)), "{listed}");
        let text = s.ok("describe_project", json!({}))["text"]
            .as_str()
            .unwrap()
            .to_string();
        assert!(text.contains("group bus of: Kick, Snare"), "{text}");
        assert!(text.contains("in group: Drums"), "{text}");

        s.ok(
            "set_track_group",
            json!({ "tracks": ["Bass"], "group": "Drums" }),
        );
        assert_eq!(group_of(&s, "Bass"), Some(g));
        s.ok(
            "set_track_group",
            json!({ "tracks": ["Snare"], "group": null }),
        );
        assert_eq!(group_of(&s, "Snare"), None);

        let tracks_before = s.project().tracks.len();
        let u = s.ok("ungroup", json!({ "group": "Drums" }));
        assert_eq!(u["tracks"].as_array().unwrap().len(), 2);
        assert_eq!(s.project().tracks.len(), tracks_before - 1);
        assert_eq!((group_of(&s, "Kick"), group_of(&s, "Bass")), (None, None));
        s.ok("undo", json!({}));
        assert_eq!(group_of(&s, "Kick"), Some(g));
    }

    #[test]
    fn refuses_what_cannot_be_grouped() {
        let mut s = Studio::new();
        three_tracks(&mut s);
        assert!(s.call("group_tracks", json!({ "tracks": [] })).is_err());
        assert!(s
            .call("group_tracks", json!({ "tracks": ["Nope"] }))
            .is_err());
        assert!(s
            .call(
                "set_track_group",
                json!({ "tracks": ["Kick"], "group": "Bass" })
            )
            .is_err());
        assert!(s
            .call("set_track_group", json!({ "tracks": ["Kick"] }))
            .is_err());
        assert!(s.call("ungroup", json!({ "group": "Kick" })).is_err());
        let r = s.ok("group_tracks", json!({ "tracks": ["Kick"] }));
        let g = r["group"].as_u64().unwrap();
        // A group cannot go inside itself.
        assert!(s
            .call("set_track_group", json!({ "tracks": [g], "group": g }))
            .is_err());
    }
}
