//! VST3 preset files (`.vstpreset`) for hosted VST3 devices: the presets installed for a plugin,
//! loading one (its states become the device's data, one undoable step) and saving the device's
//! state as one. See `studio_host::vstpreset`.

use crate::plan::{reply, Plan};
use crate::{args, resolve, Ctx, Tool};
use serde_json::{json, Value};
use std::path::PathBuf;
use studio_core::{Command, Id, Source};
use studio_host::state::{decode, CONTROLLER_STATE_KEY, STATE_KEY};
use studio_host::{vstpreset, Format, PluginDesc};

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "list_vst3_presets",
            description: "The VST3 preset files (.vstpreset) installed for a hosted VST3 device's plugin (device id, or \"Track\" / \"Track/Effect\"), from the standard preset folders (<presets>/<vendor>/<plugin>/, sub-folders as banks). Load one with load_vst3_preset.",
            input_schema: || json!({ "type": "object", "properties": {
                "device": { "type": ["integer", "string"] },
            }, "required": ["device"] }),
            call: list_vst3_presets,
        },
        Tool {
            name: "load_vst3_preset",
            description: "Load a .vstpreset file into a hosted VST3 device: give `path` (as list_vst3_presets shows it) or the preset's `name`. Its component and controller states replace the device's (one undo step); a preset made for another plugin is refused.",
            input_schema: || json!({ "type": "object", "properties": {
                "device": { "type": ["integer", "string"] },
                "path": { "type": "string" },
                "name": { "type": "string" },
            }, "required": ["device"] }),
            call: load_vst3_preset,
        },
        Tool {
            name: "save_vst3_preset",
            description: "Save a hosted VST3 device's current state as a .vstpreset file: under `name` in the user's preset folder for the plugin (<presets>/<vendor>/<plugin>/<name>.vstpreset), or at `path`. Other VST3 hosts can open it. Refuses to replace a file unless `overwrite`.",
            input_schema: || json!({ "type": "object", "properties": {
                "device": { "type": ["integer", "string"] },
                "name": { "type": "string" },
                "path": { "type": "string" },
                "overwrite": { "type": "boolean" },
            }, "required": ["device"] }),
            call: save_vst3_preset,
        },
    ]
}

/// The device and the VST3 plugin it runs.
fn vst3_device(ctx: &Ctx, a: &Value) -> Result<(Id, PluginDesc), String> {
    let p = ctx.session.project();
    let id = resolve::device_arg(p, a, "device")?;
    let d = resolve::locate(p, id)
        .map(|l| l.device)
        .ok_or_else(|| format!("no device {id}"))?;
    match studio_host::parse_kind(&d.kind) {
        Some((Format::Vst3, _)) => {}
        _ => {
            return Err(format!(
                "{} is not a VST3 plugin ({}); .vstpreset files are for VST3 devices",
                d.name, d.kind
            ))
        }
    }
    let desc = studio_host::plugin(&d.kind)
        .ok_or_else(|| format!("the VST3 plugin {} is not installed", d.kind))?;
    Ok((id, desc))
}

fn note(ctx: &mut Ctx, what: &str, detail: Value) {
    let actor = ctx.actor.clone();
    ctx.session.note_event(&actor, Source::Mcp, what, detail);
}

fn list_vst3_presets(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let (id, desc) = vst3_device(ctx, a)?;
    let found = vstpreset::find(&desc.id, &desc.vendor, &desc.name);
    note(
        ctx,
        "browse_vst3_presets",
        json!({ "device": id, "kind": desc.kind(), "count": found.len() }),
    );
    Ok(json!({
        "device": id,
        "plugin": desc.name,
        "vendor": desc.vendor,
        "presets": found,
        "user_folder": vstpreset::user_folder(&desc.vendor, &desc.name),
    }))
}

fn load_vst3_preset(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let (id, desc) = vst3_device(ctx, a)?;
    let path = match (args::opt_str(a, "path")?, args::opt_str(a, "name")?) {
        (Some(p), _) => PathBuf::from(p),
        (None, Some(n)) => {
            let found = vstpreset::find(&desc.id, &desc.vendor, &desc.name);
            let want = n.trim().to_lowercase();
            found
                .iter()
                .find(|f| f.name.to_lowercase() == want)
                .or_else(|| found.iter().find(|f| f.name.to_lowercase().contains(&want)))
                .map(|f| f.path.clone())
                .ok_or_else(|| format!("{} has no preset called {n:?}", desc.name))?
        }
        (None, None) => return Err("give the preset's `path` or `name`".into()),
    };
    let preset = vstpreset::read(&path)?;
    if !vstpreset::is_for(&preset, &desc.id) {
        return Err(format!(
            "{} is a preset for another plugin (class {}), not {}",
            path.display(),
            preset.class_id,
            desc.name
        ));
    }
    let mut plan = Plan::new(ctx);
    for (key, value) in vstpreset::data_entries(&preset) {
        plan.push(Command::SetDeviceData {
            device: id,
            key,
            value,
        })?;
    }
    plan.commit(ctx)?;
    let name = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    Ok(reply(
        ctx,
        json!({ "device": id, "preset": name, "path": path }),
    ))
}

fn save_vst3_preset(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let (id, desc) = vst3_device(ctx, a)?;
    let device = resolve::locate(ctx.session.project(), id)
        .map(|l| l.device)
        .ok_or_else(|| format!("no device {id}"))?;
    let component = device
        .data
        .get(STATE_KEY)
        .filter(|s| !s.is_empty())
        .and_then(|s| decode(s))
        .ok_or_else(|| {
            format!(
                "{} has no saved state yet (change something in it, or save the project, first)",
                device.name
            )
        })?;
    let controller = device
        .data
        .get(CONTROLLER_STATE_KEY)
        .filter(|s| !s.is_empty())
        .and_then(|s| decode(s));
    let path = match (args::opt_str(a, "path")?, args::opt_str(a, "name")?) {
        (Some(p), _) => PathBuf::from(p),
        (None, Some(n)) => vstpreset::user_path(&desc.vendor, &desc.name, n)
            .ok_or("there is no preset folder (no home directory)")?,
        (None, None) => return Err("give the preset a `name` (or a `path`)".into()),
    };
    if path.exists() && !args::bool_or(a, "overwrite", false)? {
        return Err(format!(
            "{} exists; pass overwrite: true to replace it",
            path.display()
        ));
    }
    let preset = vstpreset::Preset {
        class_id: vstpreset::canonical_class_id(&desc.id),
        component,
        controller,
        info: None,
    };
    vstpreset::write(&path, &preset)?;
    note(
        ctx,
        "save_vst3_preset",
        json!({ "device": id, "kind": desc.kind(), "path": path }),
    );
    Ok(json!({ "device": id, "path": path }))
}

#[cfg(test)]
mod tests {
    use crate::testing::Studio;
    use serde_json::json;
    use studio_core::Command;
    use studio_device::DeviceRole;
    use studio_host::state::{decode, encode, STATE_KEY};
    use studio_host::{vstpreset, Format, PluginDesc};

    const CID: &str = "ABCDEF0123456789ABCDEF0123456789";

    #[test]
    fn saves_lists_and_loads_vst3_presets() {
        let _registry = crate::testing::PLUGIN_REGISTRY
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let root =
            std::env::temp_dir().join(format!("nervess-mcp-vstpreset-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::env::set_var(vstpreset::PRESET_DIR_ENV, &root);
        std::env::set_var(studio_host::NO_PLUGINS_ENV, "1");
        studio_host::set_plugins(vec![PluginDesc {
            format: Format::Vst3,
            id: CID.into(),
            name: "Fake Comp".into(),
            vendor: "Acme".into(),
            version: "1".into(),
            role: DeviceRole::Effect,
            category: "Dynamics".into(),
            description: String::new(),
            path: "/nowhere/Fake.vst3".into(),
            params: vec![],
            presets: vec![],
        }]);
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Bus", "instrument": "synth.basic" }),
        );
        let kind = format!("vst3:{CID}");
        let v = s.ok("add_effect", json!({ "track": "Bus", "effect": kind }));
        let fx = v["device"].as_u64().unwrap_or_else(|| panic!("{v}"));

        let e = s
            .call("save_vst3_preset", json!({ "device": fx, "name": "Glue" }))
            .unwrap_err();
        assert!(e.contains("no saved state"), "{e}");
        s.session
            .execute(
                &studio_core::Actor::human(),
                studio_core::Source::Ui,
                Command::SetDeviceData {
                    device: fx,
                    key: STATE_KEY.into(),
                    value: encode(b"glue state"),
                },
            )
            .unwrap();
        let v = s.ok("save_vst3_preset", json!({ "device": fx, "name": "Glue" }));
        let path = v["path"].as_str().unwrap().to_string();
        assert!(path.ends_with("Acme/Fake Comp/Glue.vstpreset"), "{path}");
        let e = s
            .call("save_vst3_preset", json!({ "device": fx, "name": "Glue" }))
            .unwrap_err();
        assert!(e.contains("overwrite"), "{e}");

        let v = s.ok("list_vst3_presets", json!({ "device": fx }));
        assert_eq!(v["presets"][0]["name"], "Glue", "{v}");

        // Another state, then the preset brings the saved one back, undoably.
        s.session
            .execute(
                &studio_core::Actor::human(),
                studio_core::Source::Ui,
                Command::SetDeviceData {
                    device: fx,
                    key: STATE_KEY.into(),
                    value: encode(b"other"),
                },
            )
            .unwrap();
        s.ok("load_vst3_preset", json!({ "device": fx, "name": "glue" }));
        let state = |s: &Studio| {
            let d = s.project().device(fx).unwrap().data.get(STATE_KEY).cloned();
            d.and_then(|v| decode(&v))
        };
        assert_eq!(state(&s).as_deref(), Some(&b"glue state"[..]));
        assert!(s
            .session
            .undo(&studio_core::Actor::human(), studio_core::Source::Ui));
        assert_eq!(state(&s).as_deref(), Some(&b"other"[..]));

        // A preset for another plugin is refused.
        let other = root.join("other.vstpreset");
        vstpreset::write(
            &other,
            &vstpreset::Preset {
                class_id: "0".repeat(32),
                component: vec![1],
                controller: None,
                info: None,
            },
        )
        .unwrap();
        let e = s
            .call(
                "load_vst3_preset",
                json!({ "device": fx, "path": other.to_string_lossy() }),
            )
            .unwrap_err();
        assert!(e.contains("another plugin"), "{e}");
        let e = s
            .call("list_vst3_presets", json!({ "device": "Bus" }))
            .unwrap_err();
        assert!(e.contains("not a VST3 plugin"), "{e}");
        std::fs::remove_dir_all(&root).unwrap();
        studio_host::set_plugins(Vec::new());
    }
}
