//! CPU tools: what the realtime engine's devices and tracks cost. `get_cpu` names the heavy
//! ones, so an agent can tell which device to freeze, swap or simplify when the studio drops
//! out.

use crate::{Ctx, Tool};
use serde_json::{json, Value};
use studio_core::{Id, Project};

pub fn tools() -> Vec<Tool> {
    vec![Tool {
        name: "get_cpu",
        description: "What the realtime engine's devices and tracks cost right now, heaviest first: each as a percentage of the audio deadline (100% = no time left, dropouts), smoothed over about 0.3 s, plus the whole engine's load. Use it to find the device to freeze, bypass or replace when the studio stutters. Meaningful while playing (play) or while notes sound. Only available when the MCP server runs inside the studio.",
        input_schema: || {
            json!({
                "type": "object",
                "properties": {
                    "limit": { "type": "integer", "minimum": 1, "maximum": 200, "description": "Devices and tracks listed, each; default 10" }
                }
            })
        },
        call: get_cpu,
    }]
}

fn pct(share: f64) -> f64 {
    (share * 1000.0).round() / 10.0
}

/// The track a device sits on (`None`: the master chain), with the device.
fn locate(p: &Project, id: Id) -> Option<(Option<&studio_core::Track>, &studio_core::Device)> {
    for t in &p.tracks {
        let mut devices = t.instrument.iter().chain(&t.bus.effects);
        if let Some(d) = devices.find(|d| d.id == id) {
            return Some((Some(t), d));
        }
    }
    let d = p.master.effects.iter().find(|d| d.id == id)?;
    Some((None, d))
}

fn heaviest_first(v: &[(Id, f64)]) -> Vec<(Id, f64)> {
    let mut v: Vec<_> = v.iter().copied().filter(|(_, s)| s.is_finite()).collect();
    v.sort_by(|a, b| b.1.total_cmp(&a.1));
    v
}

fn get_cpu(ctx: &mut Ctx, args: &Value) -> Result<Value, String> {
    let limit = match args.get("limit") {
        None | Some(Value::Null) => 10,
        Some(v) => v
            .as_u64()
            .filter(|n| (1..=200).contains(n))
            .ok_or("limit: 1 to 200")? as usize,
    };
    let host = ctx
        .host
        .as_mut()
        .ok_or("no live CPU meters here: this MCP server is not running inside the studio")?;
    let c = host.cpu()?;
    let p = ctx.session.project();
    let devices: Vec<Value> = heaviest_first(&c.devices)
        .into_iter()
        .filter_map(|(id, share)| {
            let (track, d) = locate(p, id)?;
            Some(json!({
                "device": id,
                "name": d.name,
                "kind": d.kind,
                "track": track.map(|t| t.id),
                "track_name": track.map_or("Master", |t| t.name.as_str()),
                "percent": pct(share),
            }))
        })
        .take(limit)
        .collect();
    let tracks: Vec<Value> = heaviest_first(&c.tracks)
        .into_iter()
        .filter_map(|(id, share)| {
            let t = p.track(id)?;
            Some(json!({ "track": id, "name": t.name, "percent": pct(share) }))
        })
        .take(limit)
        .collect();
    Ok(json!({
        "playing": c.playing,
        "engine_percent": pct(c.engine),
        "master_chain_percent": pct(c.master),
        "devices": devices,
        "tracks": tracks,
    }))
}

#[cfg(test)]
mod tests {
    use crate::testing::{FakeHost, Studio};
    use serde_json::json;

    #[test]
    fn names_the_heaviest_devices_and_tracks_first() {
        let mut s = Studio::new();
        let t = s.ok(
            "create_track",
            json!({ "name": "Pad", "instrument": "synth.basic" }),
        )["track"]
            .as_u64()
            .unwrap();
        s.ok(
            "execute",
            json!({ "commands": [{ "type": "add_effect", "track": t, "kind": "fx.hall" }] }),
        );
        let track = s.project().track(t).unwrap();
        let (inst, fx) = (
            track.instrument.as_ref().unwrap().id,
            track.bus.effects[0].id,
        );
        assert!(s
            .call("get_cpu", json!({}))
            .unwrap_err()
            .contains("no live"));
        s.host = Some(FakeHost {
            cpu: vec![(inst, 0.02), (fx, 0.123), (9999, 0.5)],
            track_cpu: vec![(t, 0.15)],
            ..FakeHost::default()
        });
        let v = s.ok("get_cpu", json!({}));
        let devices = v["devices"].as_array().unwrap();
        // Unknown ids are left out; the heaviest comes first.
        assert_eq!(devices.len(), 2, "{v}");
        assert_eq!(devices[0]["device"], json!(fx));
        assert_eq!(devices[0]["percent"], json!(12.3));
        assert_eq!(devices[0]["track_name"], json!("Pad"));
        assert_eq!(devices[1]["percent"], json!(2.0));
        assert_eq!(v["tracks"][0]["percent"], json!(15.0));
        assert_eq!(v["engine_percent"], json!(25.0));
        let one = s.ok("get_cpu", json!({ "limit": 1 }));
        assert_eq!(one["devices"].as_array().unwrap().len(), 1);
        assert!(s.call("get_cpu", json!({ "limit": 0 })).is_err());
    }
}
