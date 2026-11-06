//! Third-party plugins (CLAP, VST3, LV2): what is installed, scanning again after installing one, and
//! the blocklist of plugin files the studio will not load. Hosted plugins are devices like any
//! other once found: `list_devices`, `create_track` and `add_effect` take their `clap:` /
//! `vst3:` / `lv2:` kinds.

use crate::{args, Ctx, Tool};
use serde_json::{json, Value};
use std::path::Path;
use studio_host::{scan, PluginDesc};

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
    ]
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
}
