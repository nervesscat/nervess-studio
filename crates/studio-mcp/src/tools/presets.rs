//! The user's own sounds: device presets, chain presets (a track's instrument and effects) and
//! project templates, saved under the data dir so they outlive any one project, plus favourites.
//! Saving, renaming and deleting touch files only; applying one goes through commands, so it is
//! one undo step like any other edit.

use crate::plan::{self, reply};
use crate::tools::soundbanks::library;
use crate::{args, catalog, resolve, Ctx, Tool};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use studio_core::Source;
use studio_files::presets::{self as store, FavKey, PresetStore, UserPreset};

const DEVICE_DOC: &str = "Device id, or a path: \"Bass\" (track Bass's instrument), \"Bass/Reverb\" or \"Bass/2\" (an effect on Bass)";
const TAGS_DOC: &str = "Words to find it by later: sound (\"warm\", \"bright\", \"gritty\"), role (\"bass\", \"pad\", \"lead\"), genre or era (\"house\", \"80s\")";
const OF_DOC: &str = "What it is: \"device\" (a device preset, the default; needs `kind`), \"chain\" or \"template\"";

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "list_user_presets",
            description: "The device presets the human (or you) saved, with tags, category and whether they are favourites, newest sounds included; these are often the sounds the human likes best, so look here before the factory presets. Filter by `kind` or `device` (a device in the project), `tag`, `query` (words in name, tags or category) or `favourites_only` (which also lists favourite factory presets). Each kind also says how many factory presets it has (list_presets shows those).",
            input_schema: || json!({ "type": "object", "properties": {
                "kind": { "type": "string", "description": "Device kind, e.g. synth.fm4" },
                "device": { "type": ["integer", "string"], "description": DEVICE_DOC },
                "tag": { "type": "string" },
                "query": { "type": "string" },
                "favourites_only": { "type": "boolean" },
            } }),
            call: list_user_presets,
        },
        Tool {
            name: "save_preset",
            description: "Save a device's current parameters and data as a user preset of its kind, so the sound can be reused in any project (apply_user_preset). Tag it well: tags are how you and the human find it again. A preset of that kind with the same name is refused unless `overwrite`.",
            input_schema: || json!({ "type": "object", "properties": {
                "device": { "type": ["integer", "string"], "description": DEVICE_DOC },
                "name": { "type": "string" },
                "tags": { "type": "array", "items": { "type": "string" }, "description": TAGS_DOC },
                "category": { "type": "string", "description": "\"Bass\", \"Pad\", \"Lead\", \"Keys\", \"Drums\", \"FX\"..." },
                "overwrite": { "type": "boolean" },
            }, "required": ["device", "name"] }),
            call: save_preset,
        },
        Tool {
            name: "apply_user_preset",
            description: "Load a user preset (list_user_presets; a unique part of the name works) into a device of the same kind. Every parameter is reset to its default first, then the preset's values and data applied. One undoable step.",
            input_schema: || json!({ "type": "object", "properties": {
                "device": { "type": ["integer", "string"], "description": DEVICE_DOC },
                "preset": { "type": "string" },
            }, "required": ["device", "preset"] }),
            call: apply_user_preset,
        },
        Tool {
            name: "rename_preset",
            description: "Rename a saved user preset (a device preset of `kind`, or a chain or template with `of`). Favourites follow it. Factory presets and built-in templates cannot be renamed.",
            input_schema: || json!({ "type": "object", "properties": {
                "kind": { "type": "string" },
                "name": { "type": "string" },
                "to": { "type": "string" },
                "of": { "type": "string", "enum": ["device", "chain", "template"], "description": OF_DOC },
            }, "required": ["name", "to"] }),
            call: rename_preset,
        },
        Tool {
            name: "delete_preset",
            description: "Delete a saved user preset (a device preset of `kind`, or a chain or template with `of`). This removes the file and cannot be undone; ask the human first unless they asked for it.",
            input_schema: || json!({ "type": "object", "properties": {
                "kind": { "type": "string" },
                "name": { "type": "string" },
                "of": { "type": "string", "enum": ["device", "chain", "template"], "description": OF_DOC },
            }, "required": ["name"] }),
            call: delete_preset,
        },
        Tool {
            name: "favourite_preset",
            description: "Mark (`on: true`) or unmark a favourite: a device preset of `kind`, factory or user, or a chain or template with `of`. Favourites are a strong sign of the human's taste.",
            input_schema: || json!({ "type": "object", "properties": {
                "kind": { "type": "string" },
                "name": { "type": "string" },
                "on": { "type": "boolean" },
                "of": { "type": "string", "enum": ["device", "chain", "template"], "description": OF_DOC },
            }, "required": ["name", "on"] }),
            call: favourite_preset,
        },
        Tool {
            name: "list_chain_presets",
            description: "Saved chain presets: a whole track sound (instrument plus effect chain) with tags and the devices in it. Filter by `tag` or `query` (words in name, tags, category or device kinds).",
            input_schema: || json!({ "type": "object", "properties": {
                "tag": { "type": "string" },
                "query": { "type": "string" },
            } }),
            call: list_chain_presets,
        },
        Tool {
            name: "save_chain_preset",
            description: "Save a track's instrument and effects (not its volume, pan or clips) as a chain preset, to rebuild the whole sound on another track or project. Refused if the name exists unless `overwrite`.",
            input_schema: || json!({ "type": "object", "properties": {
                "track": { "type": ["integer", "string"], "description": "Track id or name" },
                "name": { "type": "string" },
                "tags": { "type": "array", "items": { "type": "string" }, "description": TAGS_DOC },
                "category": { "type": "string" },
                "overwrite": { "type": "boolean" },
            }, "required": ["track", "name"] }),
            call: save_chain_preset,
        },
        Tool {
            name: "apply_chain_preset",
            description: "Put a chain preset on a track: its effects replace the track's effects and, on an instrument track, its instrument replaces the instrument. One undoable step; returns the new device ids.",
            input_schema: || json!({ "type": "object", "properties": {
                "track": { "type": ["integer", "string"], "description": "Track id or name" },
                "chain": { "type": "string" },
            }, "required": ["track", "chain"] }),
            call: apply_chain_preset,
        },
        Tool {
            name: "list_templates",
            description: "Project templates to start a song from: the built-in genre starters (tracks, instruments, effects and tempo set up for House, Hip Hop, ...) and the human's own. Filter by `genre`.",
            input_schema: || json!({ "type": "object", "properties": {
                "genre": { "type": "string" },
            } }),
            call: list_templates,
        },
        Tool {
            name: "save_template",
            description: "Save the open project (tracks, devices, mixer, tempo, markers; clips only with `keep_clips`) as a template to start new projects from. Built-in names are taken; an existing name is refused unless `overwrite`.",
            input_schema: || json!({ "type": "object", "properties": {
                "name": { "type": "string" },
                "genre": { "type": "string" },
                "description": { "type": "string" },
                "tags": { "type": "array", "items": { "type": "string" }, "description": TAGS_DOC },
                "keep_clips": { "type": "boolean" },
                "overwrite": { "type": "boolean" },
            }, "required": ["name"] }),
            call: save_template,
        },
        Tool {
            name: "new_from_template",
            description: "Start a new project from a template (list_templates). This REPLACES the open project and clears undo history: save or ask the human first if the open project has work in it.",
            input_schema: || json!({ "type": "object", "properties": {
                "template": { "type": "string" },
            }, "required": ["template"] }),
            call: new_from_template,
        },
    ]
}

fn store(ctx: &Ctx) -> PresetStore {
    PresetStore::new(&ctx.data_dir)
}

/// The store's error without the file path (the agent cannot act on it).
fn err(e: studio_files::Error) -> String {
    match e {
        studio_files::Error::Invalid { reason, .. } => reason,
        e => e.to_string(),
    }
}

fn note(ctx: &mut Ctx, what: &str, detail: Value) {
    let actor = ctx.actor.clone();
    ctx.session.note_event(&actor, Source::Mcp, what, detail);
}

/// A known kind's canonical name ("fm4" → "synth.fm4"); others (plugins) as given.
fn kind_of(k: &str) -> String {
    catalog::resolve_kind(None, k).map_or_else(|_| k.trim().to_string(), |i| i.kind.to_string())
}

fn tags_arg(a: &Value) -> Result<Vec<String>, String> {
    Ok(args::opt::<Vec<String>>(a, "tags")?.unwrap_or_default())
}

fn words(q: Option<&str>) -> Vec<String> {
    q.map(|q| q.split_whitespace().map(str::to_lowercase).collect())
        .unwrap_or_default()
}

/// Every query word appears in `hay` (lower-cased), and `tag` is one of `tags`.
fn matches(hay: &str, tags: &[String], tag: Option<&str>, words: &[String]) -> bool {
    let hay = hay.to_lowercase();
    tag.is_none_or(|t| tags.iter().any(|x| x.eq_ignore_ascii_case(t.trim())))
        && words.iter().all(|w| hay.contains(w.as_str()))
}

/// A name among `names`: exact (any case), else a unique part of one.
fn pick<'a>(
    names: impl Iterator<Item = &'a str>,
    name: &str,
    what: &str,
) -> Result<String, String> {
    let n = name.trim().to_lowercase();
    let names: Vec<&str> = names.collect();
    if let Some(e) = names.iter().find(|x| x.to_lowercase() == n) {
        return Ok(e.to_string());
    }
    let part: Vec<&&str> = names
        .iter()
        .filter(|x| x.to_lowercase().contains(&n))
        .collect();
    match part.as_slice() {
        [one] => Ok(one.to_string()),
        [] => Err(format!(
            "no {what} {name:?}; there are: {}",
            names.join(", ")
        )),
        many => Err(format!(
            "{name:?} matches several {what}s: {}",
            many.iter()
                .map(|s| s.to_string())
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}

fn list_user_presets(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let kind = match (
        args::opt_str(a, "kind")?,
        a.get("device").filter(|v| !v.is_null()),
    ) {
        (Some(k), _) => Some(kind_of(k)),
        (None, Some(d)) => {
            let p = ctx.session.project();
            let id = resolve::device(p, d)?;
            Some(p.device(id).unwrap().kind.clone())
        }
        (None, None) => None,
    };
    let tag = args::opt_str(a, "tag")?;
    let w = words(args::opt_str(a, "query")?);
    let favs_only = args::bool_or(a, "favourites_only", false)?;
    let st = store(ctx);
    let favs = st.favourites();
    let fav = |kind: &str, name: &str| {
        favs.contains(
            &FavKey::Device {
                kind: kind.into(),
                name: name.into(),
            }
            .to_string(),
        )
    };
    let mut kinds = BTreeSet::new();
    let lib = library(ctx);
    let list: Vec<Value> = st
        .list_devices(kind.as_deref())
        .into_iter()
        .filter(|p| !studio_soundbank::data_bank_missing(&lib, &p.data))
        .filter(|p| {
            let hay = format!("{} {} {}", p.name, p.tags.join(" "), p.category);
            matches(&hay, &p.tags, tag, &w) && (!favs_only || fav(&p.kind, &p.name))
        })
        .map(|p| {
            kinds.insert(p.kind.clone());
            json!({
                "name": p.name, "kind": p.kind, "tags": p.tags, "category": p.category,
                "favourite": fav(&p.kind, &p.name), "params": p.params.len(),
            })
        })
        .collect();
    kinds.extend(kind.clone());
    let factory: serde_json::Map<String, Value> = kinds
        .iter()
        .map(|k| (k.clone(), json!(catalog::presets(k).len())))
        .collect();
    let mut out = json!({ "presets": list, "factory_presets": factory });
    if favs_only {
        let factory_favs: Vec<Value> = favs
            .iter()
            .filter_map(|k| match FavKey::parse(k)? {
                FavKey::Device { kind: k, name }
                    if kind.as_ref().is_none_or(|x| *x == k)
                        && catalog::presets(&k).iter().any(|p| p.name == name) =>
                {
                    Some(json!({ "kind": k, "name": name }))
                }
                _ => None,
            })
            .collect();
        out["factory_favourites"] = json!(factory_favs);
    }
    Ok(out)
}

fn save_preset(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let id = resolve::device_arg(p, a, "device")?;
    let d = p.device(id).unwrap();
    let preset = store::preset_of(
        d,
        args::str(a, "name")?,
        &tags_arg(a)?,
        args::opt_str(a, "category")?.unwrap_or(""),
    );
    let overwrite = args::bool_or(a, "overwrite", false)?;
    let saved = store(ctx).save_device(preset, overwrite).map_err(err)?;
    Ok(
        json!({ "saved": saved.name, "kind": saved.kind, "tags": saved.tags, "category": saved.category }),
    )
}

fn find_user(st: &PresetStore, kind: &str, name: &str) -> Result<UserPreset, String> {
    if let Some(p) = st.get_device(kind, name) {
        return Ok(p);
    }
    let all = st.list_devices(Some(kind));
    let n = pick(
        all.iter().map(|p| p.name.as_str()),
        name,
        &format!("{kind} user preset"),
    )?;
    Ok(all.into_iter().find(|p| p.name == n).unwrap())
}

fn apply_user_preset(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let id = resolve::device_arg(p, a, "device")?;
    let d = p.device(id).unwrap().clone();
    let preset = find_user(&store(ctx), &d.kind, args::str(a, "preset")?)?;
    let mut cmds = store::device_commands(&d, &preset)?;
    let lib = library(ctx);
    if let Some(link) = studio_soundbank::preset_bank_command(
        ctx.session.project(),
        &lib,
        &preset.data,
        &preset.name,
    )? {
        cmds.push(link);
    }
    plan::run(ctx, cmds)?;
    note(
        ctx,
        "preset_load",
        json!({ "device": id, "kind": d.kind, "preset": preset.name, "user": true }),
    );
    Ok(reply(ctx, json!({ "device": id, "preset": preset.name })))
}

enum Of {
    Device(String),
    Chain,
    Template,
}

fn of_arg(a: &Value) -> Result<Of, String> {
    match args::opt_str(a, "of")? {
        None | Some("device") => Ok(Of::Device(kind_of(
            args::opt_str(a, "kind")?.ok_or("give `kind` (the device kind the preset is for)")?,
        ))),
        Some("chain") => Ok(Of::Chain),
        Some("template") => Ok(Of::Template),
        Some(o) => Err(format!(
            "`of` is \"device\", \"chain\" or \"template\", got {o:?}"
        )),
    }
}

fn rename_preset(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let (name, to) = (args::str(a, "name")?, args::str(a, "to")?);
    let st = store(ctx);
    let renamed = match of_arg(a)? {
        Of::Device(k) => st.rename_device(&k, name, to).map(|p| p.name),
        Of::Chain => st.rename_chain(name, to).map(|c| c.name),
        Of::Template => st.rename_template(name, to).map(|t| t.name),
    }
    .map_err(err)?;
    Ok(json!({ "renamed": name.trim(), "to": renamed }))
}

fn delete_preset(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let name = args::str(a, "name")?;
    let st = store(ctx);
    match of_arg(a)? {
        Of::Device(k) => st.delete_device(&k, name),
        Of::Chain => st.delete_chain(name),
        Of::Template => st.delete_template(name),
    }
    .map_err(err)?;
    Ok(json!({ "deleted": name.trim() }))
}

fn favourite_preset(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let name = args::str(a, "name")?;
    let on = args::opt_bool(a, "on")?.ok_or("missing argument `on` (true or false)")?;
    let st = store(ctx);
    let key = match of_arg(a)? {
        Of::Device(kind) => {
            let name = match st.get_device(&kind, name) {
                Some(p) => p.name,
                None => catalog::preset(&kind, name)
                    .map(|p| p.name.to_string())
                    .map_err(|_| format!("{kind} has no factory or user preset {name:?}"))?,
            };
            FavKey::Device { kind, name }
        }
        Of::Chain => FavKey::Chain(
            st.get_chain(name)
                .ok_or(format!("no chain preset {name:?}"))?
                .name,
        ),
        Of::Template => FavKey::Template(
            st.get_template(name)
                .ok_or(format!("no template {name:?}"))?
                .name,
        ),
    };
    st.set_favourite(&key, on).map_err(err)?;
    Ok(json!({ "favourite": key.to_string(), "on": on }))
}

fn list_chain_presets(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let tag = args::opt_str(a, "tag")?;
    let w = words(args::opt_str(a, "query")?);
    let st = store(ctx);
    let favs = st.favourites();
    let list: Vec<Value> = st
        .list_chains()
        .into_iter()
        .filter_map(|c| {
            let devices: Vec<&str> = c
                .instrument
                .iter()
                .chain(&c.effects)
                .map(|d| d.kind.as_str())
                .collect();
            let hay = format!(
                "{} {} {} {}",
                c.name,
                c.tags.join(" "),
                c.category,
                devices.join(" ")
            );
            matches(&hay, &c.tags, tag, &w).then(|| {
                json!({
                    "name": c.name, "tags": c.tags, "category": c.category,
                    "instrument": c.instrument.as_ref().map(|d| &d.kind),
                    "effects": c.effects.iter().map(|d| &d.kind).collect::<Vec<_>>(),
                    "favourite": favs.contains(&FavKey::Chain(c.name.clone()).to_string()),
                })
            })
        })
        .collect();
    Ok(json!({ "chains": list }))
}

fn save_chain_preset(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let id = resolve::track_arg(p, a, "track")?;
    let t = p.track(id).unwrap();
    let chain = store::chain_of(
        t,
        args::str(a, "name")?,
        &tags_arg(a)?,
        args::opt_str(a, "category")?.unwrap_or(""),
    );
    let overwrite = args::bool_or(a, "overwrite", false)?;
    let saved = store(ctx).save_chain(chain, overwrite).map_err(err)?;
    Ok(
        json!({ "saved": saved.name, "tags": saved.tags, "devices": saved.effects.len() + saved.instrument.is_some() as usize }),
    )
}

fn apply_chain_preset(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let track = resolve::track_arg(ctx.session.project(), a, "track")?;
    let st = store(ctx);
    let want = args::str(a, "chain")?;
    let chain = match st.get_chain(want) {
        Some(c) => c,
        None => {
            let all = st.list_chains();
            let n = pick(all.iter().map(|c| c.name.as_str()), want, "chain preset")?;
            all.into_iter().find(|c| c.name == n).unwrap()
        }
    };
    let cmds = store::chain_commands(ctx.session.project(), track, &chain)?;
    let outcomes = plan::run(ctx, cmds)?;
    let created: Vec<_> = outcomes
        .iter()
        .flat_map(|o| o.created.iter().copied())
        .collect();
    note(
        ctx,
        "chain_load",
        json!({ "track": track, "chain": chain.name, "user": true }),
    );
    Ok(reply(
        ctx,
        json!({ "track": track, "chain": chain.name, "devices": created }),
    ))
}

fn list_templates(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let genre = args::opt_str(a, "genre")?;
    let st = store(ctx);
    let favs = st.favourites();
    let list: Vec<Value> = st
        .list_templates()
        .into_iter()
        .filter(|t| genre.is_none_or(|g| t.genre.to_lowercase().contains(&g.trim().to_lowercase())))
        .map(|t| {
            json!({
                "name": t.name, "genre": t.genre, "description": t.description, "tags": t.tags,
                "builtin": t.builtin, "tempo_bpm": t.project.tempo_bpm,
                "tracks": t.project.tracks.iter().map(|x| &x.name).collect::<Vec<_>>(),
                "clips": t.project.clips.len(),
                "favourite": favs.contains(&FavKey::Template(t.name.clone()).to_string()),
            })
        })
        .collect();
    Ok(json!({ "templates": list }))
}

fn save_template(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let t = store::template_of(
        ctx.session.project(),
        args::str(a, "name")?,
        args::opt_str(a, "genre")?.unwrap_or(""),
        args::opt_str(a, "description")?.unwrap_or(""),
        &tags_arg(a)?,
        args::bool_or(a, "keep_clips", false)?,
    );
    let overwrite = args::bool_or(a, "overwrite", false)?;
    let saved = store(ctx).save_template(t, overwrite).map_err(err)?;
    Ok(
        json!({ "saved": saved.name, "tracks": saved.project.tracks.len(), "clips": saved.project.clips.len() }),
    )
}

fn new_from_template(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let want = args::str(a, "template")?;
    let st = store(ctx);
    let t = match st.get_template(want) {
        Some(t) => t,
        None => {
            let all = st.list_templates();
            let n = pick(all.iter().map(|t| t.name.as_str()), want, "template")?;
            all.into_iter().find(|t| t.name == n).unwrap()
        }
    };
    let previous = super::files::load(ctx, store::project_from(&t), None)?;
    note(
        ctx,
        "template_new",
        json!({ "template": t.name, "builtin": t.builtin, "genre": t.genre }),
    );
    let p = ctx.session.project();
    let tracks: Vec<Value> = p
        .tracks
        .iter()
        .map(|x| json!({ "id": x.id, "name": x.name, "instrument": x.instrument.as_ref().map(|d| &d.kind) }))
        .collect();
    Ok(reply(
        ctx,
        json!({
            "template": t.name,
            "tempo_bpm": p.tempo_bpm,
            "tracks": tracks,
            "previous_autosave": previous,
        }),
    ))
}

#[cfg(test)]
mod tests {
    use crate::testing::Studio;
    use serde_json::json;

    fn lead() -> Studio {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Lead", "instrument": "synth.basic" }),
        );
        s
    }

    #[test]
    fn save_list_apply_undo() {
        let mut s = lead();
        let d = s.ok("get_device", json!({ "device": "Lead" }));
        let id = d["params"][0]["id"].as_str().unwrap().to_string();
        s.ok(
            "set_params",
            json!({ "device": "Lead", "params": { &id: "100%" } }),
        );
        let want = s.project().tracks[0].instrument.as_ref().unwrap().params[&id];
        let saved = s.ok(
            "save_preset",
            json!({ "device": "Lead", "name": "Big One", "tags": ["Bright", "lead"], "category": "Lead" }),
        );
        assert_eq!(saved["tags"], json!(["bright", "lead"]));
        assert!(s
            .call(
                "save_preset",
                json!({ "device": "Lead", "name": "big one" })
            )
            .is_err());

        let l = s.ok(
            "list_user_presets",
            json!({ "kind": "basic", "tag": "bright" }),
        );
        assert_eq!(l["presets"][0]["name"], "Big One");
        assert!(l["factory_presets"]["synth.basic"].is_number());
        let none = s.ok("list_user_presets", json!({ "query": "zzz" }));
        assert!(none["presets"].as_array().unwrap().is_empty());

        s.ok(
            "set_params",
            json!({ "device": "Lead", "params": { &id: "0%" } }),
        );
        s.ok(
            "apply_user_preset",
            json!({ "device": "Lead", "preset": "big" }),
        );
        let dev = s.project().tracks[0].instrument.as_ref().unwrap();
        assert_eq!(dev.params[&id], want);
        s.ok("undo", json!({}));
        let dev = s.project().tracks[0].instrument.as_ref().unwrap();
        assert_ne!(
            dev.params[&id], want,
            "one undo takes the whole preset back"
        );

        s.ok(
            "rename_preset",
            json!({ "kind": "synth.basic", "name": "Big One", "to": "Huge" }),
        );
        s.ok(
            "delete_preset",
            json!({ "kind": "synth.basic", "name": "huge" }),
        );
        assert!(s
            .call(
                "apply_user_preset",
                json!({ "device": "Lead", "preset": "Huge" })
            )
            .is_err());
    }

    #[test]
    fn applying_the_same_preset_again_adds_no_undo_step() {
        let mut s = lead();
        let d = s.ok("get_device", json!({ "device": "Lead" }));
        let id = d["params"][0]["id"].as_str().unwrap().to_string();
        s.ok(
            "set_params",
            json!({ "device": "Lead", "params": { &id: "100%" } }),
        );
        let want = s.project().tracks[0].instrument.as_ref().unwrap().params[&id];
        s.ok("save_preset", json!({ "device": "Lead", "name": "Root" }));
        s.ok(
            "set_params",
            json!({ "device": "Lead", "params": { &id: "0%" } }),
        );

        s.ok(
            "apply_user_preset",
            json!({ "device": "Lead", "preset": "Root" }),
        );
        let revision = s.session.revision();
        let applied = s.project().clone();
        // Applying it again changes nothing: no second undo step, same revision.
        s.ok(
            "apply_user_preset",
            json!({ "device": "Lead", "preset": "Root" }),
        );
        assert_eq!(s.session.revision(), revision);
        assert_eq!(s.project(), &applied);
        // One undo takes the preset back to the value before the first apply.
        s.ok("undo", json!({}));
        let dev = s.project().tracks[0].instrument.as_ref().unwrap();
        assert_ne!(dev.params[&id], want, "one undo restores the old value");
    }

    #[test]
    fn favourites_of_user_and_factory_presets() {
        let mut s = lead();
        s.ok("save_preset", json!({ "device": "Lead", "name": "Mine" }));
        s.ok(
            "favourite_preset",
            json!({ "kind": "synth.basic", "name": "mine", "on": true }),
        );
        let factory = s.ok("list_presets", json!({ "kind": "synth.basic" }));
        if let Some(f) = factory["presets"][0]["name"].as_str() {
            s.ok(
                "favourite_preset",
                json!({ "kind": "synth.basic", "name": f, "on": true }),
            );
            let l = s.ok("list_user_presets", json!({ "favourites_only": true }));
            assert_eq!(l["factory_favourites"][0]["name"], f);
        }
        let l = s.ok("list_user_presets", json!({ "favourites_only": true }));
        assert_eq!(l["presets"][0]["favourite"], true);
        s.ok(
            "favourite_preset",
            json!({ "kind": "synth.basic", "name": "Mine", "on": false }),
        );
        let l = s.ok("list_user_presets", json!({ "favourites_only": true }));
        assert!(l["presets"].as_array().unwrap().is_empty());
        assert!(s
            .call(
                "favourite_preset",
                json!({ "kind": "synth.basic", "name": "nope", "on": true })
            )
            .is_err());
    }

    #[test]
    fn chain_presets_rebuild_a_track_in_one_step() {
        let mut s = lead();
        s.ok(
            "add_effect",
            json!({ "track": "Lead", "effect": "fx.bitcrush" }),
        );
        s.ok(
            "save_chain_preset",
            json!({ "track": "Lead", "name": "Crushed", "tags": ["gritty"] }),
        );
        let l = s.ok("list_chain_presets", json!({ "tag": "gritty" }));
        assert_eq!(l["chains"][0]["effects"], json!(["fx.bitcrush"]));
        s.ok(
            "create_track",
            json!({ "name": "Other", "instrument": "synth.basic" }),
        );
        let r = s.ok(
            "apply_chain_preset",
            json!({ "track": "Other", "chain": "crush" }),
        );
        assert_eq!(r["devices"].as_array().unwrap().len(), 2);
        assert_eq!(s.project().tracks[1].bus.effects[0].kind, "fx.bitcrush");
        s.ok("undo", json!({}));
        assert!(s.project().tracks[1].bus.effects.is_empty());
    }

    #[test]
    fn templates_start_new_projects() {
        let mut s = lead();
        let l = s.ok("list_templates", json!({}));
        let builtin = l["templates"].as_array().unwrap();
        assert!(builtin.iter().any(|t| t["builtin"] == true));
        s.ok(
            "save_template",
            json!({ "name": "My Start", "genre": "Testwave", "tags": ["retro"] }),
        );
        let l = s.ok("list_templates", json!({ "genre": "testwave" }));
        assert_eq!(l["templates"][0]["name"], "My Start");
        s.ok(
            "execute",
            json!({ "commands": [{ "type": "remove_track", "track": s.project().tracks[0].id }] }),
        );
        s.host = Some(Default::default());
        let r = s.ok("new_from_template", json!({ "template": "my start" }));
        assert_eq!(r["tracks"][0]["name"], "Lead");
        assert_eq!(s.project().name, "My Start");
        // Like new and open: the host hears of the load and the file is no longer the old one.
        let host = s.host.as_ref().unwrap();
        assert_eq!(host.loads, 1);
        assert_eq!(host.file, Some((None, s.session.revision())));
        if let Some(b) = builtin.first() {
            s.ok("new_from_template", json!({ "template": b["name"] }));
            assert_eq!(
                s.project().tracks.len(),
                b["tracks"].as_array().unwrap().len()
            );
        }
    }
}
