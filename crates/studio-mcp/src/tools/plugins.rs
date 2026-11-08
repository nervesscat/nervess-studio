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
            description: "Installed CLAP, VST3 and LV2 plugins: kind (for create_track / add_effect), name, vendor, version, format, role, category, file and parameter count. Also lists plugin files that failed to scan and files that are blocked (crashed the scanner, or blocked by the user), with the reason. Filter by `format`, `role`, or `query` (words all found in name, vendor or category).",
            input_schema: || json!({ "type": "object", "properties": {
                "format": { "type": "string", "enum": ["clap", "vst3", "lv2"] },
                "role": { "type": "string", "enum": ["instrument", "effect"] },
                "query": { "type": "string", "description": "e.g. \"surge\", \"calf reverb\"" },
            } }),
            call: list_plugins,
        },
        Tool {
            name: "get_plugin",
            description: "One installed plugin in full, by kind or by name / search words: format, vendor, version, role, category, description, file, every parameter (id for set_params, name, range, default, unit, choices, group), its presets (for apply_preset), why it failed to load if it did, and the project devices running it. Insert it with create_track (instrument) or add_effect (effect) using its kind.",
            input_schema: || json!({ "type": "object", "properties": {
                "plugin": { "type": "string", "description": "A kind (\"clap:com.u-he.Diva\") or name / search words (\"diva\")" },
            }, "required": ["plugin"] }),
            call: get_plugin,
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
            name: "save_plugin_preset",
            description: "Save an LV2 plugin device's current parameter values as a user preset (a .preset.lv2 bundle in the user's LV2 folder, which other LV2 hosts see too). It then shows in list_presets / apply_preset for that plugin. A preset of the same name is replaced.",
            input_schema: || json!({ "type": "object", "properties": {
                "device": { "type": "integer" },
                "name": { "type": "string" },
            }, "required": ["device", "name"] }),
            call: save_plugin_preset,
        },
        Tool {
            name: "running_plugins",
            description: "Hosted plugin devices running in the project now: device id, kind, latency in samples, tail (samples it rings on after silence; null: for ever), whether the plugin has an editor that can be shown here, and whether it is open. For a plugin running in its own host process (sandboxed): its pid and whether that process crashed or hung; a crashed effect passes its input through and a crashed instrument is silent until reload_plugin. Also says whether sandboxing is on.",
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
    let hosts = studio_host::sandbox::status();
    let running: Vec<Value> = live::running()
        .into_iter()
        .map(|r| {
            let h = hosts.iter().find(|h| h.tag == r.tag);
            json!({
                "device": r.tag,
                "kind": r.kind,
                "latency": r.latency,
                "tail": r.tail,
                "has_editor": live::has_editor(r.tag),
                "editor_open": live::editor_open(r.tag),
                "sandboxed": h.is_some(),
                "pid": h.map(|h| h.pid),
                "crashed": h.is_some_and(|h| h.crashed),
                "hung": h.is_some_and(|h| h.hung),
            })
        })
        .collect();
    let crashed = running.iter().filter(|p| p["crashed"] == true).count();
    Ok(json!({
        "running": running,
        "crashed": crashed,
        "sandbox": studio_host::sandbox::enabled(),
    }))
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

fn save_plugin_preset(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let (id, kind) = hosted_device(ctx, a)?;
    let name = args::str(a, "name")?;
    let desc = studio_host::plugin(&kind).ok_or_else(|| format!("{kind} is not installed"))?;
    if desc.format != studio_host::Format::Lv2 {
        return Err(format!(
            "{} is a {} plugin: saving user presets is for LV2 plugins",
            desc.name,
            desc.format.label()
        ));
    }
    let device = ctx.session.project().device(id).ok_or("no such device")?;
    let params: Vec<(String, f32)> = desc
        .params
        .iter()
        .map(|p| {
            let v = device.params.get(&p.id).copied().unwrap_or(p.default);
            (p.id.clone(), v)
        })
        .collect();
    let path = studio_host::lv2::user_presets::save_preset(&desc, name, &params)?;
    studio_host::refresh_presets();
    let actor = ctx.actor.clone();
    ctx.session.note_event(
        &actor,
        Source::Mcp,
        "plugin_preset_saved",
        json!({ "device": id, "kind": kind, "preset": name.trim() }),
    );
    Ok(json!({
        "device": id,
        "kind": kind,
        "preset": name.trim(),
        "path": path,
        "presets": studio_host::presets(&kind).len(),
    }))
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
        "presets": p.presets.len(),
    })
}

/// Whether every search word is in the plugin's name, vendor, category or kind.
fn matches(p: &PluginDesc, words: &[String]) -> bool {
    let text = format!("{} {} {} {}", p.name, p.vendor, p.category, p.kind()).to_lowercase();
    words.iter().all(|w| text.contains(w.as_str()))
}

fn words(q: &str) -> Vec<String> {
    q.to_lowercase()
        .split_whitespace()
        .map(str::to_string)
        .collect()
}

/// A plugin by kind, exact name, or search words (which must pick one).
fn find_plugin(q: &str) -> Result<PluginDesc, String> {
    let q = q.trim();
    if let Some(p) = studio_host::plugin(q) {
        return Ok(p);
    }
    let all = studio_host::plugins();
    let named: Vec<&PluginDesc> = all
        .iter()
        .filter(|p| p.name.eq_ignore_ascii_case(q))
        .collect();
    let found: Vec<&PluginDesc> = if named.is_empty() {
        let ws = words(q);
        all.iter().filter(|p| matches(p, &ws)).collect()
    } else {
        named
    };
    match found.as_slice() {
        [one] => Ok((*one).clone()),
        [] => Err(format!(
            "no installed plugin matches {q:?} (see list_plugins)"
        )),
        many => Err(format!(
            "{q:?} matches {} plugins: {}",
            many.len(),
            many.iter()
                .take(12)
                .map(|p| format!("{} ({})", p.name, p.kind()))
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}

fn get_plugin(_: &mut Ctx, a: &Value) -> Result<Value, String> {
    let p = find_plugin(args::str(a, "plugin")?)?;
    let kind = p.kind();
    let devices: Vec<Value> = live::running()
        .into_iter()
        .filter(|r| r.kind == kind)
        .map(|r| json!({ "device": r.tag, "latency": r.latency, "tail": r.tail }))
        .collect();
    let mut v = plugin_json(&p);
    v["description"] = json!(p.description);
    v["params"] = json!(p.params);
    v["presets"] = p
        .presets
        .iter()
        .map(|pr| json!({ "name": pr.name, "params": pr.params.iter().map(|(id, x)| (id.clone(), json!(x))).collect::<serde_json::Map<_, _>>() }))
        .collect();
    v["load_error"] = json!(studio_host::load_error(&kind));
    v["devices"] = json!(devices);
    v["insert_with"] = json!(match p.role {
        studio_device::DeviceRole::Instrument => "create_track",
        studio_device::DeviceRole::Effect => "add_effect",
    });
    Ok(v)
}

fn list_plugins(_: &mut Ctx, a: &Value) -> Result<Value, String> {
    let format = args::opt_str(a, "format")?;
    let role = args::opt_str(a, "role")?;
    let ws = words(args::opt_str(a, "query")?.unwrap_or(""));
    let plugins: Vec<Value> = studio_host::plugins()
        .iter()
        .filter(|p| matches(p, &ws))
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
    use studio_device::{DeviceRole, Unit};
    use studio_host::{Format, ParamDesc, PluginDesc, PresetDesc};

    // Tests here replace the global plugin registry: one at a time, with the other tests that
    // touch it.
    use crate::testing::PLUGIN_REGISTRY as REGISTRY;

    fn plugin(format: Format, id: &str, name: &str, vendor: &str, role: DeviceRole) -> PluginDesc {
        PluginDesc {
            format,
            id: id.into(),
            name: name.into(),
            vendor: vendor.into(),
            version: "1.0".into(),
            role,
            category: "Reverb".into(),
            description: "Big rooms.".into(),
            path: "/nowhere".into(),
            params: vec![ParamDesc {
                id: "size".into(),
                name: "Size".into(),
                min: 0.0,
                max: 1.0,
                default: 0.5,
                unit: Unit::Normal,
                choices: vec![],
                group: String::new(),
            }],
            presets: vec![PresetDesc {
                name: "Hall".into(),
                params: vec![("size".into(), 0.75)],
            }],
        }
    }

    #[test]
    fn finds_plugins_by_kind_name_or_words() {
        let _r = REGISTRY.lock().unwrap_or_else(|e| e.into_inner());
        studio_host::set_plugins(vec![
            plugin(
                Format::Lv2,
                "urn:calf:reverb",
                "Calf Reverb",
                "Calf Studio Gear",
                DeviceRole::Effect,
            ),
            plugin(
                Format::Clap,
                "com.acme.verb",
                "Verb",
                "Acme",
                DeviceRole::Effect,
            ),
        ]);
        let mut s = Studio::new();
        let v = s.call("list_plugins", json!({ "query": "calf" })).unwrap();
        assert_eq!(v["plugins"].as_array().unwrap().len(), 1);
        assert_eq!(v["plugins"][0]["presets"], 1);

        let v = s
            .call("get_plugin", json!({ "plugin": "clap:com.acme.verb" }))
            .unwrap();
        assert_eq!(v["name"], "Verb");
        let v = s
            .call("get_plugin", json!({ "plugin": "calf reverb" }))
            .unwrap();
        assert_eq!(v["kind"], "lv2:urn:calf:reverb");
        assert_eq!(v["vendor"], "Calf Studio Gear");
        assert_eq!(v["params"][0]["id"], "size");
        assert_eq!(
            v["presets"][0],
            json!({ "name": "Hall", "params": { "size": 0.75 } })
        );
        assert_eq!(v["insert_with"], "add_effect");
        assert_eq!(v["devices"], json!([]));
        let e = s
            .call("get_plugin", json!({ "plugin": "reverb" }))
            .unwrap_err();
        assert!(e.contains("matches 2 plugins"), "{e}");
        let e = s
            .call("get_plugin", json!({ "plugin": "nothing" }))
            .unwrap_err();
        assert!(e.contains("no installed plugin"), "{e}");
        studio_host::set_plugins(vec![]);
    }

    #[test]
    fn lists_and_blocks_plugin_files() {
        let _r = REGISTRY.lock().unwrap_or_else(|e| e.into_inner());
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
