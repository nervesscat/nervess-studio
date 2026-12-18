//! The multisampler (`synth.multisampler`): load an SFZ or SoundFont library, list a
//! SoundFont's presets, and add, change, remove or list zones. Every change is one undoable
//! step of `SetDeviceData` commands.

use crate::notation::pitch_value;
use crate::plan::{reply, Plan};
use crate::tools::soundbanks::library;
use crate::{args, resolve, Ctx, Tool};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use studio_core::{Command, Id};
use studio_files::presets::{self as store, PresetStore};
use studio_soundbank::Entry;
use studio_synths::multisampler::load_sample;
use studio_synths::{bankref, sf2, sfz};

const KIND: &str = "synth.multisampler";

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "load_multisample",
            description: "Load a sampled-instrument library into a synth.multisampler: an .sfz file (its regions become zones; sample paths resolve against its folder), a folder of WAVs auto-mapped by file name (note like C4, velocity layer pp..ff or v1.., round robin rr1.., `rel` release samples) or a SoundFont .sf2 (one preset: `preset` = index, \"bank:program\" or name; default the first). A SoundFont from outside the library is copied into the soundbank library once per content (never moved), its presets become synth.multisampler user presets named `<Bank> – <Preset>`, and the device points at the library copy (`soundbank:<id>/<file>`) so it keeps playing if the original is deleted; a `soundbank:` path or a file already in the library loads without another copy. Checked by parsing it first; replaces the previously loaded library (inline zones from set_zone stay). One undoable step; returns the zone count, key range and (for SFZ) the opcodes it ignored.",
            input_schema: || json!({ "type": "object", "properties": {
                "device": { "type": ["integer", "string"], "description": "Device id, or a track name for its instrument" },
                "path": { "type": "string", "description": ".sfz or .sf2 path (absolute, relative to the data directory, or ~/...), a folder of WAVs, a soundbank:<id>[/<file>] reference, or \"\" to unload" },
                "preset": { "type": ["integer", "string"], "description": "SoundFont preset: index, \"bank:program\" or name" },
            }, "required": ["device", "path"] }),
            call: load_multisample,
        },
        Tool {
            name: "list_soundfont_presets",
            description: "The presets of a SoundFont (.sf2) file: index, name, bank and program, for load_multisample's `preset`. Accepts a plain path or a `soundbank:<id>[/<file>]` library reference.",
            input_schema: || json!({ "type": "object", "properties": {
                "path": { "type": "string", "description": ".sf2 path (absolute, relative to the data directory, or ~/...), or soundbank:<id>[/<file>]" },
            }, "required": ["path"] }),
            call: list_soundfont_presets,
        },
        Tool {
            name: "set_zone",
            description: "Add or replace one zone of a synth.multisampler (data `region.<name>`): `sample` (WAV path, \"factory:<name>\" or a generator like \"*sine\"), keys `lo`..`hi` with `root` (MIDI numbers or names like C4), velocities `vel_lo`..`vel_hi`, and any extra SFZ opcodes in `opcodes` (e.g. \"loop_mode=loop_continuous loop_crossfade=0.05 ampeg_release=1.2 seq_length=2 seq_position=1 trigger=release group=1 off_by=2 cutoff=2000\"). `sample` \"\" removes the zone. Checked by loading the sample first. One undoable step.",
            input_schema: || json!({ "type": "object", "properties": {
                "device": { "type": ["integer", "string"] },
                "name": { "type": "string", "description": "Zone name, e.g. \"c3_soft\"" },
                "sample": { "type": "string" },
                "root": { "type": ["integer", "string"] },
                "lo": { "type": ["integer", "string"] },
                "hi": { "type": ["integer", "string"] },
                "vel_lo": { "type": "integer", "minimum": 1, "maximum": 127 },
                "vel_hi": { "type": "integer", "minimum": 1, "maximum": 127 },
                "opcodes": { "type": "string", "description": "More SFZ opcodes, space-separated key=value" },
            }, "required": ["device", "name", "sample"] }),
            call: set_zone,
        },
        Tool {
            name: "list_zones",
            description: "The zones of a synth.multisampler, from its SFZ library and its inline zones: name or source, sample, key and velocity range, root, trigger, round-robin position, loop mode and choke group. SoundFont zones are summarised by preset.",
            input_schema: || json!({ "type": "object", "properties": {
                "device": { "type": ["integer", "string"] },
            }, "required": ["device"] }),
            call: list_zones,
        },
    ]
}

/// A path argument: absolute as given, `~/...` under the user's home, else under the data dir.
fn resolve_path(ctx: &Ctx, p: &str) -> Result<PathBuf, String> {
    let p = p.trim();
    if p.is_empty() {
        return Err("an empty path".into());
    }
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from);
    if p == "~" {
        return home.ok_or_else(|| "cannot tell the user's home directory".to_string());
    }
    if let Some(rest) = p.strip_prefix("~/").or_else(|| p.strip_prefix("~\\")) {
        let home = home.ok_or_else(|| "cannot tell the user's home directory".to_string())?;
        return Ok(home.join(rest));
    }
    let p = Path::new(p);
    Ok(if p.is_absolute() {
        p.to_path_buf()
    } else {
        let data = std::path::absolute(&ctx.data_dir).unwrap_or_else(|_| ctx.data_dir.clone());
        data.join(p)
    })
}

/// The `soundbank:<id>/<file>` reference a device stores for a library entry.
fn soundbank_ref(entry: &Entry) -> String {
    if entry.file.is_empty() {
        format!("soundbank:{}", entry.id)
    } else {
        format!("soundbank:{}/{}", entry.id, entry.file)
    }
}

/// The on-disk path a data value stands for: through the library for a `soundbank:` reference.
fn data_path(ctx: &Ctx, value: &str) -> PathBuf {
    // Only this call's data-dir library resolves `soundbank:` references; a missing one stays
    // as written so the loader reports it instead of another library's file.
    if bankref::parse(value).is_some() {
        return library(ctx)
            .data_path(value)
            .unwrap_or_else(|| PathBuf::from(value));
    }
    PathBuf::from(bankref::resolve(value))
}

/// One plain line for a SoundFont load error: the file is named once, without its folder and
/// without the reader's raw OS wording.
fn sf2_load_error(name: &str, path: &Path, reason: &str) -> String {
    let shown = path.display().to_string();
    let plain = |text: &str| -> String {
        if text.starts_with("No such file") {
            "no such file".into()
        } else if text.starts_with("Permission denied") {
            "permission denied".into()
        } else if let Some((head, _)) = text.split_once(" (os error ") {
            head.to_ascii_lowercase()
        } else {
            text.to_string()
        }
    };
    if let Some(rest) = reason.strip_prefix(&format!("{shown}: ")) {
        return format!("{name}: {}", plain(rest));
    }
    if let Some(rest) = reason.strip_prefix(&format!("{shown} is larger than ")) {
        return format!("{name}: file is larger than {rest}");
    }
    format!("{name}: {reason}")
}

/// `<Bank> – <Preset>`, kept within the preset store's name limit: the bank part is shortened
/// first so the SoundFont's preset name stays whole where it fits.
fn preset_title(bank: &str, preset: &str, suffix: &str) -> String {
    let sep = " – ";
    let fixed = suffix.chars().count() + sep.chars().count();
    let room = store::MAX_NAME.saturating_sub(fixed + preset.chars().count());
    let bank: String = bank.chars().take(room).collect();
    let bank = bank.trim_end();
    if bank.is_empty() {
        let room = store::MAX_NAME.saturating_sub(suffix.chars().count());
        let p: String = preset.chars().take(room).collect();
        format!("{}{suffix}", p.trim_end())
    } else {
        format!("{bank}{sep}{preset}{suffix}")
    }
}

/// Registers every preset of a SoundFont as a `synth.multisampler` user preset whose data points
/// at the library copy. Re-importing the same file reuses existing presets (same data), never
/// overwrites a preset of another name, and gives repeated or colliding names a deterministic
/// suffix. Returns how many presets were created.
/// Whether a preset is one the import registered for this bank: tagged `soundfont` and with the
/// library entry's id, not one the user saved from a device that uses the SoundFont.
fn is_imported(u: &store::UserPreset, id: &str) -> bool {
    u.tags.iter().any(|t| t == "soundfont") && u.tags.iter().any(|t| t == id)
}

fn register_presets(
    ctx: &Ctx,
    entry: &Entry,
    presets: &[sf2::PresetInfo],
) -> Result<usize, String> {
    let store = PresetStore::new(&ctx.data_dir);
    let mut existing = store.list_devices(Some(KIND));
    let sf2_ref = soundbank_ref(entry);
    let selectors: std::collections::BTreeSet<String> = presets
        .iter()
        .map(|p| format!("{}:{}", p.bank, p.program))
        .collect();
    // Imported presets of this library reference whose selector the current copy does not have
    // cannot load: drop them instead of keeping stale names from an older content under this id.
    // Only presets this feature registered (tagged `soundfont` and with the entry's id) are
    // dropped: a user's own preset may use a name or index selector that is still valid here.
    let stale: Vec<String> = existing
        .iter()
        .filter(|u| {
            is_imported(u, &entry.id)
                && u.data.get("sf2") == Some(&sf2_ref)
                && u.data
                    .get("sf2_preset")
                    .is_some_and(|s| !selectors.contains(s))
        })
        .map(|u| u.name.clone())
        .collect();
    for name in &stale {
        let _ = store.delete_device(KIND, name);
    }
    existing.retain(|u| !stale.contains(&u.name));
    let mut created = 0;
    for p in presets {
        let selector = format!("{}:{}", p.bank, p.program);
        let same = existing.iter().find(|u| {
            is_imported(u, &entry.id)
                && u.data.get("sf2") == Some(&sf2_ref)
                && u.data.get("sf2_preset").map(String::as_str) == Some(selector.as_str())
        });
        if same.is_some() {
            continue;
        }
        let repeated = presets.iter().filter(|q| q.name == p.name).count() > 1;
        let suffix = if repeated {
            format!(" ({selector})")
        } else {
            String::new()
        };
        let mut name = preset_title(&entry.name, &p.name, &suffix);
        let mut n = 2;
        while existing
            .iter()
            .any(|u| u.kind == KIND && u.name.eq_ignore_ascii_case(name.trim()))
        {
            name = preset_title(&entry.name, &p.name, &format!("{suffix} ({n})"));
            n += 1;
        }
        let preset = store::UserPreset {
            name,
            kind: KIND.into(),
            tags: vec!["soundfont".into(), entry.id.clone()],
            category: entry.name.clone(),
            params: BTreeMap::new(),
            data: BTreeMap::from([
                ("sf2".to_string(), sf2_ref.clone()),
                ("sf2_preset".to_string(), selector),
            ]),
            created: 0,
            modified: 0,
        };
        let saved = store.save_device(preset, false).map_err(|e| match e {
            studio_files::Error::Invalid { reason, .. } => reason,
            e => e.to_string(),
        })?;
        existing.push(saved);
        created += 1;
    }
    Ok(created)
}

fn multisampler(ctx: &Ctx, a: &Value) -> Result<Id, String> {
    let p = ctx.session.project();
    let device = resolve::device_arg(p, a, "device")?;
    let kind = &p.device(device).unwrap().kind;
    if kind != KIND {
        return Err(format!("device {device} is {kind}, not {KIND}"));
    }
    Ok(device)
}

fn data_of(ctx: &Ctx, device: Id) -> std::collections::BTreeMap<String, String> {
    ctx.session
        .project()
        .device(device)
        .map(|d| d.data.clone().into_iter().collect())
        .unwrap_or_default()
}

fn region_json(r: &sfz::Region, source: &str) -> Value {
    json!({
        "source": source,
        "sample": r.sample,
        "keys": [r.lokey, r.hikey],
        "velocities": [r.lovel, r.hivel],
        "root": r.keycenter,
        "trigger": format!("{:?}", r.trigger).to_lowercase(),
        "round_robin": (r.seq_length > 1).then(|| json!([r.seq_position, r.seq_length])),
        "loop": r.loop_mode.map(|m| format!("{m:?}").to_lowercase()),
        "group": r.group,
        "off_by": r.off_by,
    })
}

fn key_span(regions: &[sfz::Region]) -> Value {
    let lo = regions.iter().map(|r| r.lokey).min();
    let hi = regions.iter().map(|r| r.hikey).max();
    match (lo, hi) {
        (Some(l), Some(h)) => json!([l, h]),
        _ => Value::Null,
    }
}

fn load_multisample(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let device = multisampler(ctx, a)?;
    let raw = args::str(a, "path")?;
    let preset = match a.get("preset") {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.trim().to_string(),
        Some(Value::Number(n)) => n.to_string(),
        Some(v) => {
            return Err(format!(
                "`preset` is an index, \"bank:program\" or a name, got {v}"
            ))
        }
    };
    let data = data_of(ctx, device);
    let mut plan = Plan::new(ctx);
    let set = |plan: &mut Plan, key: &str, value: &str| -> Result<(), String> {
        if data.get(key).map_or(value.is_empty(), |v| v == value) {
            return Ok(());
        }
        plan.push(Command::SetDeviceData {
            device,
            key: key.into(),
            value: value.into(),
        })
        .map(|_| ())
    };
    if raw.trim().is_empty() {
        for k in ["sfz", "sf2", "sf2_preset", "folder"] {
            set(&mut plan, k, "")?;
        }
        plan.commit(ctx)?;
        return Ok(reply(ctx, json!({ "device": device, "unloaded": true })));
    }
    let is_bank = bankref::parse(raw.trim()).is_some();
    let path = if is_bank {
        PathBuf::new()
    } else {
        resolve_path(ctx, raw)?
    };
    let shown = path.to_string_lossy().into_owned();
    let ext = if is_bank {
        "sf2".to_string()
    } else {
        path.extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default()
    };
    let out = match ext.as_str() {
        _ if path.is_dir() => {
            let regions = studio_synths::automap::map_folder(&path)?;
            for k in ["sfz", "sf2", "sf2_preset"] {
                set(&mut plan, k, "")?;
            }
            set(&mut plan, "folder", &shown)?;
            let layers = regions
                .iter()
                .map(|r| (r.lovel, r.hivel))
                .collect::<std::collections::BTreeSet<_>>()
                .len();
            json!({
                "device": device,
                "format": "folder",
                "path": shown,
                "zones": regions.len(),
                "keys": key_span(&regions),
                "velocity_layers": layers,
                "round_robin": regions.iter().any(|r| r.seq_length > 1),
                "release_samples": regions.iter().filter(|r| r.trigger == sfz::Trigger::Release).count(),
            })
        }
        "sfz" => {
            let parsed = sfz::load(&path)?;
            if parsed.regions.is_empty() {
                return Err(format!("{shown} has no regions with a sample"));
            }
            let missing: Vec<&str> = parsed
                .regions
                .iter()
                .map(|r| r.sample.as_str())
                .filter(|s| !s.starts_with('*') && !Path::new(s).is_file())
                .take(5)
                .collect();
            set(&mut plan, "sf2", "")?;
            set(&mut plan, "sf2_preset", "")?;
            set(&mut plan, "folder", "")?;
            set(&mut plan, "sfz", &shown)?;
            json!({
                "device": device,
                "format": "sfz",
                "path": shown,
                "zones": parsed.regions.len(),
                "keys": key_span(&parsed.regions),
                "ignored_opcodes": parsed.unsupported,
                "missing_samples": missing,
            })
        }
        "sf2" => {
            let lib = library(ctx);
            let (entry, source_path, data_value, reused) = match bankref::parse(raw.trim()) {
                Some((id, rel)) => {
                    let entry = lib.get(id).ok_or_else(|| {
                        format!("no soundbank `{id}`; list_soundbanks shows them")
                    })?;
                    let p = lib.path_of(id, rel).ok_or_else(|| {
                        format!("soundbank `{id}`: the SoundFont is missing from the library")
                    })?;
                    let value = if rel.is_empty() {
                        soundbank_ref(&entry)
                    } else {
                        raw.trim().to_string()
                    };
                    (entry, p, value, true)
                }
                None => {
                    // Check the file and the preset selector first: a failed load must not copy
                    // the file or save a library entry. The reason names the file, not its path:
                    // the interface already prefixes what the person dropped.
                    let name = path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| shown.clone());
                    // The reader names the path (and its raw OS error text): a missing or
                    // unreadable file gets one plain reason, and any other read error drops
                    // the folder so the dropped file is named once.
                    if !path.is_file() {
                        return Err(format!("{name}: no such file"));
                    }
                    if let Err(e) = std::fs::File::open(&path) {
                        let reason = match e.kind() {
                            std::io::ErrorKind::NotFound => "no such file",
                            std::io::ErrorKind::PermissionDenied => "permission denied",
                            _ => "cannot be read",
                        };
                        return Err(format!("{name}: {reason}"));
                    }
                    sf2::load(&path, &preset).map_err(|e| sf2_load_error(&name, &path, &e))?;
                    let imported = lib.import_sf2(&path)?;
                    let p = lib
                        .main_path(&imported.entry)
                        .ok_or_else(|| format!("{shown}: the library copy is missing"))?;
                    let value = soundbank_ref(&imported.entry);
                    (imported.entry, p, value, imported.reused)
                }
            };
            let loaded = sf2::load(&source_path, &preset)?;
            let presets = sf2::presets(&source_path)?;
            let created = register_presets(ctx, &entry, &presets)?;
            for k in ["sfz", "folder"] {
                set(&mut plan, k, "")?;
            }
            set(&mut plan, "sf2", &data_value)?;
            // An omitted selector means the first preset: store that selector explicitly so the
            // device has both `sf2` and `sf2_preset`, while an explicit selector stays as given.
            let stored_preset = if preset.trim().is_empty() {
                format!("{}:{}", loaded.preset.bank, loaded.preset.program)
            } else {
                preset.clone()
            };
            set(&mut plan, "sf2_preset", &stored_preset)?;
            let link = studio_soundbank::link_for(&entry);
            let current = plan.project().soundbanks.iter().find(|l| l.id == entry.id);
            if current != Some(&link) {
                plan.push(Command::LinkSoundbank { link })?;
            }
            let regions: Vec<sfz::Region> = loaded.zones.iter().map(|(r, _)| r.clone()).collect();
            json!({
                "device": device,
                "format": "sf2",
                "path": data_value,
                "soundbank": { "id": entry.id, "name": entry.name, "file": entry.file },
                "reused": reused,
                "presets_added": created,
                "preset": { "name": loaded.preset.name, "bank": loaded.preset.bank, "program": loaded.preset.program },
                "zones": regions.len(),
                "keys": key_span(&regions),
            })
        }
        _ => return Err(format!("{shown}: expected an .sfz or .sf2 file")),
    };
    plan.commit(ctx)?;
    Ok(reply(ctx, out))
}

fn list_soundfont_presets(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let raw = args::str(a, "path")?;
    let path = match bankref::parse(raw.trim()) {
        Some((id, rel)) => library(ctx).path_of(id, rel).ok_or_else(|| {
            format!("soundbank `{id}`: the SoundFont is missing from the library")
        })?,
        None => resolve_path(ctx, raw)?,
    };
    let list: Vec<Value> = sf2::presets(&path)?
        .into_iter()
        .enumerate()
        .map(|(i, p)| json!({ "index": i, "name": p.name, "bank": p.bank, "program": p.program }))
        .collect();
    Ok(json!({ "path": path.to_string_lossy(), "presets": list }))
}

fn key_arg(a: &Value, key: &str) -> Result<Option<u8>, String> {
    match a.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => pitch_value(v)
            .map(Some)
            .map_err(|e| format!("`{key}`: {e}")),
    }
}

fn vel_arg(a: &Value, key: &str) -> Result<Option<u8>, String> {
    match args::opt_u64(a, key)? {
        None => Ok(None),
        Some(v) if (1..=127).contains(&v) => Ok(Some(v as u8)),
        Some(v) => Err(format!("`{key}` is 1..127, got {v}")),
    }
}

fn set_zone(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let device = multisampler(ctx, a)?;
    let name = args::str(a, "name")?.trim();
    if name.is_empty() || name.contains(char::is_whitespace) {
        return Err(format!("`name` is one word, got {name:?}"));
    }
    let key = format!("region.{name}");
    let raw = args::str(a, "sample")?.trim();
    if raw.is_empty() {
        if !data_of(ctx, device).contains_key(&key) {
            return Err(format!("no zone {name:?}"));
        }
        let mut plan = Plan::new(ctx);
        plan.push(Command::SetDeviceData {
            device,
            key: key.clone(),
            value: String::new(),
        })?;
        plan.commit(ctx)?;
        return Ok(reply(ctx, json!({ "device": device, "removed": name })));
    }
    let sample = if raw.starts_with('*') || raw.starts_with("factory:") {
        raw.to_string()
    } else {
        resolve_path(ctx, raw)?.to_string_lossy().into_owned()
    };
    let buf = load_sample(&sample).map_err(|e| format!("cannot load {raw}: {e}"))?;
    let mut ops = vec![format!("sample={sample}")];
    let (lo, hi) = (key_arg(a, "lo")?, key_arg(a, "hi")?);
    if let (Some(l), Some(h)) = (lo, hi) {
        if l > h {
            return Err(format!("zone keys run lo..hi, got {l}..{h}"));
        }
    }
    if let Some(l) = lo {
        ops.push(format!("lokey={l}"));
    }
    if let Some(h) = hi {
        ops.push(format!("hikey={h}"));
    }
    if let Some(r) = key_arg(a, "root")? {
        ops.push(format!("pitch_keycenter={r}"));
    }
    let (vl, vh) = (vel_arg(a, "vel_lo")?, vel_arg(a, "vel_hi")?);
    if let (Some(l), Some(h)) = (vl, vh) {
        if l > h {
            return Err(format!("zone velocities run vel_lo..vel_hi, got {l}..{h}"));
        }
    }
    if let Some(l) = vl {
        ops.push(format!("lovel={l}"));
    }
    if let Some(h) = vh {
        ops.push(format!("hivel={h}"));
    }
    if let Some(extra) = args::opt_str(a, "opcodes")? {
        let extra = extra.trim();
        if extra.contains("sample=") {
            return Err("give the sample in `sample`, not in `opcodes`".into());
        }
        if !extra.is_empty() {
            ops.push(extra.to_string());
        }
    }
    let value = ops.join(" ");
    // A zone's sample path comes first and may hold spaces: the parser reads it up to the
    // next opcode, as SFZ does.
    let region = sfz::parse_region(&value, Path::new("/"))?;
    let mut plan = Plan::new(ctx);
    plan.push(Command::SetDeviceData {
        device,
        key: key.clone(),
        value: value.clone(),
    })?;
    plan.commit(ctx)?;
    let mut out = region_json(&region, &key);
    if let Some(o) = out.as_object_mut() {
        o.insert("device".into(), json!(device));
        o.insert("value".into(), json!(value));
        o.insert(
            "seconds".into(),
            json!(buf.len() as f64 / buf.rate.max(1.0) as f64),
        );
    }
    Ok(reply(ctx, out))
}

fn list_zones(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let device = multisampler(ctx, a)?;
    let data = data_of(ctx, device);
    let mut zones = Vec::new();
    let mut errors = Vec::new();
    if let Some(path) = data.get("folder").filter(|p| !p.is_empty()) {
        let path = data_path(ctx, path);
        match studio_synths::automap::map_folder(&path) {
            Ok(r) => zones.extend(r.iter().map(|r| region_json(r, "folder"))),
            Err(e) => errors.push(format!("folder: {e}")),
        }
    }
    if let Some(path) = data.get("sfz").filter(|p| !p.is_empty()) {
        let path = data_path(ctx, path);
        match sfz::load(&path) {
            Ok(p) => zones.extend(p.regions.iter().map(|r| region_json(r, "sfz"))),
            Err(e) => errors.push(format!("sfz: {e}")),
        }
    }
    let mut soundfont = Value::Null;
    if let Some(path) = data.get("sf2").filter(|p| !p.is_empty()) {
        let preset = data.get("sf2_preset").cloned().unwrap_or_default();
        let path = data_path(ctx, path);
        match sf2::load(&path, &preset) {
            Ok(l) => {
                let regions: Vec<sfz::Region> = l.zones.into_iter().map(|(r, _)| r).collect();
                soundfont = json!({
                    "path": path.to_string_lossy(),
                    "preset": l.preset.name,
                    "zones": regions.len(),
                    "keys": key_span(&regions),
                });
            }
            Err(e) => errors.push(format!("sf2: {e}")),
        }
    }
    for (k, v) in data.iter().filter(|(k, _)| k.starts_with("region.")) {
        match sfz::parse_region(v, Path::new("/")) {
            Ok(r) => zones.push(region_json(&r, k)),
            Err(e) => errors.push(format!("{k}: {e}")),
        }
    }
    Ok(json!({
        "device": device,
        "zones": zones,
        "soundfont": soundfont,
        "errors": errors,
        "hint": if zones.is_empty() && soundfont.is_null() {
            "No zones: the factory piano plays. Load a library with load_multisample or add zones with set_zone."
        } else {
            "Change a zone with set_zone{name, ...}; inline zones are named region.<name>."
        },
    }))
}

#[cfg(test)]
mod tests {
    use crate::testing::Studio;
    use serde_json::json;
    use studio_soundbank::Library;

    fn studio() -> Studio {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Lib", "instrument": "synth.multisampler" }),
        );
        s
    }

    fn data(s: &Studio) -> std::collections::BTreeMap<String, String> {
        s.project().tracks[0]
            .instrument
            .as_ref()
            .unwrap()
            .data
            .clone()
            .into_iter()
            .collect()
    }

    #[test]
    fn zones_are_set_listed_removed_and_undone() {
        let mut s = studio();
        let v = s.ok(
            "set_zone",
            json!({ "device": "Lib", "name": "low", "sample": "*saw", "lo": "C2", "hi": 59,
                    "root": "C3", "vel_hi": 100, "opcodes": "seq_length=2 seq_position=1" }),
        );
        assert_eq!(v["keys"], json!([36, 59]));
        assert_eq!(v["root"], 48);
        assert_eq!(v["round_robin"], json!([1, 2]));
        assert_eq!(
            data(&s)["region.low"],
            "sample=*saw lokey=36 hikey=59 pitch_keycenter=48 hivel=100 seq_length=2 seq_position=1"
        );
        s.ok(
            "set_zone",
            json!({ "device": "Lib", "name": "rel", "sample": "factory:piano",
                    "opcodes": "trigger=release" }),
        );
        let l = s.ok("list_zones", json!({ "device": "Lib" }));
        assert_eq!(l["zones"].as_array().unwrap().len(), 2);
        assert!(l["zones"]
            .as_array()
            .unwrap()
            .iter()
            .any(|z| z["trigger"] == "release"));
        s.ok(
            "set_zone",
            json!({ "device": "Lib", "name": "rel", "sample": "" }),
        );
        assert!(!data(&s).contains_key("region.rel"));
        s.ok("undo", json!({}));
        assert!(data(&s).contains_key("region.rel"));
        assert!(s
            .call(
                "set_zone",
                json!({ "device": "Lib", "name": "x", "sample": "*nope" })
            )
            .unwrap_err()
            .contains("cannot load"));
        assert!(s
            .call(
                "set_zone",
                json!({ "device": "Lib", "name": "x", "sample": "*sine", "lo": 70, "hi": 60 })
            )
            .unwrap_err()
            .contains("lo..hi"));
    }

    #[test]
    fn loads_sfz_and_soundfonts() {
        let mut s = studio();
        let dir = s.data_dir.join("libs");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("synth.sfz"),
            "<group> amp_velcurve_1=1\n<region> sample=*sine lokey=0 hikey=63\n\
             <region> sample=*saw lokey=64 hikey=127\n",
        )
        .unwrap();
        let v = s.ok(
            "load_multisample",
            json!({ "device": "Lib", "path": "libs/synth.sfz" }),
        );
        assert_eq!(v["zones"], 2);
        assert_eq!(v["keys"], json!([0, 127]));
        assert_eq!(v["ignored_opcodes"], json!(["amp_velcurve_1"]));
        assert!(data(&s)["sfz"].ends_with("synth.sfz"));

        std::fs::write(
            dir.join("tiny.sf2"),
            studio_synths::sf2::tests_support::tiny_sf2(),
        )
        .unwrap();
        let p = s.ok("list_soundfont_presets", json!({ "path": "libs/tiny.sf2" }));
        assert_eq!(p["presets"][0]["name"], "Test");
        let v = s.ok(
            "load_multisample",
            json!({ "device": "Lib", "path": "libs/tiny.sf2", "preset": "0:5" }),
        );
        assert_eq!(v["zones"], 2);
        let d = data(&s);
        assert!(!d.contains_key("sfz"), "the SFZ is replaced");
        assert!(
            d["sf2"].starts_with("soundbank:"),
            "the SoundFont plays from its library copy: {d:?}"
        );
        assert_eq!(d["sf2_preset"], "0:5");
        let l = s.ok("list_zones", json!({ "device": "Lib" }));
        assert_eq!(l["soundfont"]["preset"], "Test");
        s.ok("undo", json!({}));
        assert!(data(&s).contains_key("sfz"));
        assert!(s
            .call(
                "load_multisample",
                json!({ "device": "Lib", "path": "libs/tiny.sf2", "preset": "9" })
            )
            .unwrap_err()
            .contains("preset"));
        assert!(s
            .call(
                "load_multisample",
                json!({ "device": "Lib", "path": "libs/x.wav" })
            )
            .unwrap_err()
            .contains(".sfz or .sf2"));
    }

    #[test]
    fn a_library_loads_plays_and_undoes_as_one_step() {
        let _guard = crate::testing::SOUNDBANK_RESOLVER
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let mut s = Studio::new();
        let lib = Library::open(&s.data_dir);
        lib.install_resolver();
        s.ok(
            "create_track",
            json!({ "name": "Lib", "instrument": "synth.multisampler", "notes": "C4 E4 G4" }),
        );
        let dir = s.data_dir.join("libs");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("synth.sfz"),
            "<region> sample=*sine lokey=0 hikey=127\n",
        )
        .unwrap();
        s.ok(
            "load_multisample",
            json!({ "device": "Lib", "path": "libs/synth.sfz" }),
        );
        std::fs::write(
            dir.join("font.sf2"),
            studio_synths::sf2::tests_support::tiny_sf2(),
        )
        .unwrap();
        s.ok(
            "load_multisample",
            json!({ "device": "Lib", "path": "libs/font.sf2" }),
        );
        let d = data(&s);
        assert!(
            d["sf2"] == "soundbank:font/font.sf2" && !d.contains_key("sfz"),
            "{d:?}"
        );
        assert_eq!(
            d["sf2_preset"], "0:5",
            "the default first preset is stored: {d:?}"
        );
        let r = s.ok("render_track", json!({ "track": "Lib", "seconds": 1.0 }));
        assert_eq!(r["silent"], false, "{r}");
        s.ok("undo", json!({}));
        assert!(data(&s)["sfz"].ends_with("synth.sfz"));
        assert!(!data(&s).contains_key("sf2"));
    }

    #[test]
    fn importing_never_overwrites_an_existing_preset_and_keeps_names_short() {
        let mut s = studio();
        // A user preset already holding the name the SoundFont's Flute preset would take.
        s.ok(
            "save_preset",
            json!({ "device": "Lib", "name": "Pokemon DPP – Flute", "tags": ["mine"], "category": "Mine" }),
        );
        let dir = s.data_dir.join("libs");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("Pokemon_DPP.sf2"),
            studio_synths::sf2::tests_support::multi_preset_sf2(),
        )
        .unwrap();
        s.ok(
            "load_multisample",
            json!({ "device": "Lib", "path": "libs/Pokemon_DPP.sf2" }),
        );
        let p = s.ok("list_user_presets", json!({ "kind": "synth.multisampler" }));
        let list = p["presets"].as_array().unwrap();
        let mine = list
            .iter()
            .find(|x| x["name"] == "Pokemon DPP – Flute")
            .unwrap();
        assert_eq!(mine["category"], "Mine", "{mine}");
        assert_eq!(mine["tags"], json!(["mine"]), "{mine}");
        assert!(list.iter().any(|x| x["name"] == "Pokemon DPP – Ocarina"));
        assert!(list.iter().any(|x| x["name"] == "Pokemon DPP – Flute (2)"));

        // A very long file name keeps the stored preset names within the store's 80 characters,
        // shortening the bank part and leaving the SoundFont preset name whole; the bank name
        // itself fits the project link's 200-byte limit.
        let long = format!("{}.sf2", "A_very_long_SoundFont_bank_name_".repeat(7));
        std::fs::write(
            dir.join(&long),
            studio_synths::sf2::tests_support::tiny_sf2(),
        )
        .unwrap();
        s.ok(
            "load_multisample",
            json!({ "device": "Lib", "path": format!("libs/{long}") }),
        );
        let p = s.ok("list_user_presets", json!({ "kind": "synth.multisampler" }));
        let test = p["presets"]
            .as_array()
            .unwrap()
            .iter()
            .find(|x| x["name"].as_str().unwrap().ends_with(" – Test"))
            .unwrap();
        let name = test["name"].as_str().unwrap();
        assert!(name.chars().count() <= 80, "{name}");
        let banks = s.ok("list_soundbanks", json!({}));
        let long_entry = banks["soundbanks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|b| {
                b["name"]
                    .as_str()
                    .is_some_and(|n| n.starts_with("A very long"))
            })
            .unwrap();
        assert!(
            long_entry["name"].as_str().unwrap().len() <= 200,
            "{long_entry}"
        );
        assert_eq!(long_entry["state"], "downloaded", "{long_entry}");
    }

    #[test]
    fn a_soundfont_is_copied_once_and_its_presets_are_registered() {
        let mut s = studio();
        let dir = s.data_dir.join("libs");
        std::fs::create_dir_all(&dir).unwrap();
        let source = dir.join("Pokemon_DPP.sf2");
        let bytes = studio_synths::sf2::tests_support::multi_preset_sf2();
        std::fs::write(&source, &bytes).unwrap();

        let v = s.ok(
            "load_multisample",
            json!({ "device": "Lib", "path": "libs/Pokemon_DPP.sf2" }),
        );
        assert_eq!(v["format"], "sf2");
        assert_eq!(v["zones"], 1);
        assert_eq!(v["reused"], false);
        assert_eq!(v["soundbank"]["id"], "pokemon-dpp");
        let reference = "soundbank:pokemon-dpp/Pokemon_DPP.sf2";
        assert_eq!(v["path"], reference);
        let d = data(&s);
        assert_eq!(d["sf2"], reference);
        assert_eq!(
            d["sf2_preset"], "0:0",
            "the default preset selector is stored: {d:?}"
        );
        // The original stays; the copy is in the library with the content's hash.
        assert_eq!(std::fs::read(&source).unwrap(), bytes);
        let lib = Library::open(&s.data_dir);
        let entry = lib.get("pokemon-dpp").unwrap();
        assert_eq!(entry.name, "Pokemon DPP");
        assert_eq!(entry.format, studio_soundbank::Format::Sf2);
        let copy = lib.main_path(&entry).unwrap();
        assert!(copy.starts_with(s.data_dir.join("soundbanks").join("banks")));
        assert_eq!(std::fs::read(&copy).unwrap(), bytes);
        assert_eq!(
            entry.sha256,
            studio_soundbank::library::sha256_file(&source).unwrap()
        );
        assert_eq!(entry.size_bytes, bytes.len() as u64);

        // Every preset is listed as a synth.multisampler user preset named `<Bank> – <Preset>`.
        let p = s.ok("list_user_presets", json!({ "kind": "synth.multisampler" }));
        let names: Vec<&str> = p["presets"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|x| x["name"].as_str())
            .collect();
        for want in [
            "Pokemon DPP – Ocarina",
            "Pokemon DPP – Flute",
            "Pokemon DPP – Piano (0:0)",
            "Pokemon DPP – Piano (1:0)",
        ] {
            assert!(names.contains(&want), "missing {want:?} in {names:?}");
        }
        for x in p["presets"].as_array().unwrap() {
            assert_eq!(x["kind"], "synth.multisampler");
            assert!(x["tags"]
                .as_array()
                .unwrap()
                .iter()
                .any(|t| t == "soundfont"));
        }

        // The SoundFont preset list and the bank tools see the library copy.
        let list = s.ok(
            "list_soundfont_presets",
            json!({ "path": "soundbank:pokemon-dpp/Pokemon_DPP.sf2" }),
        );
        assert_eq!(list["presets"].as_array().unwrap().len(), 4, "{list}");
        assert_eq!(list["presets"][1]["name"], "Ocarina");
        let banks = s.ok("list_soundbanks", json!({}));
        let bank = banks["soundbanks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|b| b["id"] == "pokemon-dpp")
            .unwrap();
        assert_eq!(bank["name"], "Pokemon DPP");
        assert_eq!(bank["format"], "sf2");
        assert_eq!(bank["state"], "downloaded");
        assert_eq!(bank["linked_path"], serde_json::Value::Null);
        assert_eq!(bank["downloadable"], false);
        assert_eq!(
            s.ok("soundbank_programs", json!({ "id": "pokemon-dpp" }))["programs"],
            json!(["Piano", "Ocarina", "Flute", "Piano"])
        );

        // Loading a preset by name picks Ocarina's bank:program.
        let v = s.ok(
            "load_multisample",
            json!({ "device": "Lib", "path": reference, "preset": "Ocarina" }),
        );
        assert_eq!(v["preset"]["bank"], 0);
        assert_eq!(v["preset"]["program"], 1);
        assert_eq!(data(&s)["sf2_preset"], "Ocarina");
        let zones = s.ok("list_zones", json!({ "device": "Lib" }));
        assert_eq!(zones["soundfont"]["preset"], "Ocarina");

        // A relative path under the data dir and a ~/... path both load; the same content
        // anywhere reuses the entry and its presets.
        let again = s.data_dir.join("libs").join("Copied_DPP.sf2");
        std::fs::write(&again, &bytes).unwrap();
        let v = s.ok(
            "load_multisample",
            json!({ "device": "Lib", "path": "libs/Copied_DPP.sf2" }),
        );
        assert_eq!(v["reused"], true, "{v}");
        assert_eq!(v["path"], reference);
        assert_eq!(v["soundbank"]["id"], "pokemon-dpp");
        let p2 = s.ok("list_user_presets", json!({ "kind": "synth.multisampler" }));
        assert_eq!(
            p2["presets"].as_array().unwrap().len(),
            names.len(),
            "no duplicate presets"
        );
        let home = std::env::var_os("HOME").unwrap();
        let home = std::path::PathBuf::from(home);
        let file_name = format!(".nervess-sf2-test-{}.sf2", std::process::id());
        let in_home = home.join(&file_name);
        std::fs::write(&in_home, &bytes).unwrap();
        let v = s.ok(
            "load_multisample",
            json!({ "device": "Lib", "path": format!("~/{file_name}") }),
        );
        std::fs::remove_file(&in_home).ok();
        assert_eq!(v["soundbank"]["id"], "pokemon-dpp", "{v}");
        assert_eq!(v["reused"], true, "{v}");

        // A different file with the same name gets its own entry and its own preset names.
        let other = s.data_dir.join("libs2").join("Pokemon_DPP.sf2");
        std::fs::create_dir_all(other.parent().unwrap()).unwrap();
        let mut different = studio_synths::sf2::tests_support::tiny_sf2();
        different[200] ^= 0x01;
        std::fs::write(&other, &different).unwrap();
        let v = s.ok(
            "load_multisample",
            json!({ "device": "Lib", "path": other.to_string_lossy() }),
        );
        assert_eq!(v["soundbank"]["id"], "pokemon-dpp-2", "{v}");
        assert_eq!(v["path"], "soundbank:pokemon-dpp-2/Pokemon_DPP.sf2");
        let p3 = s.ok("list_user_presets", json!({ "kind": "synth.multisampler" }));
        let names3: Vec<&str> = p3["presets"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|x| x["name"].as_str())
            .collect();
        assert!(names3.contains(&"Pokemon DPP 2 – Test"), "{names3:?}");
        assert!(names3.contains(&"Pokemon DPP – Ocarina"), "{names3:?}");
        let mut sorted = names3.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted.len(), names3.len(), "no two presets share a name");

        // The first entry still resolves and its presets still load.
        s.ok(
            "load_multisample",
            json!({ "device": "Lib", "path": reference, "preset": "0:1" }),
        );
        assert_eq!(data(&s)["sf2"], reference);

        // The library tools work on the imported entry: assign_soundbank loads it in one step.
        s.ok(
            "create_track",
            json!({ "name": "Keys", "instrument": "synth.basic" }),
        );
        s.ok(
            "assign_soundbank",
            json!({ "track": "Keys", "id": "pokemon-dpp", "preset": "Ocarina" }),
        );
        let p = s.project();
        let keys = p.tracks.iter().find(|t| t.name == "Keys").unwrap();
        let kd = keys.instrument.as_ref().unwrap();
        assert_eq!(kd.kind, "synth.multisampler");
        assert_eq!(kd.data.get("sf2").map(String::as_str), Some(reference));
        assert_eq!(
            kd.data.get("sf2_preset").map(String::as_str),
            Some("Ocarina")
        );
        let z = s.ok("list_zones", json!({ "device": "Keys" }));
        assert_eq!(z["soundfont"]["preset"], "Ocarina");
        s.ok("undo", json!({}));
        let p = s.project();
        let keys = p.tracks.iter().find(|t| t.name == "Keys").unwrap();
        assert_eq!(keys.instrument.as_ref().unwrap().kind, "synth.basic");
    }

    #[test]
    fn imported_presets_load_play_and_undo_after_the_original_is_deleted() {
        let _guard = crate::testing::SOUNDBANK_RESOLVER
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let mut s = Studio::new();
        Library::open(&s.data_dir).install_resolver();
        s.ok(
            "create_track",
            json!({ "name": "Lib", "instrument": "synth.multisampler", "notes": "C4 E4 G4" }),
        );
        let dir = s.data_dir.join("libs");
        std::fs::create_dir_all(&dir).unwrap();
        let source = dir.join("Pokemon_DPP.sf2");
        std::fs::write(
            &source,
            studio_synths::sf2::tests_support::multi_preset_sf2(),
        )
        .unwrap();
        s.ok(
            "load_multisample",
            json!({ "device": "Lib", "path": "libs/Pokemon_DPP.sf2" }),
        );
        // Delete the original: the project still plays from the library copy.
        std::fs::remove_file(&source).unwrap();
        let r = s.ok("render_track", json!({ "track": "Lib", "seconds": 1.0 }));
        assert_eq!(r["silent"], false, "{r}");

        // A new project sees the presets; applying one links the bank and loads it in one step.
        s.ok("new_project", json!({}));
        s.ok(
            "create_track",
            json!({ "name": "Fresco", "instrument": "synth.multisampler", "notes": "C4 E4 G4" }),
        );
        let p = s.ok("list_user_presets", json!({ "kind": "synth.multisampler" }));
        assert!(p["presets"]
            .as_array()
            .unwrap()
            .iter()
            .any(|x| x["name"] == "Pokemon DPP – Ocarina"));
        let before = s.project().clone();
        s.ok(
            "apply_user_preset",
            json!({ "device": "Fresco", "preset": "Pokemon DPP – Ocarina" }),
        );
        let p = s.project();
        let d = p.tracks[0].instrument.as_ref().unwrap();
        assert_eq!(
            d.data.get("sf2").map(String::as_str),
            Some("soundbank:pokemon-dpp/Pokemon_DPP.sf2")
        );
        assert_eq!(d.data.get("sf2_preset").map(String::as_str), Some("0:1"));
        assert!(!d.data.contains_key("sfz") && !d.data.contains_key("folder"));
        assert_eq!(p.soundbanks.len(), 1);
        assert_eq!(p.soundbanks[0].id, "pokemon-dpp");
        let st = s.ok("soundbank_status", json!({ "verify": true }));
        assert_eq!(st["problems"], 0, "{st}");
        assert!(s.ok("soundbank_credits", json!({}))["credits"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["name"] == "Pokemon DPP"));
        // Ocarina renders non-silent and audibly different from Flute (12 dB down).
        let ocarina = s.ok("render_track", json!({ "track": "Fresco", "seconds": 1.0 }));
        assert_eq!(ocarina["silent"], false, "{ocarina}");
        // One undo takes back the preset and the project link.
        s.ok("undo", json!({}));
        let after = s.project();
        assert!(after.soundbanks.is_empty(), "{:?}", after.soundbanks);
        let d = after.tracks[0].instrument.as_ref().unwrap();
        assert!(d.data.is_empty(), "{:?}", d.data);
        assert_eq!(after.tracks.len(), before.tracks.len());
        // A second preset of the same SoundFont has its own sound.
        s.ok(
            "apply_user_preset",
            json!({ "device": "Fresco", "preset": "Pokemon DPP – Flute" }),
        );
        let flute = s.ok("render_track", json!({ "track": "Fresco", "seconds": 1.0 }));
        assert_eq!(flute["silent"], false, "{flute}");
        assert!(
            flute["rms_db"].as_f64().unwrap() + 3.0 < ocarina["rms_db"].as_f64().unwrap(),
            "Flute is quieter than Ocarina: {} vs {}",
            flute["rms_db"],
            ocarina["rms_db"]
        );
        let z = s.ok("list_zones", json!({ "device": "Fresco" }));
        assert_eq!(z["soundfont"]["preset"], "Flute");

        // Both presets named Piano load their own zones; Piano (1:0) is 6 dB down from (0:0).
        s.ok(
            "apply_user_preset",
            json!({ "device": "Fresco", "preset": "Pokemon DPP – Piano (0:0)" }),
        );
        let piano0 = s.ok("render_track", json!({ "track": "Fresco", "seconds": 1.0 }));
        assert_eq!(piano0["silent"], false, "{piano0}");
        let z0 = s.ok("list_zones", json!({ "device": "Fresco" }));
        assert_eq!(z0["soundfont"]["preset"], "Piano", "{z0}");
        assert_eq!(z0["soundfont"]["zones"], 1, "{z0}");
        assert_eq!(z0["errors"], json!([]), "{z0}");
        s.ok(
            "apply_user_preset",
            json!({ "device": "Fresco", "preset": "Pokemon DPP – Piano (1:0)" }),
        );
        let z1 = s.ok("list_zones", json!({ "device": "Fresco" }));
        assert_eq!(z1["soundfont"]["preset"], "Piano", "{z1}");
        assert_eq!(z1["soundfont"]["zones"], 1, "{z1}");
        assert_eq!(z1["errors"], json!([]), "{z1}");
        let piano1 = s.ok("render_track", json!({ "track": "Fresco", "seconds": 1.0 }));
        assert_eq!(piano1["silent"], false, "{piano1}");
        assert!(
            piano1["rms_db"].as_f64().unwrap() + 3.0 < piano0["rms_db"].as_f64().unwrap(),
            "Piano (1:0) is attenuated relative to Piano (0:0): {} vs {}",
            piano1["rms_db"],
            piano0["rms_db"]
        );
    }

    #[test]
    fn removing_a_bank_drops_its_presets_and_a_new_same_name_import_does_not_revive_them() {
        let mut s = studio();
        let dir = s.data_dir.join("libs");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("Pokemon_DPP.sf2"),
            studio_synths::sf2::tests_support::multi_preset_sf2(),
        )
        .unwrap();
        let v = s.ok(
            "load_multisample",
            json!({ "device": "Lib", "path": "libs/Pokemon_DPP.sf2" }),
        );
        assert_eq!(v["soundbank"]["id"], "pokemon-dpp");
        let p = s.ok("list_user_presets", json!({ "kind": "synth.multisampler" }));
        assert_eq!(p["presets"].as_array().unwrap().len(), 4, "{p}");

        let removed = s.ok("remove_soundbank", json!({ "id": "pokemon-dpp" }));
        assert_eq!(removed["removed"], "pokemon-dpp");
        assert_eq!(removed["presets_removed"], 4, "{removed}");
        let p = s.ok("list_user_presets", json!({ "kind": "synth.multisampler" }));
        assert!(p["presets"].as_array().unwrap().is_empty(), "{p}");
        assert!(!s
            .data_dir
            .join("soundbanks")
            .join("banks")
            .join("pokemon-dpp")
            .exists());

        // A different SoundFont under the same file name reuses the id; only its own preset
        // is listed, the old Ocarina/Flute/Piano presets stay gone, and the project link and
        // status are for the new copy.
        let other = s.data_dir.join("libs2");
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(
            other.join("Pokemon_DPP.sf2"),
            studio_synths::sf2::tests_support::tiny_sf2(),
        )
        .unwrap();
        let v = s.ok(
            "load_multisample",
            json!({ "device": "Lib", "path": other.join("Pokemon_DPP.sf2").to_string_lossy() }),
        );
        assert_eq!(v["soundbank"]["id"], "pokemon-dpp", "{v}");
        assert_eq!(v["presets_added"], 1, "{v}");
        let p = s.ok("list_user_presets", json!({ "kind": "synth.multisampler" }));
        let names: Vec<&str> = p["presets"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|x| x["name"].as_str())
            .collect();
        assert_eq!(names, ["Pokemon DPP – Test"], "{names:?}");
        assert!(s
            .call(
                "apply_user_preset",
                json!({ "device": "Lib", "preset": "Pokemon DPP – Ocarina" })
            )
            .unwrap_err()
            .contains("Pokemon DPP"));
        let z = s.ok("list_zones", json!({ "device": "Lib" }));
        assert_eq!(z["errors"], json!([]), "{z}");
        assert_eq!(z["soundfont"]["preset"], "Test", "{z}");
        let st = s.ok("soundbank_status", json!({ "verify": true }));
        assert_eq!(st["problems"], 0, "{st}");
        let project = s.project();
        let link = project
            .soundbanks
            .iter()
            .find(|l| l.id == "pokemon-dpp")
            .unwrap();
        assert_eq!(
            link.sha256,
            studio_soundbank::library::sha256_file(&other.join("Pokemon_DPP.sf2")).unwrap()
        );
    }

    #[test]
    fn reloading_a_soundfont_keeps_the_presets_the_user_saved_from_it() {
        let mut s = studio();
        let dir = s.data_dir.join("libs");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("Pokemon_DPP.sf2"),
            studio_synths::sf2::tests_support::multi_preset_sf2(),
        )
        .unwrap();
        s.ok(
            "load_multisample",
            json!({ "device": "Lib", "path": "libs/Pokemon_DPP.sf2", "preset": "Ocarina" }),
        );
        assert_eq!(data(&s)["sf2_preset"], "Ocarina");
        let reference = data(&s)["sf2"].clone();
        // The user keeps the loaded SoundFont preset as their own, with its selector as a name.
        s.ok(
            "save_preset",
            json!({ "device": "Lib", "name": "_My Ocarina", "tags": ["mine"], "category": "Mine" }),
        );

        // Loading the same file again reuses the entry and its presets; the user's stays.
        let again = s.ok(
            "load_multisample",
            json!({ "device": "Lib", "path": "libs/Pokemon_DPP.sf2", "preset": "Ocarina" }),
        );
        assert_eq!(again["reused"], true, "{again}");
        let listed = s.ok("list_user_presets", json!({ "kind": "synth.multisampler" }));
        let list = listed["presets"].as_array().unwrap();
        for want in [
            "Pokemon DPP – Ocarina",
            "Pokemon DPP – Flute",
            "Pokemon DPP – Piano (0:0)",
            "Pokemon DPP – Piano (1:0)",
            "_My Ocarina",
        ] {
            assert!(
                list.iter().any(|p| p["name"] == want),
                "missing {want:?} in {listed}"
            );
        }
        let mine = list.iter().find(|p| p["name"] == "_My Ocarina").unwrap();
        assert_eq!(mine["tags"], json!(["mine"]), "{mine}");

        // An index selector the user saved survives the same round.
        s.ok(
            "load_multisample",
            json!({ "device": "Lib", "path": "libs/Pokemon_DPP.sf2", "preset": "1" }),
        );
        assert_eq!(data(&s)["sf2_preset"], "1");
        s.ok(
            "save_preset",
            json!({ "device": "Lib", "name": "_My Index", "tags": ["mine"], "category": "Mine" }),
        );
        s.ok(
            "load_multisample",
            json!({ "device": "Lib", "path": "libs/Pokemon_DPP.sf2" }),
        );
        let listed = s.ok("list_user_presets", json!({ "kind": "synth.multisampler" }));
        assert!(
            listed["presets"]
                .as_array()
                .unwrap()
                .iter()
                .any(|p| p["name"] == "_My Index"),
            "{listed}"
        );

        // Different content under the same library id: the presets the old content registered are
        // dropped, the user's own are not.
        let copy = s
            .data_dir
            .join("soundbanks")
            .join("banks")
            .join("pokemon-dpp")
            .join("Pokemon_DPP.sf2");
        std::fs::write(&copy, studio_synths::sf2::tests_support::tiny_sf2()).unwrap();
        let v = s.ok(
            "load_multisample",
            json!({ "device": "Lib", "path": reference }),
        );
        assert_eq!(v["soundbank"]["id"], "pokemon-dpp", "{v}");
        let listed = s.ok("list_user_presets", json!({ "kind": "synth.multisampler" }));
        let names: Vec<&str> = listed["presets"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|p| p["name"].as_str())
            .collect();
        assert!(
            names.contains(&"Pokemon DPP – Test"),
            "the new content's preset is registered: {names:?}"
        );
        assert!(
            !names.contains(&"Pokemon DPP – Ocarina"),
            "the old content's imported preset is dropped: {names:?}"
        );
        assert!(
            names.contains(&"_My Ocarina") && names.contains(&"_My Index"),
            "the user's own presets stay: {names:?}"
        );
    }

    #[test]
    fn removing_a_bank_keeps_the_preset_the_user_saved_from_it() {
        let mut s = studio();
        let dir = s.data_dir.join("libs");
        std::fs::create_dir_all(&dir).unwrap();
        let bytes = studio_synths::sf2::tests_support::multi_preset_sf2();
        std::fs::write(dir.join("Pokemon_DPP.sf2"), &bytes).unwrap();
        s.ok(
            "load_multisample",
            json!({ "device": "Lib", "path": "libs/Pokemon_DPP.sf2", "preset": "0:0" }),
        );
        s.ok(
            "save_preset",
            json!({ "device": "Lib", "name": "My Chosen", "tags": ["mine"], "category": "Mine" }),
        );

        let removed = s.ok("remove_soundbank", json!({ "id": "pokemon-dpp" }));
        assert_eq!(
            removed["presets_removed"], 4,
            "only the four imported presets go: {removed}"
        );
        let kept: Vec<String> = studio_files::presets::PresetStore::new(&s.data_dir)
            .list_devices(None)
            .into_iter()
            .map(|p| p.name)
            .collect();
        assert_eq!(
            kept,
            ["My Chosen"],
            "the imported presets are gone and the user's stays: {kept:?}"
        );

        // Re-importing the same SoundFont under the same file name brings the bank back; the
        // user's preset is listed again and still applies.
        std::fs::write(dir.join("Pokemon_DPP.sf2"), &bytes).unwrap();
        let v = s.ok(
            "load_multisample",
            json!({ "device": "Lib", "path": "libs/Pokemon_DPP.sf2" }),
        );
        assert_eq!(v["soundbank"]["id"], "pokemon-dpp", "{v}");
        assert_eq!(
            v["presets_added"], 4,
            "the user's preset does not stand in for an imported one: {v}"
        );
        let listed = s.ok("list_user_presets", json!({ "kind": "synth.multisampler" }));
        let names: Vec<&str> = listed["presets"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|p| p["name"].as_str())
            .collect();
        assert!(names.contains(&"My Chosen"), "{listed}");
        assert!(
            names.contains(&"Pokemon DPP – Piano (0:0)"),
            "the imported presets are registered again: {names:?}"
        );
        s.ok(
            "apply_user_preset",
            json!({ "device": "Lib", "preset": "My Chosen" }),
        );
        assert_eq!(data(&s)["sf2_preset"], "0:0");
    }

    #[test]
    fn a_missing_copy_or_invalid_soundfont_is_refused_cleanly() {
        let mut s = studio();
        let dir = s.data_dir.join("libs");
        std::fs::create_dir_all(&dir).unwrap();
        let bad = dir.join("bad.sf2");
        std::fs::write(&bad, b"not a soundfont").unwrap();
        let before = s.project().clone();
        let e = s
            .call(
                "load_multisample",
                json!({ "device": "Lib", "path": "libs/bad.sf2" }),
            )
            .unwrap_err();
        assert_eq!(e, "bad.sf2: not a SoundFont 2 file");
        assert_eq!(Library::open(&s.data_dir).entries().len(), 0);
        assert!(!s.data_dir.join("soundbanks").join("banks").exists());
        assert_eq!(s.project(), &before);

        // A missing path is refused the same way: one file name, one plain reason.
        let missing = dir.join("Gone.sf2");
        let e = s
            .call(
                "load_multisample",
                json!({ "device": "Lib", "path": missing.to_string_lossy() }),
            )
            .unwrap_err();
        assert_eq!(e, "Gone.sf2: no such file");
        assert!(!e.contains(&dir.to_string_lossy().into_owned()), "{e}");
        assert!(!e.contains("os error"), "{e}");

        // A valid import, then a missing copy is refused by listing and apply.
        let source = dir.join("Pokemon_DPP.sf2");
        std::fs::write(
            &source,
            studio_synths::sf2::tests_support::multi_preset_sf2(),
        )
        .unwrap();
        s.ok(
            "load_multisample",
            json!({ "device": "Lib", "path": "libs/Pokemon_DPP.sf2" }),
        );
        let copy = s
            .data_dir
            .join("soundbanks")
            .join("banks")
            .join("pokemon-dpp");
        std::fs::remove_dir_all(&copy).unwrap();
        let e = s
            .call(
                "apply_user_preset",
                json!({ "device": "Lib", "preset": "Pokemon DPP – Ocarina" }),
            )
            .unwrap_err();
        assert!(e.contains("Pokemon DPP"), "{e}");
        let l = s.ok("list_user_presets", json!({ "kind": "synth.multisampler" }));
        assert!(l["presets"].as_array().unwrap().is_empty(), "{l}");
        // Removing the entry deletes its folder and its presets no longer list or apply.
        s.ok("remove_soundbank", json!({ "id": "pokemon-dpp" }));
        s.ok(
            "load_multisample",
            json!({ "device": "Lib", "path": "libs/Pokemon_DPP.sf2" }),
        );
        assert!(s
            .data_dir
            .join("soundbanks")
            .join("banks")
            .join("pokemon-dpp")
            .exists());
        s.ok("remove_soundbank", json!({ "id": "pokemon-dpp" }));
        assert!(!s
            .data_dir
            .join("soundbanks")
            .join("banks")
            .join("pokemon-dpp")
            .exists());
        let l = s.ok("list_user_presets", json!({ "kind": "synth.multisampler" }));
        assert!(l["presets"].as_array().unwrap().is_empty(), "{l}");
        let e = s
            .call(
                "apply_user_preset",
                json!({ "device": "Lib", "preset": "Pokemon DPP – Ocarina" }),
            )
            .unwrap_err();
        assert!(
            e.contains("pokemon-dpp") || e.contains("Pokemon DPP"),
            "{e}"
        );
    }

    #[test]
    fn a_soundbank_reference_resolves_only_through_the_call_data_dir_library() {
        let _guard = crate::testing::SOUNDBANK_RESOLVER
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let a = Studio::new();
        std::fs::create_dir_all(&a.data_dir).unwrap();
        let file = a.data_dir.join("shared.sf2");
        std::fs::write(&file, studio_synths::sf2::tests_support::tiny_sf2()).unwrap();
        let lib_a = Library::open(&a.data_dir);
        let entry = lib_a
            .add_link(
                &file,
                studio_soundbank::LinkRequest {
                    name: Some("Shared".into()),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(entry.id, "shared");
        lib_a.install_resolver();
        assert!(
            studio_synths::bankref::resolve("soundbank:shared/shared.sf2")
                .contains(&a.data_dir.to_string_lossy().into_owned())
        );

        let mut s = studio();
        let device = s.project().tracks[0].instrument.as_ref().unwrap().id;
        s.session
            .execute(
                &studio_core::Actor::human(),
                studio_core::Source::Mcp,
                studio_core::Command::SetDeviceData {
                    device,
                    key: "sf2".into(),
                    value: "soundbank:shared/shared.sf2".into(),
                },
            )
            .unwrap();
        assert!(Library::open(&s.data_dir)
            .data_path("soundbank:shared/shared.sf2")
            .is_none());
        let l = s.ok("list_zones", json!({ "device": "Lib" }));
        assert_eq!(l["soundfont"], serde_json::Value::Null, "{l}");
        let errors: Vec<&str> = l["errors"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(serde_json::Value::as_str)
            .collect();
        assert!(
            errors.iter().any(|e| e.starts_with("sf2:")),
            "the missing local bank is reported: {errors:?}"
        );
        assert!(
            !errors
                .iter()
                .any(|e| e.contains(&a.data_dir.to_string_lossy().into_owned())),
            "another data dir's file is never used: {errors:?}"
        );
    }

    #[test]
    fn a_missing_soundbank_reference_is_a_clean_error_when_listing_presets() {
        let mut s = studio();
        let err = s
            .call(
                "list_soundfont_presets",
                json!({ "path": "soundbank:nope/frh.sf2" }),
            )
            .unwrap_err();
        assert!(err.contains("nope"), "{err}");
        assert!(err.contains("missing from the library"), "{err}");
        assert!(!err.contains("os error"), "{err}");
        assert!(!err.contains("No such file"), "{err}");

        // A known entry whose copy is gone errors the same way, never with a made-up path.
        let dir = s.data_dir.join("libs");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("Tiny.sf2"),
            studio_synths::sf2::tests_support::tiny_sf2(),
        )
        .unwrap();
        s.ok(
            "load_multisample",
            json!({ "device": "Lib", "path": "libs/Tiny.sf2" }),
        );
        std::fs::remove_dir_all(s.data_dir.join("soundbanks").join("banks").join("tiny")).unwrap();
        let err = s
            .call(
                "list_soundfont_presets",
                json!({ "path": "soundbank:tiny/Tiny.sf2" }),
            )
            .unwrap_err();
        assert!(err.contains("tiny"), "{err}");
        assert!(err.contains("missing from the library"), "{err}");
        assert!(!err.contains("os error"), "{err}");
        assert!(!err.contains("No such file"), "{err}");
    }

    #[test]
    fn a_bad_preset_selector_leaves_the_library_unchanged() {
        let mut s = studio();
        let dir = s.data_dir.join("libs");
        std::fs::create_dir_all(&dir).unwrap();
        let source = dir.join("Good.sf2");
        std::fs::write(
            &source,
            studio_synths::sf2::tests_support::multi_preset_sf2(),
        )
        .unwrap();
        let before = s.project().clone();
        let err = s
            .call(
                "load_multisample",
                json!({ "device": "Lib", "path": "libs/Good.sf2", "preset": "NoSuchPreset-ZZZ" }),
            )
            .unwrap_err();
        assert!(err.contains("NoSuchPreset-ZZZ"), "{err}");
        assert!(Library::open(&s.data_dir).entries().is_empty());
        assert!(!s.data_dir.join("soundbanks").join("banks").exists());
        let l = s.ok("list_user_presets", json!({ "kind": "synth.multisampler" }));
        assert!(l["presets"].as_array().unwrap().is_empty(), "{l}");
        assert_eq!(s.project(), &before);
    }

    #[test]
    fn an_sfz_with_its_wav_beside_it_plays() {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Lib", "instrument": "synth.multisampler", "notes": "C4 E4 G4" }),
        );
        let dir = s.data_dir.join("drop");
        std::fs::create_dir_all(&dir).unwrap();
        let rate = 48_000u32;
        let n = rate / 5;
        let mut wav = b"RIFF".to_vec();
        wav.extend((36 + n * 2).to_le_bytes());
        wav.extend(b"WAVEfmt ");
        wav.extend(16u32.to_le_bytes());
        wav.extend(1u16.to_le_bytes());
        wav.extend(1u16.to_le_bytes());
        wav.extend(rate.to_le_bytes());
        wav.extend((rate * 2).to_le_bytes());
        wav.extend(2u16.to_le_bytes());
        wav.extend(16u16.to_le_bytes());
        wav.extend(b"data");
        wav.extend((n * 2).to_le_bytes());
        for i in 0..n {
            let x = (i as f32 * 0.05).sin() * 0.5;
            wav.extend(((x * 32767.0) as i16).to_le_bytes());
        }
        std::fs::write(dir.join("kick.wav"), wav).unwrap();
        std::fs::write(
            dir.join("kit.sfz"),
            "<region> sample=kick.wav lokey=0 hikey=127 pitch_keycenter=60\n",
        )
        .unwrap();
        let v = s.ok(
            "load_multisample",
            json!({ "device": "Lib", "path": "drop/kit.sfz" }),
        );
        assert_eq!(v["missing_samples"], json!([]), "{v}");
        let r = s.ok("render_track", json!({ "track": "Lib", "seconds": 1.0 }));
        assert_eq!(r["silent"], false, "{r}");
    }
}
