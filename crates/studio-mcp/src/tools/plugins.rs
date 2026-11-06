//! Third-party plugins (CLAP, VST3, LV2): what is installed, scanning again after installing one, and
//! the blocklist of plugin files the studio will not load. Hosted plugins are devices like any
//! other once found: `list_devices`, `create_track` and `add_effect` take their `clap:` /
//! `vst3:` / `lv2:` kinds.

use crate::{args, Ctx, Tool};
use serde_json::{json, Value};
use std::path::Path;
use studio_core::Source;
use studio_host::{live, scan, PluginDesc};

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "list_plugins",
            description: "Installed CLAP, VST3 and LV2 plugins: kind (for create_track / add_effect), name, vendor, version, format, role, category, file and parameter count. Also lists plugin files that failed to scan and files that are blocked (crashed the scanner, or blocked by the user), with the reason. Filter by `format` or `role`.",
            input_schema: || json!({ "type": "object", "properties": {
                "format": { "type": "string", "enum": ["clap", "vst3", "lv2"] },
                "role": { "type": "string", "enum": ["instrument", "effect"] },
            } }),
            call: list_plugins,
        },
        Tool {
            name: "rescan_plugins",
            description: "Scan the plugin folders again (after installing or removing a plugin). Only new and changed files are loaded, each in a separate scanner process, so a plugin that crashes is blocked instead of taking the studio down. Returns the plugins found and the kinds that are new.",
            input_schema: || json!({ "type": "object", "properties": {} }),
            call: rescan_plugins,
        },
        Tool {
            name: "block_plugin",
            description: "Block a plugin file or bundle (path as list_plugins shows it): its plugins disappear from the device list and it is never loaded until unblocked.",
            input_schema: || json!({ "type": "object", "properties": {
                "path": { "type": "string" },
            }, "required": ["path"] }),
            call: block_plugin,
        },
        Tool {
            name: "unblock_plugin",
            description: "Lift a block on a plugin file (one the user blocked, or one that crashed the scanner) and scan it again. A plugin that still crashes is blocked again.",
            input_schema: || json!({ "type": "object", "properties": {
                "path": { "type": "string" },
            }, "required": ["path"] }),
            call: unblock_plugin,
        },
        Tool {
            name: "running_plugins",
            description: "Hosted plugin devices running in the project now: device id, kind, latency in samples, whether the plugin has an editor that can be shown here, and whether it is open.",
            input_schema: || json!({ "type": "object", "properties": {} }),
            call: running_plugins,
        },
        Tool {
            name: "open_plugin_editor",
            description: "Open a hosted plugin device's own editor window on the user's screen (to show them a sound, or let them tweak it). Knobs they turn there come back as parameter edits. An open editor stays as it is.",
            input_schema: || json!({ "type": "object", "properties": {
                "device": { "type": "integer" },
            }, "required": ["device"] }),
            call: open_plugin_editor,
        },
        Tool {
            name: "close_plugin_editor",
            description: "Close a hosted plugin device's editor window.",
            input_schema: || json!({ "type": "object", "properties": {
                "device": { "type": "integer" },
            }, "required": ["device"] }),
            call: close_plugin_editor,
        },
    ]
}

fn running_plugins(_: &mut Ctx, _: &Value) -> Result<Value, String> {
    let running: Vec<Value> = live::running()
        .into_iter()
        .map(|r| {
            json!({
                "device": r.tag,
                "kind": r.kind,
                "latency": r.latency,
                "has_editor": live::has_editor(r.tag),
                "editor_open": live::editor_open(r.tag),
            })
        })
        .collect();
    Ok(json!({ "running": running }))
}

/// The hosted device `device` of the project, as `(id, kind)`.
fn hosted_device(ctx: &Ctx, a: &Value) -> Result<(u64, String), String> {
    let id = args::u64(a, "device")?;
    let d = ctx
        .session
        .project()
        .device(id)
        .ok_or_else(|| format!("no device {id}"))?;
    if !studio_host::is_hosted_kind(&d.kind) {
        return Err(format!("device {id} ({}) is not a plugin", d.kind));
    }
    Ok((id, d.kind.clone()))
}

fn open_plugin_editor(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let (id, kind) = hosted_device(ctx, a)?;
    if !live::has_editor(id) {
        return Err(format!(
            "device {id} has no editor that can be shown here (or is not running)"
        ));
    }
    live::open_editor(id)?;
    let actor = ctx.actor.clone();
    ctx.session.note_event(
        &actor,
        Source::Mcp,
        "plugin_editor_opened",
        json!({ "device": id, "kind": kind }),
    );
    Ok(json!({ "device": id, "editor_open": live::editor_open(id) }))
}

fn close_plugin_editor(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let (id, _) = hosted_device(ctx, a)?;
    let was = live::editor_open(id);
    live::close_editor(id);
    Ok(json!({ "device": id, "closed": was }))
}

fn plugin_json(p: &PluginDesc) -> Value {
    json!({
        "kind": p.kind(),
        "name": p.name,
        "vendor": p.vendor,
        "version": p.version,
        "format": p.format,
        "role": p.role,
        "category": p.category,
        "path": p.path,
        "params": p.params.len(),
    })
}

fn list_plugins(_: &mut Ctx, a: &Value) -> Result<Value, String> {
    let format = args::opt_str(a, "format")?;
    let role = args::opt_str(a, "role")?;
    let plugins: Vec<Value> = studio_host::plugins()
        .iter()
        .map(plugin_json)
        .filter(|p| format.is_none_or(|f| p["format"] == f))
        .filter(|p| role.is_none_or(|r| p["role"] == r))
        .collect();
    let cache = scan::load_cache();
    let blocked = cache.blocked();
    let failed: Vec<Value> = cache
        .files
        .iter()
        .filter(|f| f.error.is_some() && !f.crashed && !cache.blocklist.contains(&f.path))
        .map(|f| json!({ "path": f.path, "format": f.format, "error": f.error }))
        .collect();
    Ok(json!({ "plugins": plugins, "failed": failed, "blocked": blocked }))
}

fn rescan_plugins(_: &mut Ctx, _: &Value) -> Result<Value, String> {
    let before: Vec<String> = studio_host::plugins().iter().map(|p| p.kind()).collect();
    let found = studio_host::rescan();
    let new: Vec<String> = found
        .iter()
        .map(|p| p.kind())
        .filter(|k| !before.contains(k))
        .collect();
    Ok(json!({
        "plugins": found.iter().map(plugin_json).collect::<Vec<_>>(),
        "new": new,
        "blocked": studio_host::blocked(),
    }))
}

fn block_plugin(_: &mut Ctx, a: &Value) -> Result<Value, String> {
    let path = Path::new(args::str(a, "path")?);
    let left = studio_host::block_file(path);
    Ok(json!({ "blocked": path, "plugins": left.len() }))
}

fn unblock_plugin(_: &mut Ctx, a: &Value) -> Result<Value, String> {
    let path = Path::new(args::str(a, "path")?);
    if !studio_host::unblock_file(path) {
        return Err(format!("{} is not blocked", path.display()));
    }
    let still = studio_host::blocked().into_iter().find(|b| b.path == path);
    Ok(json!({ "unblocked": still.is_none(), "path": path, "blocked_again": still }))
}

#[cfg(test)]
mod tests {
    use crate::testing::Studio;
    use serde_json::json;

    #[test]
    fn lists_and_blocks_plugin_files() {
        // The scan cache lives in a temp folder and no plugin folders are scanned.
        let dir = std::env::temp_dir().join(format!("studio-mcp-plugins-{}", std::process::id()));
        std::env::set_var("NERVESS_STUDIO_PLUGIN_CACHE", dir.join("plugins.json"));
        std::env::set_var(studio_host::NO_PLUGINS_ENV, "1");
        let mut s = Studio::new();
        let v = s.call("list_plugins", json!({})).unwrap();
        assert_eq!(v["plugins"], json!([]));
        assert_eq!(v["blocked"], json!([]));

        let path = dir.join("Bad.vst3");
        let v = s
            .call("block_plugin", json!({ "path": path.to_string_lossy() }))
            .unwrap();
        assert_eq!(v["plugins"], 0);
        let v = s.call("list_plugins", json!({ "format": "vst3" })).unwrap();
        assert_eq!(v["blocked"][0]["by_user"], true);

        let v = s
            .call("unblock_plugin", json!({ "path": path.to_string_lossy() }))
            .unwrap();
        assert_eq!(v["unblocked"], true);
        let e = s
            .call("unblock_plugin", json!({ "path": path.to_string_lossy() }))
            .unwrap_err();
        assert!(e.contains("not blocked"), "{e}");
        let v = s.call("rescan_plugins", json!({})).unwrap();
        assert_eq!(v["new"], json!([]));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn editor_tools_take_running_plugin_devices_only() {
        let mut s = Studio::new();
        let v = s.ok(
            "create_track",
            json!({ "name": "Bass", "instrument": "basic" }),
        );
        let t = s.project().track(v["track"].as_u64().unwrap()).unwrap();
        let device = t.instrument.as_ref().unwrap().id;
        let e = s
            .call("open_plugin_editor", json!({ "device": device }))
            .unwrap_err();
        assert!(e.contains("not a plugin"), "{e}");
        let e = s
            .call("close_plugin_editor", json!({ "device": 987654 }))
            .unwrap_err();
        assert!(e.contains("no device"), "{e}");
        let v = s.ok("running_plugins", json!({}));
        assert!(v["running"].is_array());
    }
}
