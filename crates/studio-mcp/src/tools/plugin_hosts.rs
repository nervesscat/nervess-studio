//! Reloading a plugin that runs in a host process of its own (`studio_host::sandbox`) after that
//! process crashed or hung; `running_plugins` says which did.

use crate::{resolve, Ctx, Tool};
use serde_json::{json, Value};
use studio_host::sandbox;

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "reload_plugin",
            description: "Restart a sandboxed plugin (device id, or \"Track\" for its instrument, \"Track/Effect\"): starts a new host process, loads the plugin and gives it back its parameter values and last saved state. For a plugin that crashed or hung; a running one restarts too. Not an edit: nothing to undo.",
            input_schema: || json!({ "type": "object", "properties": {
                "device": { "type": ["integer", "string"] },
            }, "required": ["device"] }),
            call: reload_plugin,
        },
    ]
}

fn reload_plugin(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let id = resolve::device_arg(ctx.session.project(), a, "device")?;
    match sandbox::reload(id)? {
        0 => Err(format!(
            "device {id} is not a sandboxed plugin (only plugins running in their own host \
             process can be reloaded)"
        )),
        n => {
            let host = sandbox::status().into_iter().find(|s| s.tag == id);
            Ok(json!({
                "device": id,
                "reloaded": n,
                "pid": host.as_ref().map(|h| h.pid),
                "latency": host.map(|h| h.latency),
            }))
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::testing::Studio;
    use serde_json::json;

    #[test]
    fn running_plugins_report_crashes_and_builtin_devices_do_not_reload() {
        std::env::set_var(studio_host::NO_PLUGINS_ENV, "1");
        let mut s = Studio::new();
        let v = s.call("running_plugins", json!({})).unwrap();
        assert_eq!(v["running"], json!([]));
        assert_eq!(v["crashed"], 0);
        assert!(v["sandbox"].is_boolean());

        let t = s
            .call(
                "create_track",
                json!({ "name": "Bass", "instrument": "synth.basic" }),
            )
            .unwrap();
        let device = t["instrument"]["device"].clone();
        assert!(device.is_u64(), "{t}");
        let e = s
            .call("reload_plugin", json!({ "device": "Bass" }))
            .unwrap_err();
        assert!(e.contains("not a sandboxed plugin"), "{e}");
        let e = s
            .call("reload_plugin", json!({ "device": 99999 }))
            .unwrap_err();
        assert!(e.contains("no device"), "{e}");
    }
}
