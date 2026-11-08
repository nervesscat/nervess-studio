//! The human's hardware controllers as agents see them: the controller scripts the studio knows
//! (declarative maps for common keyboards and control surfaces), which script each connected
//! controller runs, and what its knobs and faders control right now. Agents can choose a
//! controller's script and point the knobs at a device for the human to tweak.

use crate::{args, resolve, Ctx, Host, Tool};
use serde_json::{json, Value};
use studio_core::{Project, Source};

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "list_controllers",
            description: "The human's hardware MIDI controllers. `scripts`: the controller scripts known (id, name, vendor, how many knobs, faders and pads, its transport/navigation buttons, notes). `controllers`: each connected controller (port), the script it runs (null: plain MIDI, notes and CC mappings only) and whether that script was chosen by hand (`assigned`) rather than detected from the port name, and its `view`: the device and parameter page under its knobs (each knob's parameter and value) and the tracks under its faders. `focus`: the track and device the knobs follow (with names), the parameter page, and the first track of the fader bank. Only available when the MCP server runs inside the studio.",
            input_schema: || json!({ "type": "object", "properties": {} }),
            call: list_controllers,
        },
        Tool {
            name: "assign_controller",
            description: "Choose the script a connected controller runs: `script` a script id from list_controllers, null for none (plain MIDI: notes and CC mappings only), or \"auto\" to detect it from the port's name again. Use when the human's controller was not recognised or got the wrong script. `port` is the controller's port as list_controllers shows it. Answers as list_controllers.",
            input_schema: || json!({
                "type": "object",
                "properties": {
                    "port": { "type": "string", "description": "The controller's port, from list_controllers" },
                    "script": { "type": ["string", "null"], "description": "A script id, null for none, or \"auto\"" }
                },
                "required": ["port", "script"]
            }),
            call: assign_controller,
        },
        Tool {
            name: "focus_controllers",
            description: "Point the controllers' knobs at a device, as selecting it in the studio does, so the human can tweak it by hand (e.g. the filter on the bass while it loops): `device` an id or a path like \"Bass\" or \"Bass/Filter\", or `track` (id or name) for that track's first device. Neither clears the focus. Tell the human which knobs now do what (the answer's controllers[].view.knobs). Answers as list_controllers.",
            input_schema: || json!({
                "type": "object",
                "properties": {
                    "track": { "type": ["integer", "string"], "description": "Track id or name: its first device" },
                    "device": { "type": ["integer", "string"], "description": "Device id or path like \"Bass/Filter\"" }
                }
            }),
            call: focus_controllers,
        },
    ]
}

fn host<'a>(ctx: &'a mut Ctx) -> Result<&'a mut (dyn Host + 'a), String> {
    match ctx.host.as_deref_mut() {
        Some(h) => Ok(h),
        None => Err(
            "no hardware controllers here: this MCP server is not running inside the studio".into(),
        ),
    }
}

/// The host's status with the focused track and device named.
fn named(p: &Project, mut v: Value) -> Value {
    let track = v["focus"]["track"].as_u64().and_then(|t| p.track(t));
    let device = v["focus"]["device"]
        .as_u64()
        .and_then(|d| resolve::locate(p, d));
    if v["focus"].is_object() {
        v["focus"]["track_name"] = json!(track.map(|t| t.name.clone()));
        v["focus"]["device_name"] = json!(device.map(|l| l.device.name.clone()));
        v["focus"]["device_kind"] = json!(device.map(|l| l.device.kind.clone()));
    }
    v
}

fn list_controllers(ctx: &mut Ctx, _: &Value) -> Result<Value, String> {
    let v = host(ctx)?.controllers()?;
    Ok(named(ctx.session.project(), v))
}

fn assign_controller(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let port = args::str(a, "port")?.to_string();
    let script = match a.get("script") {
        None => return Err("script: a script id, null for none, or \"auto\"".into()),
        Some(Value::Null) => Some(None),
        Some(Value::String(s)) if s == "auto" => None,
        Some(Value::String(s)) => Some(Some(s.clone())),
        Some(other) => {
            return Err(format!(
                "script: a script id, null for none, or \"auto\", not {other}"
            ))
        }
    };
    let v = host(ctx)?.assign_controller(&port, script)?;
    let actor = ctx.actor.clone();
    ctx.session.note_event(
        &actor,
        Source::Mcp,
        "controller_assign",
        json!({ "port": port, "script": a["script"] }),
    );
    Ok(named(ctx.session.project(), v))
}

fn focus_controllers(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let device = match a.get("device") {
        None | Some(Value::Null) => None,
        Some(d) => Some(resolve::device(p, d)?),
    };
    let track = match a.get("track") {
        None | Some(Value::Null) => None,
        Some(t) => Some(resolve::track(p, t)?),
    };
    let v = host(ctx)?.focus_controllers(track, device)?;
    Ok(named(ctx.session.project(), v))
}

#[cfg(test)]
mod tests {
    use crate::testing::{FakeHost, Studio};
    use serde_json::json;

    #[test]
    fn controllers_are_listed_assigned_and_focused_through_the_host() {
        let mut s = Studio::new();
        let track = s.ok(
            "create_track",
            json!({ "name": "Bass", "instrument": "synth.basic" }),
        )["track"]
            .as_u64()
            .unwrap();
        assert!(s
            .call("list_controllers", json!({}))
            .unwrap_err()
            .contains("no hardware controllers"));
        s.host = Some(FakeHost::default());
        let v = s.ok("list_controllers", json!({}));
        assert_eq!(v["scripts"][0]["id"], "fake.pad");
        assert_eq!(v["focus"]["track"], json!(null));

        let v = s.ok("focus_controllers", json!({ "track": "Bass" }));
        assert_eq!(v["focus"]["track"], track);
        assert_eq!(v["focus"]["track_name"], "Bass");
        let v = s.ok("focus_controllers", json!({ "device": "Bass" }));
        let synth = s
            .project()
            .track(track)
            .unwrap()
            .instrument
            .as_ref()
            .unwrap();
        assert_eq!(v["focus"]["device"], synth.id);
        assert_eq!(v["focus"]["device_kind"], "synth.basic");
        assert!(s
            .call("focus_controllers", json!({ "device": "Nope" }))
            .is_err());

        for (script, want) in [
            (json!("fake.pad"), Some(Some("fake.pad".to_string()))),
            (json!(null), Some(None)),
            (json!("auto"), None),
        ] {
            s.ok(
                "assign_controller",
                json!({ "port": "Pad 1", "script": script }),
            );
            assert_eq!(
                s.host.as_ref().unwrap().assigned.last(),
                Some(&("Pad 1".to_string(), want))
            );
        }
        assert!(s
            .call("assign_controller", json!({ "port": "Pad 1" }))
            .is_err());
    }
}
