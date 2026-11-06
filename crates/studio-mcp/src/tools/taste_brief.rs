//! The taste profile for agents in few tokens, and the human's say over it: `get_taste` (a
//! keyed list of facts with evidence counts, scoped to a project or genre), `explain_taste` (the
//! figures and log entries behind one fact), `correct_taste` (pin, forget, reset, genre tags:
//! only when the human asks) and `taste_data` (export or delete what was learnt).

use crate::{Ctx, Tool};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;
use studio_core::Source;
use studio_log::brief::{self, Brief};
use studio_log::corrections::{self, corrected_profile, Change, Corrections, CORRECTED_EVENT};
use studio_log::query::{self, Filter};
use studio_log::taste::{Scope, TasteBuilder, TasteProfile};

use super::taste::{log_entries, log_path};

const SCOPE_PROPS: fn() -> Value = || {
    json!({
        "project": { "type": "string", "description": "Learn only from this project (by name)" },
        "genre": { "type": "string", "description": "Learn only from the projects of this genre: tagged by the human, or started from a template of that genre" }
    })
};

fn with_scope(mut props: Value) -> Value {
    if let (Some(p), Value::Object(s)) = (props.as_object_mut(), SCOPE_PROPS()) {
        p.extend(s);
    }
    props
}

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "get_taste",
            description: "The human's taste in a few lines: one keyed fact each (tempo, key, scale, mix:level, mix:width, mix:reverb, device:<kind> prefer/avoid, param:<kind>/<param> where it settles, preset:<kind>/<name>, role:<role>, agent:<name> how their edits fare, said:<seq> their words), with its evidence count and confidence. Facts the human pinned hold whatever the log says; ones they forgot are left out. Scope it to a project or a genre. Read it before making music for them; explain_taste says why a fact is so.",
            input_schema: || {
                json!({
                    "type": "object",
                    "properties": with_scope(json!({
                        "format": { "type": "string", "enum": ["text", "json"], "description": "Default text: a line per fact" },
                        "keys": { "type": "array", "items": { "type": "string" }, "description": "Only facts whose key starts with one of these (e.g. device:, mix:)" }
                    }))
                })
            },
            call: get_taste,
        },
        Tool {
            name: "explain_taste",
            description: "Why the taste profile says what it says under one key from get_taste (tempo, device:fx.reverb, param:synth.mono/cutoff, agent:claude...): the figures behind it, whether the human pinned or forgot it, what was learnt under a pin, and the newest log entries it was learnt from.",
            input_schema: || {
                json!({
                    "type": "object",
                    "properties": with_scope(json!({
                        "key": { "type": "string", "description": "A fact's key from get_taste" },
                        "entries": { "type": "integer", "description": "Log entries to list, default 10" }
                    })),
                    "required": ["key"]
                })
            },
            call: explain_taste,
        },
        Tool {
            name: "correct_taste",
            description: "Change what the taste profile holds, only when the human asks: pin a fact (key and value: it holds whatever the log says), forget one (key: dropped from the profile, the log kept), unset a pin or forget, reset (learn only from now on; pins stay), tag_genre (project and genre, empty genre untags) so get_taste can be scoped to a genre, or list the corrections.",
            input_schema: || {
                json!({
                    "type": "object",
                    "properties": {
                        "action": { "type": "string", "enum": ["pin", "forget", "unset", "reset", "tag_genre", "list"] },
                        "key": { "type": "string", "description": "A fact's key (tempo, key, device:fx.delay, param:synth.mono/cutoff...)" },
                        "value": { "type": ["number", "string"], "description": "For pin: the value to hold (124, \"A minor\", \"prefer\", \"avoid\")" },
                        "note": { "type": "string", "description": "For pin: the human's words on it" },
                        "project": { "type": "string", "description": "For tag_genre: a project name (default: the open one)" },
                        "genre": { "type": "string", "description": "For tag_genre" }
                    },
                    "required": ["action"]
                })
            },
            call: correct_taste,
        },
        Tool {
            name: "taste_data",
            description: "The human's data about their taste, which never leaves this machine. export: write taste_export.json (profile, brief and corrections) to the data folder and say where. delete: remove what was learnt (the whole action log, its corrections and taste.md); without confirm only a preview. Only when the human asks.",
            input_schema: || {
                json!({
                    "type": "object",
                    "properties": {
                        "action": { "type": "string", "enum": ["export", "delete"] },
                        "confirm": { "type": "boolean", "description": "For delete: true deletes" }
                    },
                    "required": ["action"]
                })
            },
            call: taste_data,
        },
    ]
}

/// Builders kept between calls per log and scope, each caught up with the log on use.
static LEARNT: Mutex<Option<HashMap<(PathBuf, Scope), TasteBuilder>>> = Mutex::new(None);

/// The profile for `scope`, learnt incrementally from the log of `ctx`.
pub(crate) fn scoped_profile(ctx: &Ctx, scope: &Scope) -> TasteProfile {
    let entries = log_entries(ctx);
    let key = (log_path(ctx), scope.clone());
    let mut slot = LEARNT.lock().unwrap_or_else(|e| e.into_inner());
    let map = slot.get_or_insert_with(HashMap::new);
    // A handful of scopes is plenty; past that start over rather than grow.
    if map.len() > 16 && !map.contains_key(&key) {
        map.clear();
    }
    let b = map
        .entry(key)
        .or_insert_with(|| TasteBuilder::scoped(scope.clone()));
    b.catch_up(&entries);
    b.profile()
}

fn str_arg<'a>(args: &'a Value, k: &str) -> Option<&'a str> {
    args.get(k)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

/// The corrections, the scope the arguments ask for, and the profile learnt in it (forgets not
/// yet applied: the brief applies them).
fn learn(ctx: &Ctx, args: &Value) -> (Corrections, Scope, TasteProfile) {
    let mut c = Corrections::load(&log_path(ctx));
    if str_arg(args, "genre").is_some() {
        c.infer_genres(&log_entries(ctx));
    }
    let scope = c.scope(str_arg(args, "project"), str_arg(args, "genre"));
    let p = scoped_profile(ctx, &scope);
    (c, scope, p)
}

/// The brief of the whole log as the human corrected it: what agent tools follow with
/// `apply_taste`.
pub(crate) fn current_brief(ctx: &Ctx) -> Brief {
    let (c, _, p) = learn(ctx, &json!({}));
    brief::brief_with_devices(&p, &c, &device_default)
}

/// A device parameter's default, from the device's own description.
pub(crate) fn device_default(kind: &str, param: &str) -> Option<f64> {
    crate::catalog::info(kind)?
        .params
        .iter()
        .find(|p| p.id == param)
        .map(|p| p.default as f64)
}

fn get_taste(ctx: &mut Ctx, args: &Value) -> Result<Value, String> {
    let (c, scope, p) = learn(ctx, args);
    let mut b = brief::brief_with_devices(&p, &c, &device_default);
    if let Some(keys) = args.get("keys").and_then(Value::as_array) {
        let prefixes: Vec<&str> = keys.iter().filter_map(Value::as_str).collect();
        if !prefixes.is_empty() {
            b.facts
                .retain(|f| prefixes.iter().any(|k| f.key.starts_with(k)));
        }
    }
    match args.get("format").and_then(Value::as_str).unwrap_or("text") {
        "text" => {
            let mut t = brief::to_text(&b);
            if !scope.projects.is_empty() {
                t = format!("Scope: {}\n{t}", scope_label(args));
            }
            Ok(json!(t))
        }
        "json" => {
            let mut v = serde_json::to_value(&b).map_err(|e| e.to_string())?;
            v["scope"] = json!(scope);
            Ok(v)
        }
        other => Err(format!("format: text or json, not {other}")),
    }
}

fn scope_label(args: &Value) -> String {
    match (str_arg(args, "project"), str_arg(args, "genre")) {
        (Some(p), Some(g)) => format!("project {p}, genre {g}"),
        (Some(p), None) => format!("project {p}"),
        (None, Some(g)) => format!("genre {g}"),
        (None, None) => "everything".into(),
    }
}

fn explain_taste(ctx: &mut Ctx, args: &Value) -> Result<Value, String> {
    let key = str_arg(args, "key").ok_or("key: a fact's key from get_taste, e.g. tempo")?;
    let limit = args.get("entries").and_then(Value::as_u64).unwrap_or(10) as usize;
    let (c, scope, p) = learn(ctx, args);
    let e = brief::explain_with_devices(&p, &c, key, &device_default);
    let mut out = serde_json::to_value(&e).map_err(|e| e.to_string())?;
    if let Some(q) = &e.query {
        let mut filter: Filter = serde_json::from_value(q.clone()).unwrap_or_default();
        filter.limit = Some(limit);
        filter.since_ms = scope.since_ms;
        if let [one] = scope.projects.as_slice() {
            filter.project = Some(one.clone());
        }
        let entries = log_entries(ctx);
        let found: Vec<Value> = query::query(&entries, &filter)
            .iter()
            .map(|en| {
                json!({ "seq": en.seq, "at_ms": en.at_ms, "by": en.actor.name,
                        "action": action_label(&en.action) })
            })
            .collect();
        out["entries"] = json!(found);
    }
    if e.fact.is_none() && !e.forgotten && e.because.is_empty() {
        out["note"] = json!(format!("Nothing learnt under {key} yet."));
    }
    Ok(out)
}

fn action_label(a: &studio_core::Action) -> String {
    match a {
        studio_core::Action::Command { command, .. } => query::command_type(command),
        studio_core::Action::Rejected { command, .. } => {
            format!("rejected {}", query::command_type(command))
        }
        studio_core::Action::Undo => "undo".into(),
        studio_core::Action::Redo => "redo".into(),
        studio_core::Action::Event { what, .. } => what.clone(),
    }
}

fn correct_taste(ctx: &mut Ctx, args: &Value) -> Result<Value, String> {
    let path = log_path(ctx);
    let mut c = Corrections::load(&path);
    if str_arg(args, "action") == Some("list") {
        return serde_json::to_value(&c).map_err(|e| e.to_string());
    }
    let change: Change = serde_json::from_value(args.clone()).map_err(|e| {
        format!("action: pin (key, value), forget (key), unset (key), reset, tag_genre (genre) or list: {e}")
    })?;
    if matches!(change, Change::TagGenre { .. }) {
        c.infer_genres(&log_entries(ctx));
    }
    let open = ctx.session.project().name.clone();
    let detail = c.change(&change, &open, now_ms())?;
    c.save(&path).map_err(|e| e.to_string())?;
    let actor = ctx.actor.clone();
    ctx.session
        .note_event(&actor, Source::Mcp, CORRECTED_EVENT, detail.clone());
    Ok(json!({ "done": detail, "corrections": c }))
}

fn taste_data(ctx: &mut Ctx, args: &Value) -> Result<Value, String> {
    let path = log_path(ctx);
    match str_arg(args, "action") {
        Some("export") => {
            let c = Corrections::load(&path);
            let p = corrected_profile(&log_entries(ctx), &c, None, None);
            let mut bundle = corrections::export(&p, &c, now_ms());
            bundle["log"] = json!(path);
            let out = ctx.data_dir.join(corrections::EXPORT_FILE);
            let bytes = serde_json::to_vec_pretty(&bundle).map_err(|e| e.to_string())?;
            std::fs::write(&out, bytes).map_err(|e| e.to_string())?;
            let facts = bundle["brief"]["facts"].as_array().map_or(0, Vec::len);
            Ok(json!({ "exported": out, "facts": facts, "log": path }))
        }
        Some("delete") => {
            let confirm = args
                .get("confirm")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            if !confirm {
                return Ok(json!({ "preview": true, "entries": log_entries(ctx).len(),
                    "note": "Nothing deleted. Call again with confirm: true to delete the whole action log, the taste corrections (pins, forgets, genre tags) and taste.md." }));
            }
            let actor = ctx.actor.clone();
            let gone = corrections::delete_all(ctx.session, &actor, Source::Mcp, &path)
                .map_err(|e| e.to_string())?;
            Ok(json!({ "deleted": gone }))
        }
        _ => Err("action: export or delete".into()),
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use studio_core::{Actor, Command, Project, Session, TrackKind};

    #[test]
    fn brief_explain_and_corrections_over_mcp() {
        let dir = std::env::temp_dir().join(format!("studio-mcp-brief-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let log = studio_log::ActionLog::open(dir.join("actions.jsonl")).unwrap();
        let mut session = Session::new(Project::default()).with_sink(Box::new(log));
        let h = Actor::human();
        session
            .execute(&h, Source::Ui, Command::SetTempo { bpm: 92.0 })
            .unwrap();
        let t = session
            .execute(
                &h,
                Source::Ui,
                Command::AddTrack {
                    name: "Bass".into(),
                    kind: TrackKind::Instrument,
                    color: None,
                    index: None,
                },
            )
            .unwrap()
            .created[0];
        session
            .execute(
                &h,
                Source::Ui,
                Command::AddEffect {
                    track: Some(t),
                    kind: "fx.delay".into(),
                    name: None,
                    index: None,
                },
            )
            .unwrap();
        let mut ctx = Ctx::new(&mut session, Actor::agent("test"), dir.clone());

        let text = get_taste(&mut ctx, &json!({})).unwrap();
        let text = text.as_str().unwrap();
        assert!(text.contains("tempo = 92 bpm [1, low]"), "{text}");
        assert!(text.contains("device:fx.delay = uses"), "{text}");

        let e = explain_taste(&mut ctx, &json!({ "key": "device:fx.delay" })).unwrap();
        assert!(e["because"][0].as_str().unwrap().contains("added 1 times"));
        assert_eq!(e["entries"][0]["action"], "add_effect");

        correct_taste(
            &mut ctx,
            &json!({ "action": "pin", "key": "tempo", "value": 124, "note": "always 124" }),
        )
        .unwrap();
        correct_taste(
            &mut ctx,
            &json!({ "action": "forget", "key": "device:fx.delay" }),
        )
        .unwrap();
        let b = get_taste(&mut ctx, &json!({ "format": "json" })).unwrap();
        let facts = b["facts"].as_array().unwrap();
        let tempo = facts.iter().find(|f| f["key"] == "tempo").unwrap();
        assert_eq!(
            (tempo["value"].clone(), tempo["pinned"].clone()),
            (json!(124), json!(true))
        );
        assert!(!facts.iter().any(|f| f["key"] == "device:fx.delay"));
        assert!(correct_taste(&mut ctx, &json!({ "action": "unset", "key": "nope" })).is_err());

        // A genre scope: the open project is untitled, tag it and read the genre back.
        correct_taste(&mut ctx, &json!({ "action": "tag_genre", "genre": "Dub" })).unwrap();
        let dub = get_taste(&mut ctx, &json!({ "genre": "dub" })).unwrap();
        assert!(dub.as_str().unwrap().starts_with("Scope: genre dub"));
        let none = get_taste(&mut ctx, &json!({ "genre": "jazz", "format": "json" })).unwrap();
        assert!(
            none["facts"]
                .as_array()
                .unwrap()
                .iter()
                .all(|f| f["pinned"] == true),
            "an untagged genre learns nothing: {none}"
        );

        // A project started from a genre template is of that genre, no tag needed.
        let call = |ctx: &mut Ctx, name: &str, a: Value| {
            let tool = crate::tools::all()
                .into_iter()
                .find(|t| t.name == name)
                .unwrap();
            (tool.call)(ctx, &a)
        };
        let started = call(&mut ctx, "list_templates", json!({ "genre": "techno" })).unwrap();
        let name = started["templates"][0]["name"].as_str().unwrap().to_owned();
        call(&mut ctx, "new_from_template", json!({ "template": name })).unwrap();
        ctx.session
            .execute(
                &Actor::human(),
                Source::Ui,
                Command::SetTempo { bpm: 133.0 },
            )
            .unwrap();
        let techno = get_taste(&mut ctx, &json!({ "genre": "Techno", "format": "json" })).unwrap();
        assert!(
            techno["scope"]["projects"]
                .as_array()
                .unwrap()
                .iter()
                .any(|p| p == &json!(ctx.session.project().name)),
            "{techno}"
        );

        let ex = taste_data(&mut ctx, &json!({ "action": "export" })).unwrap();
        assert!(std::path::Path::new(ex["exported"].as_str().unwrap()).exists());
        let preview = taste_data(&mut ctx, &json!({ "action": "delete" })).unwrap();
        assert_eq!(preview["preview"], true);
        taste_data(&mut ctx, &json!({ "action": "delete", "confirm": true })).unwrap();
        let fresh = Corrections::load(&log_path(&ctx));
        assert!(fresh.pins.is_empty() && fresh.genres.is_empty() && fresh.reset_at_ms.is_some());
        let after = get_taste(&mut ctx, &json!({ "format": "json" })).unwrap();
        assert!(after["facts"].as_array().unwrap().is_empty(), "{after}");
        let _ = std::fs::remove_dir_all(dir);
    }
}
