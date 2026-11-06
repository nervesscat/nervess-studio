//! The signal routing at a glance: where every channel's output goes, which sends and
//! sidechain keys connect channels, and whether anything feeds back into itself.

use crate::{Ctx, Tool};
use serde_json::{json, Value};
use studio_core::routing::{self, Route};
use studio_core::{Id, Project, TrackKind};

pub fn tools() -> Vec<Tool> {
    vec![Tool {
        name: "get_routing",
        description: "The routing graph: for each channel (track, group, return) its kind, where its output goes (a group or \"master\"), the tracks summed into it, its sends out and in (level_db, pre_fader), and the sidechain keys into its effects and out of it; then the master's inputs and keys, and `edges`, every connection as {from, to (null: the master), via: output|send|sidechain}. Routing that would feed a signal back into itself is rejected by the commands, so `feedback` is null unless an opened project already loops. Change it with set_track_group, group_tracks, mix (sends) and set_sidechain.",
        input_schema: || json!({ "type": "object", "properties": {} }),
        call: get_routing,
    }]
}

fn name(p: &Project, id: Option<Id>) -> Value {
    match id {
        None => json!("master"),
        Some(id) => json!(p
            .track(id)
            .map_or_else(|| id.to_string(), |t| t.name.clone())),
    }
}

fn kind(k: TrackKind) -> &'static str {
    match k {
        TrackKind::Instrument => "instrument",
        TrackKind::Audio => "audio",
        TrackKind::Return => "return",
        TrackKind::Group => "group",
    }
}

fn device_name(p: &Project, id: Id) -> Value {
    json!(p.device(id).map(|d| d.name.as_str()))
}

/// The edges into and out of one channel (`None`: the master), in words.
fn connections(p: &Project, edges: &[routing::Edge], at: Option<Id>) -> Value {
    let (mut inputs, mut sends_in, mut keys_in) = (Vec::new(), Vec::new(), Vec::new());
    let (mut output, mut sends, mut keys_out) = (Value::Null, Vec::new(), Vec::new());
    for e in edges {
        if e.to == at && at.is_none_or(|a| a != e.from) {
            match &e.route {
                Route::Output => {
                    inputs.push(json!({ "id": e.from, "name": name(p, Some(e.from)) }))
                }
                Route::Send {
                    level_db,
                    pre_fader,
                } => sends_in.push(json!({
                    "from": e.from, "from_name": name(p, Some(e.from)),
                    "level_db": level_db, "pre_fader": pre_fader,
                })),
                Route::Sidechain { device } => keys_in.push(json!({
                    "device": device, "device_name": device_name(p, *device),
                    "from": e.from, "from_name": name(p, Some(e.from)),
                })),
            }
        }
        if at == Some(e.from) {
            match &e.route {
                Route::Output => {
                    output = json!({ "id": e.to, "name": name(p, e.to) });
                }
                Route::Send {
                    level_db,
                    pre_fader,
                } => sends.push(json!({
                    "to": e.to, "to_name": name(p, e.to),
                    "level_db": level_db, "pre_fader": pre_fader,
                })),
                Route::Sidechain { device } => keys_out.push(json!({
                    "device": device, "device_name": device_name(p, *device),
                    "on": e.to, "on_name": name(p, e.to),
                })),
            }
        }
    }
    let mut v = json!({ "inputs": inputs, "keys_in": keys_in });
    if at.is_some() {
        v["output"] = output;
        v["sends"] = json!(sends);
        v["sends_in"] = json!(sends_in);
        v["keys_out"] = json!(keys_out);
    } else {
        v["returns"] = json!(sends_in);
    }
    v
}

fn get_routing(ctx: &mut Ctx, _: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let edges = routing::edges(p);
    let channels: Vec<Value> = p
        .tracks
        .iter()
        .map(|t| {
            let mut v = connections(p, &edges, Some(t.id));
            v["id"] = json!(t.id);
            v["name"] = json!(t.name);
            v["kind"] = json!(kind(t.kind));
            v
        })
        .collect();
    let mut master = connections(p, &edges, None);
    // Returns reach the master through their output like any channel.
    master["returns"] = json!(p
        .tracks
        .iter()
        .filter(|t| t.kind == TrackKind::Return)
        .map(|t| json!({ "id": t.id, "name": t.name }))
        .collect::<Vec<_>>());
    Ok(json!({
        "channels": channels,
        "master": master,
        "edges": edges,
        "feedback": routing::feedback(p).map(|c| routing::describe_loop(p, &c)),
        "revision": ctx.session.revision(),
    }))
}

#[cfg(test)]
mod tests {
    use crate::testing::Studio;
    use serde_json::json;

    #[test]
    fn get_routing_shows_groups_sends_and_keys() {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Kick", "instrument": "basic" }),
        );
        s.ok(
            "create_track",
            json!({ "name": "Bass", "instrument": "basic" }),
        );
        s.ok("create_track", json!({ "name": "Hall", "kind": "return" }));
        s.ok("group_tracks", json!({ "tracks": ["Bass"], "name": "Low" }));
        s.ok(
            "mix",
            json!({ "tracks": [{ "track": "Bass", "sends": [{ "to": "Hall", "level_db": -9 }] }] }),
        );
        let comp = s.ok(
            "add_effect",
            json!({ "track": "Bass", "effect": "fx.compressor" }),
        );
        let comp = comp["device"]
            .as_u64()
            .or_else(|| comp["id"].as_u64())
            .expect("device id");
        s.ok(
            "execute",
            json!({ "command": { "type": "set_sidechain", "device": comp, "source": s.project().tracks[0].id } }),
        );
        let v = s.ok("get_routing", json!({}));
        let ch = |n: &str| {
            v["channels"]
                .as_array()
                .unwrap()
                .iter()
                .find(|c| c["name"] == n)
                .unwrap()
                .clone()
        };
        assert_eq!(ch("Kick")["output"]["name"], "master");
        assert_eq!(ch("Bass")["output"]["name"], "Low");
        assert_eq!(ch("Low")["inputs"][0]["name"], "Bass");
        assert_eq!(ch("Bass")["sends"][0]["to_name"], "Hall");
        assert_eq!(ch("Hall")["sends_in"][0]["level_db"], -9.0);
        assert_eq!(ch("Kick")["keys_out"][0]["on_name"], "Bass");
        assert_eq!(ch("Bass")["keys_in"][0]["from_name"], "Kick");
        assert!(v["master"]["inputs"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["name"] == "Low"));
        assert_eq!(v["feedback"], json!(null));
    }
}
