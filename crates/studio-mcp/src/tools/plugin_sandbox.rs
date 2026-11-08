//! Choosing which hosted plugins run in a host process of their own (`studio_host::sandbox`):
//! for the few that crash, so a crash costs that plugin and not the studio.

use crate::{args, Ctx, Tool};
use serde_json::{json, Value};
use studio_host::sandbox;

pub fn tools() -> Vec<Tool> {
    vec![Tool {
        name: "sandbox_plugin",
        description: "Run a hosted plugin kind (as list_plugins shows it, e.g. \"vst3:…\") in a host process of its own (`on: true`), so if it crashes the studio keeps running and the track says so; or back in the studio's process (`on: false`). Kept across sessions; takes effect the next time the plugin is loaded (a new device, or reopening the project). Without `kind`, lists the kinds chosen.",
        input_schema: || json!({ "type": "object", "properties": {
            "kind": { "type": "string" },
            "on": { "type": "boolean" },
        } }),
        call: sandbox_plugin,
    }]
}

fn sandbox_plugin(_: &mut Ctx, a: &Value) -> Result<Value, String> {
    let all = std::env::var(sandbox::SANDBOX_ENV)
        .is_ok_and(|v| matches!(v.trim(), "1" | "true" | "on" | "yes"));
    let Some(kind) = args::opt_str(a, "kind")? else {
        return Ok(json!({ "sandboxed": sandbox::sandboxed_kinds(), "all": all }));
    };
    if !studio_host::is_hosted_kind(kind) {
        return Err(format!(
            "{kind} is not a plugin kind (clap:…, vst3:…, lv2:…)"
        ));
    }
    let on = args::bool_or(a, "on", true)?;
    let kinds = sandbox::set_sandboxed(kind, on)?;
    Ok(json!({
        "kind": kind,
        "on": on,
        "host_found": sandbox::find_host().is_some(),
        "sandboxed": kinds,
        "all": all,
    }))
}

#[cfg(test)]
mod tests {
    use crate::testing::Studio;
    use serde_json::json;

    #[test]
    fn chooses_plugin_kinds_to_sandbox() {
        let mut s = Studio::new();
        let e = s
            .call("sandbox_plugin", json!({ "kind": "synth.basic" }))
            .unwrap_err();
        assert!(e.contains("not a plugin kind"), "{e}");
        let v = s.call("sandbox_plugin", json!({})).unwrap();
        assert!(v["sandboxed"].is_array(), "{v}");
    }
}
