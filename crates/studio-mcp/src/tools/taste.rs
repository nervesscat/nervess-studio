//! Learning the human's taste from the action log: querying it, its sessions, the taste
//! profile built from it, feedback in the human's own words, replaying it, and the human's
//! privacy controls over it (pause logging, forget a time range).

use crate::{Ctx, Tool};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Mutex;
use studio_core::Source;
use studio_log::privacy;
use studio_log::query::{self, kind_matches, Filter, DEFAULT_SESSION_GAP_MS};
use studio_log::replay::Replay;
use studio_log::suggest::{self, Request};
use studio_log::taste::{Fate, Feedback, TasteBuilder, TasteProfile};
use studio_log::{taste_md, Entry};

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "query_actions",
            description: "Search the whole action log (rotated files included), oldest first, in `actions`: filter by who (human or agent, by name), source, action (command, rejected, undo, redo, event), command type (e.g. set_param, add_effect), event kind (e.g. play), time window (or the last few minutes), session (-1 for the latest), track, device (an id, a kind like synth.basic, or a namespace like fx) and project. Use it to see what the human did with a device, which agent edits they undid, how they work.",
            input_schema: || {
                json!({
                    "type": "object",
                    "properties": {
                        "actor_kind": { "type": "string", "enum": ["human", "agent"] },
                        "actor_name": { "type": "string", "description": "\"human\" or an agent's name" },
                        "source": { "type": "string", "enum": ["ui", "mcp", "api", "script"] },
                        "actions": { "type": "array", "items": { "type": "string", "enum": ["command", "rejected", "undo", "redo", "event"] } },
                        "command_types": { "type": "array", "items": { "type": "string" }, "description": "Command type tags, e.g. set_param" },
                        "event_whats": { "type": "array", "items": { "type": "string" }, "description": "Event kinds, e.g. play, audition" },
                        "since_ms": { "type": "integer", "description": "Unix ms, inclusive" },
                        "until_ms": { "type": "integer", "description": "Unix ms, inclusive" },
                        "device": { "type": ["integer", "string"], "description": "A device id, a kind (synth.basic) or a namespace (fx)" },
                        "project": { "type": "string", "description": "Project name" },
                        "track": { "type": "integer", "description": "A track id: commands on it, its devices and clips, events about them" },
                        "session": { "type": "integer", "description": "A session index from list_sessions; -1 is the latest, -2 the one before" },
                        "last_minutes": { "type": "number", "description": "Only the last this many minutes" },
                        "limit": { "type": "integer", "description": "Newest this many, default 200" }
                    }
                })
            },
            call: query_actions,
        },
        Tool {
            name: "list_sessions",
            description: "The action log split into working sessions (a new one after a gap with no activity, 30 minutes by default), in `sessions`: when each ran, its seq range, how many actions by the human and by agents, which agents and projects. Pair with query_actions (since_ms/until_ms) to read one session.",
            input_schema: || {
                json!({
                    "type": "object",
                    "properties": {
                        "gap_minutes": { "type": "number", "description": "Idle time that splits sessions, default 30" },
                        "limit": { "type": "integer", "description": "Newest this many sessions, default 20" }
                    }
                })
            },
            call: list_sessions,
        },
        Tool {
            name: "taste_profile",
            description: "What the human likes, learnt from everything they did: the devices they keep and remove and where their parameters settle, presets kept, tempos, keys and note ranges, mix habits (levels, pan, effect chains), how they received each agent's edits (kept, adjusted, reverted, undone) and what they said. Read it before making music for them. Markdown by default; format json for the full figures; save writes taste.md next to the log.",
            input_schema: || {
                json!({
                    "type": "object",
                    "properties": {
                        "format": { "type": "string", "enum": ["markdown", "json"], "description": "Default markdown" },
                        "save": { "type": "boolean", "description": "Also write the markdown to taste.md in the data folder" }
                    }
                })
            },
            call: taste_profile,
        },
        Tool {
            name: "taste_for_device",
            description: "The human's history with one device kind (e.g. synth.basic) or a namespace (synth, fx): how often it was added and kept, where each parameter settled on kept devices, which parameters they turn most, presets kept and dropped. Use it before choosing or setting up a device.",
            input_schema: || {
                json!({
                    "type": "object",
                    "properties": {
                        "kind": { "type": "string", "description": "A device kind (fx.delay) or namespace (fx)" }
                    },
                    "required": ["kind"]
                })
            },
            call: taste_for_device,
        },
        Tool {
            name: "recent_feedback",
            description: "Recent feedback, newest first, in `feedback`: what the human said (logged with log_feedback) and how they treated agent edits that did not stay as made (undone, reverted, adjusted). Check it at the start of a session and after a round of edits.",
            input_schema: || {
                json!({
                    "type": "object",
                    "properties": {
                        "limit": { "type": "integer", "description": "Default 20" },
                        "agent": { "type": "string", "description": "Only this agent's edits (default: all agents)" },
                        "include_kept": { "type": "boolean", "description": "Also list agent edits that were kept" }
                    }
                })
            },
            call: recent_feedback,
        },
        Tool {
            name: "log_feedback",
            description: "Record something the human told you about their taste, in their words (\"less reverb on pads\", \"I like the darker bass\"), so later sessions and other agents know it. Not for your own opinions.",
            input_schema: || {
                json!({
                    "type": "object",
                    "properties": {
                        "text": { "type": "string", "description": "What the human said, close to their words" },
                        "about": { "type": "string", "description": "What it is about: a device kind, a track, a section, mix, tempo..." },
                        "sentiment": { "type": "string", "enum": ["like", "dislike", "neutral"] }
                    },
                    "required": ["text"]
                })
            },
            call: log_feedback,
        },
        Tool {
            name: "logging",
            description: "The human's privacy switch for the action log. status: whether actions are being logged. pause: stop logging everything (edits, plays, feedback) until resumed, also across restarts. resume: log again. Only pause or resume when the human asks.",
            input_schema: || {
                json!({
                    "type": "object",
                    "properties": {
                        "action": { "type": "string", "enum": ["status", "pause", "resume"], "description": "Default status" }
                    }
                })
            },
            call: logging,
        },
        Tool {
            name: "forget_actions",
            description: "Delete from the action log everything logged in a time range (Unix ms, inclusive), rotated files included, so the taste profile no longer learns from it. Without confirm it only shows what would go. Only when the human asks; it cannot be undone.",
            input_schema: || {
                json!({
                    "type": "object",
                    "properties": {
                        "since_ms": { "type": "integer", "description": "Unix ms, inclusive" },
                        "until_ms": { "type": "integer", "description": "Unix ms, inclusive; default now" },
                        "confirm": { "type": "boolean", "description": "true deletes; otherwise a preview" }
                    },
                    "required": ["since_ms"]
                })
            },
            call: forget_actions,
        },
        Tool {
            name: "replay_log",
            description: "Rebuild a project from the action log as it was at some point: replays every logged command up to a seq or a time (default: the end). Returns a summary (tracks, devices, clips, notes, tempo) and, with include_project, the full project JSON. Read-only: nothing in the current project changes. Use it to see what the human had before, or to recover a past state with execute.",
            input_schema: || {
                json!({
                    "type": "object",
                    "properties": {
                        "until_seq": { "type": "integer", "description": "Replay up to and including this seq" },
                        "until_ms": { "type": "integer", "description": "Replay entries logged up to this Unix ms" },
                        "include_project": { "type": "boolean", "description": "Also return the full project" }
                    }
                })
            },
            call: replay_log,
        },
        Tool {
            name: "suggest_from_taste",
            description: "Concrete starting points from the human's taste (their pins first), before you add a part or set up a device: for a role (bass, lead, pad, drums, keys...) the instruments, effect chains, level, pan and note range they use; for a device kind where its parameters settle and which presets they keep; with neither, tempo, time signature, key and the scale the human writes in (pass it as the key) for a new project. Each value comes with its evidence and confidence (low, medium, high), plus what to avoid (devices they remove, kinds of agent edit they undo, what they said they dislike) and their own words on it. Markdown by default; format json for the figures.",
            input_schema: || {
                json!({
                    "type": "object",
                    "properties": {
                        "role": { "type": "string", "description": "The part: bass, lead, pad, drums, keys, chords, arp, fx..." },
                        "kind": { "type": "string", "description": "A device kind to set up, e.g. synth.mono" },
                        "format": { "type": "string", "enum": ["markdown", "json"], "description": "Default markdown" }
                    }
                })
            },
            call: suggest_from_taste,
        },
    ]
}

/// The live action log's path.
pub(crate) fn log_path(ctx: &Ctx) -> std::path::PathBuf {
    ctx.data_dir.join("actions.jsonl")
}

/// Every entry of the log, rotated files included, oldest first.
pub(crate) fn log_entries(ctx: &Ctx) -> Vec<Entry> {
    studio_log::read_all_rotated(&log_path(ctx)).unwrap_or_default()
}

/// The profile learnt so far from the log in use, kept between calls so each call replays only
/// what was logged since (the whole log again after a forget or a rotation).
static LEARNT: Mutex<Option<(PathBuf, TasteBuilder)>> = Mutex::new(None);

/// Runs `f` on the profile builder caught up with `entries`, the whole log of `ctx`.
fn with_builder<R>(ctx: &Ctx, entries: &[Entry], f: impl FnOnce(&TasteBuilder) -> R) -> R {
    let path = log_path(ctx);
    let mut slot = LEARNT.lock().unwrap_or_else(|e| e.into_inner());
    if slot.as_ref().is_none_or(|(p, _)| *p != path) {
        *slot = Some((path, TasteBuilder::default()));
    }
    let (_, b) = slot.as_mut().expect("just set");
    b.catch_up(entries);
    f(b)
}

/// The taste profile from the whole log, as the human corrected it (since a reset, forgotten
/// facts left out).
pub(crate) fn profile(ctx: &Ctx) -> TasteProfile {
    let c = studio_log::corrections::Corrections::load(&log_path(ctx));
    let mut p = if c.reset_at_ms.is_some() {
        super::taste_brief::scoped_profile(ctx, &c.scope(None, None))
    } else {
        with_builder(ctx, &log_entries(ctx), TasteBuilder::profile)
    };
    c.apply(&mut p);
    p
}

fn query_actions(ctx: &mut Ctx, args: &Value) -> Result<Value, String> {
    let mut filter: Filter =
        serde_json::from_value(args.clone()).map_err(|e| format!("bad filter: {e}"))?;
    filter.limit = Some(filter.limit.unwrap_or(200));
    let entries = log_entries(ctx);
    let found = query::query(&entries, &filter);
    // An object: MCP's structuredContent must be a record, not an array.
    Ok(json!({ "actions": found }))
}

fn list_sessions(ctx: &mut Ctx, args: &Value) -> Result<Value, String> {
    let gap_ms = args
        .get("gap_minutes")
        .and_then(Value::as_f64)
        .filter(|m| *m > 0.0)
        .map_or(DEFAULT_SESSION_GAP_MS, |m| (m * 60_000.0) as u64);
    let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(20) as usize;
    let mut sessions = query::sessions(&log_entries(ctx), gap_ms);
    let start = sessions.len().saturating_sub(limit);
    sessions.drain(..start);
    // An object: MCP's structuredContent must be a record, not an array.
    Ok(json!({ "sessions": sessions }))
}

fn taste_profile(ctx: &mut Ctx, args: &Value) -> Result<Value, String> {
    let profile = profile(ctx);
    let corrections = studio_log::corrections::Corrections::load(&log_path(ctx));
    let md = taste_md::to_markdown_corrected(&profile, &corrections);
    let mut saved = None;
    if args.get("save").and_then(Value::as_bool).unwrap_or(false) {
        let path = ctx.data_dir.join("taste.md");
        std::fs::create_dir_all(&ctx.data_dir).map_err(|e| e.to_string())?;
        std::fs::write(&path, &md).map_err(|e| e.to_string())?;
        saved = Some(path);
    }
    match args
        .get("format")
        .and_then(Value::as_str)
        .unwrap_or("markdown")
    {
        "json" => {
            let mut v = serde_json::to_value(&profile).map_err(|e| e.to_string())?;
            if let Some(p) = saved {
                v["saved"] = json!(p);
            }
            Ok(v)
        }
        "markdown" => Ok(match saved {
            Some(p) => json!(format!("{md}\n(saved to {})", p.display())),
            None => json!(md),
        }),
        other => Err(format!("format: markdown or json, not {other}")),
    }
}

fn taste_for_device(ctx: &mut Ctx, args: &Value) -> Result<Value, String> {
    let kind = args
        .get("kind")
        .and_then(Value::as_str)
        .filter(|k| !k.is_empty())
        .ok_or("kind: a device kind such as synth.basic, or a namespace such as fx")?;
    let profile = profile(ctx);
    let found: Vec<_> = profile
        .devices
        .iter()
        .filter(|d| kind_matches(&d.kind, kind))
        .collect();
    if found.is_empty() {
        return Ok(json!({
            "kind": kind,
            "devices": [],
            "summary": format!("No history with {kind} yet."),
        }));
    }
    let summary: Vec<String> = found.iter().map(|d| taste_md::device_markdown(d)).collect();
    Ok(json!({
        "kind": kind,
        "devices": found,
        "summary": summary.join("\n"),
    }))
}

fn recent_feedback(ctx: &mut Ctx, args: &Value) -> Result<Value, String> {
    let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(20) as usize;
    let agent = args.get("agent").and_then(Value::as_str);
    let include_kept = args
        .get("include_kept")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let entries = log_entries(ctx);
    let mut items: Vec<(u64, Value)> = entries
        .iter()
        .filter_map(Feedback::from_entry)
        .map(|f| {
            (
                f.seq,
                json!({ "type": "said", "seq": f.seq, "at_ms": f.at_ms, "by": f.by,
                        "text": f.text, "about": f.about, "sentiment": f.sentiment }),
            )
        })
        .collect();
    for f in with_builder(ctx, &entries, TasteBuilder::fates) {
        if agent.is_some_and(|a| a != f.agent)
            || f.fate == Fate::Withdrawn
            || (f.fate == Fate::Kept && !include_kept)
        {
            continue;
        }
        let when = f.decided_by.unwrap_or(f.seq);
        items.push((
            when,
            json!({ "type": "edit", "fate": f.fate, "seq": f.seq, "at_ms": f.at_ms,
            "agent": f.agent, "command_type": f.command_type, "commands": f.commands,
            "about": f.about, "decided_by": f.decided_by }),
        ));
    }
    items.sort_by_key(|(when, _)| std::cmp::Reverse(*when));
    items.truncate(limit);
    // An object: MCP's structuredContent must be a record, not an array.
    Ok(json!({ "feedback": items.into_iter().map(|(_, v)| v).collect::<Vec<_>>() }))
}

fn log_feedback(ctx: &mut Ctx, args: &Value) -> Result<Value, String> {
    let text = args
        .get("text")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .ok_or("text: what the human said")?;
    let sentiment = args.get("sentiment").and_then(Value::as_str);
    if let Some(s) = sentiment.filter(|s| !["like", "dislike", "neutral"].contains(s)) {
        return Err(format!("sentiment: like, dislike or neutral, not {s}"));
    }
    let mut detail = json!({ "text": text });
    if let Some(a) = args.get("about").and_then(Value::as_str) {
        detail["about"] = json!(a);
    }
    if let Some(s) = sentiment {
        detail["sentiment"] = json!(s);
    }
    let actor = ctx.actor.clone();
    ctx.session
        .note_event(&actor, Source::Mcp, "feedback", detail.clone());
    Ok(json!({ "logged": detail }))
}

fn logging(ctx: &mut Ctx, args: &Value) -> Result<Value, String> {
    let path = log_path(ctx);
    let paused = match args
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or("status")
    {
        "status" => privacy::is_paused(&path),
        "pause" | "resume" => {
            let pause = args["action"] == "pause";
            let actor = ctx.actor.clone();
            privacy::set_paused(ctx.session, &actor, Source::Mcp, &path, pause)
                .map_err(|e| e.to_string())?
        }
        other => return Err(format!("action: status, pause or resume, not {other}")),
    };
    Ok(json!({ "paused": paused }))
}

fn forget_actions(ctx: &mut Ctx, args: &Value) -> Result<Value, String> {
    let since = args
        .get("since_ms")
        .and_then(Value::as_u64)
        .ok_or("since_ms: Unix ms, inclusive")?;
    let until = match args.get("until_ms") {
        None | Some(Value::Null) => u64::MAX,
        Some(v) => v.as_u64().ok_or("until_ms: Unix ms, inclusive")?,
    };
    if since > until {
        return Err("since_ms is after until_ms".into());
    }
    let path = log_path(ctx);
    if !args
        .get("confirm")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        let mut v = serde_json::to_value(privacy::preview(&path, since, until))
            .map_err(|e| e.to_string())?;
        v["preview"] = json!(true);
        v["note"] =
            json!("Nothing deleted. Call again with confirm: true to delete these entries.");
        return Ok(v);
    }
    let actor = ctx.actor.clone();
    let gone = privacy::forget_for(ctx.session, &actor, Source::Mcp, &path, since, until)
        .map_err(|e| e.to_string())?;
    Ok(json!({ "forgotten": gone }))
}

fn replay_log(ctx: &mut Ctx, args: &Value) -> Result<Value, String> {
    let until_seq = args.get("until_seq").and_then(Value::as_u64);
    let until_ms = args.get("until_ms").and_then(Value::as_u64);
    let entries = log_entries(ctx);
    let mut replay = Replay::new();
    let mut last = None;
    for e in &entries {
        if until_seq.is_some_and(|s| e.seq > s) || until_ms.is_some_and(|t| e.at_ms > t) {
            break;
        }
        replay.feed(e);
        last = Some((e.seq, e.at_ms));
    }
    let p = replay.project();
    let tracks: Vec<Value> = p
        .tracks
        .iter()
        .map(|t| {
            json!({
                "id": t.id,
                "name": t.name,
                "instrument": t.instrument.as_ref().map(|d| d.kind.clone()),
                "effects": t.bus.effects.iter().map(|d| d.kind.clone()).collect::<Vec<_>>(),
                "clips": p.clips.iter().filter(|c| c.track == t.id).count(),
            })
        })
        .collect();
    let mut out = json!({
        "replayed_to_seq": last.map(|l| l.0),
        "replayed_to_ms": last.map(|l| l.1),
        "entries": entries.len(),
        "drift": replay.drift(),
        "name": p.name,
        "tempo_bpm": p.tempo_bpm,
        "tracks": tracks,
        "clips": p.clips.len(),
        "master_effects": p.master.effects.iter().map(|d| d.kind.clone()).collect::<Vec<_>>(),
    });
    if replay.drift() > 0 {
        out["note"] = json!("Some commands could not be reproduced: the rebuilt project may differ from what the human had.");
    }
    if args
        .get("include_project")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        out["project"] = serde_json::to_value(p).map_err(|e| e.to_string())?;
    }
    Ok(out)
}

fn suggest_from_taste(ctx: &mut Ctx, args: &Value) -> Result<Value, String> {
    let s = |k: &str| args.get(k).and_then(Value::as_str).map(str::to_owned);
    let req = Request {
        role: s("role"),
        kind: s("kind"),
    };
    let mut found = suggest::suggest(&profile(ctx), &req);
    studio_log::corrections::Corrections::load(&log_path(ctx)).apply_to_suggestions(&mut found);
    match args
        .get("format")
        .and_then(Value::as_str)
        .unwrap_or("markdown")
    {
        "json" => serde_json::to_value(&found).map_err(|e| e.to_string()),
        "markdown" => Ok(json!(suggest::to_markdown(&found))),
        other => Err(format!("format: markdown or json, not {other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use studio_core::{Actor, Command, Project, Session, Source};

    #[test]
    fn query_and_sessions_read_the_log() {
        let dir = std::env::temp_dir().join(format!("studio-mcp-taste-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let log = studio_log::ActionLog::open(dir.join("actions.jsonl")).unwrap();
        let mut session = Session::new(Project::default()).with_sink(Box::new(log));
        session
            .execute(&Actor::human(), Source::Ui, Command::SetTempo { bpm: 90.0 })
            .unwrap();
        session
            .execute(
                &Actor::agent("claude"),
                Source::Mcp,
                Command::SetTempo { bpm: 140.0 },
            )
            .unwrap();
        session.undo(&Actor::human(), Source::Ui);
        let mut ctx = Ctx::new(&mut session, Actor::agent("test"), dir.clone());
        let undos = query_actions(&mut ctx, &json!({ "actions": ["undo"] })).unwrap();
        assert_eq!(undos["actions"].as_array().unwrap().len(), 1);
        let agent = query_actions(&mut ctx, &json!({ "actor_kind": "agent" })).unwrap();
        assert_eq!(agent["actions"][0]["actor"]["name"], "claude");
        assert!(query_actions(&mut ctx, &json!({ "actor_kind": "robot" })).is_err());
        let sessions = list_sessions(&mut ctx, &json!({})).unwrap();
        assert_eq!(sessions["sessions"].as_array().unwrap().len(), 1);
        assert_eq!(sessions["sessions"][0]["entries"], 3);
        let latest = json!({ "session": -1, "last_minutes": 5, "track": 7 });
        assert_eq!(
            query_actions(&mut ctx, &latest).unwrap(),
            json!({ "actions": [] })
        );
        let latest = json!({ "session": -1, "last_minutes": 5 });
        assert_eq!(
            query_actions(&mut ctx, &latest).unwrap()["actions"]
                .as_array()
                .unwrap()
                .len(),
            3
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn profile_device_taste_and_feedback_tools() {
        let dir = std::env::temp_dir().join(format!("studio-mcp-taste2-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let log = studio_log::ActionLog::open(dir.join("actions.jsonl")).unwrap();
        let mut session = Session::new(Project::default()).with_sink(Box::new(log));
        let h = Actor::human();
        let t = session
            .execute(
                &h,
                Source::Ui,
                Command::AddTrack {
                    name: "pad".into(),
                    kind: studio_core::TrackKind::Instrument,
                    color: None,
                    index: None,
                },
            )
            .unwrap()
            .created[0];
        let fx = session
            .execute(
                &Actor::agent("claude"),
                Source::Mcp,
                Command::AddEffect {
                    track: Some(t),
                    kind: "fx.reverb".into(),
                    name: None,
                    index: None,
                },
            )
            .unwrap()
            .created[0];
        session
            .execute(&h, Source::Ui, Command::RemoveDevice { device: fx })
            .unwrap();
        let mut ctx = Ctx::new(&mut session, Actor::agent("claude"), dir.clone());
        let said = json!({ "text": "too washy", "about": "fx.reverb", "sentiment": "dislike" });
        log_feedback(&mut ctx, &said).unwrap();
        assert!(log_feedback(&mut ctx, &json!({ "text": " " })).is_err());
        assert!(log_feedback(&mut ctx, &json!({ "text": "x", "sentiment": "meh" })).is_err());

        let recent = recent_feedback(&mut ctx, &json!({})).unwrap();
        assert!(recent.is_object(), "{recent}");
        assert_eq!(recent["feedback"][0]["type"], "said");
        assert_eq!(recent["feedback"][0]["text"], "too washy");
        assert_eq!(recent["feedback"][1]["fate"], "reverted");
        assert_eq!(recent["feedback"][1]["about"], "fx.reverb");

        let fx_taste = taste_for_device(&mut ctx, &json!({ "kind": "fx" })).unwrap();
        assert_eq!(fx_taste["devices"][0]["removed"], 1);
        assert!(fx_taste["summary"].as_str().unwrap().contains("fx.reverb"));
        let none = taste_for_device(&mut ctx, &json!({ "kind": "synth.fm4" })).unwrap();
        assert!(none["summary"].as_str().unwrap().starts_with("No history"));

        let md = taste_profile(&mut ctx, &json!({ "save": true })).unwrap();
        let md = md.as_str().unwrap();
        assert!(md.starts_with("# Taste profile"));
        assert!(md.contains("too washy"));
        assert!(dir.join("taste.md").exists());
        let full = taste_profile(&mut ctx, &json!({ "format": "json" })).unwrap();
        assert_eq!(full["agents"][0]["reverted"], 1);

        let pad = suggest_from_taste(&mut ctx, &json!({ "role": "pad" })).unwrap();
        let pad = pad.as_str().unwrap();
        assert!(pad.starts_with("# Suggestions for a pad part"), "{pad}");
        assert!(
            !pad.contains("too washy"),
            "feedback on the reverb is not about pads: {pad}"
        );
        let fx = suggest_from_taste(&mut ctx, &json!({ "kind": "fx.reverb", "format": "json" }))
            .unwrap();
        assert_eq!(fx["device"]["kind"], "fx.reverb");
        assert!(fx["avoid"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a["what"] == "fx.reverb"));
        assert!(suggest_from_taste(&mut ctx, &json!({ "format": "xml" })).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn pause_forget_and_replay_tools() {
        let dir = std::env::temp_dir().join(format!("studio-mcp-privacy-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let log = studio_log::ActionLog::open(dir.join("actions.jsonl")).unwrap();
        let mut session = Session::new(Project::default()).with_sink(Box::new(log));
        session
            .execute(&Actor::human(), Source::Ui, Command::SetTempo { bpm: 90.0 })
            .unwrap();
        let mut ctx = Ctx::new(&mut session, Actor::agent("test"), dir.clone());
        assert_eq!(logging(&mut ctx, &json!({})).unwrap()["paused"], false);
        assert_eq!(
            logging(&mut ctx, &json!({ "action": "pause" })).unwrap()["paused"],
            true
        );
        ctx.session
            .execute(
                &Actor::human(),
                Source::Ui,
                Command::SetTempo { bpm: 133.0 },
            )
            .unwrap();
        assert_eq!(
            logging(&mut ctx, &json!({ "action": "resume" })).unwrap()["paused"],
            false
        );
        assert!(logging(&mut ctx, &json!({ "action": "nap" })).is_err());
        let whats: Vec<String> = log_entries(&ctx)
            .iter()
            .map(|e| query::action_name(&e.action).to_owned())
            .collect();
        assert_eq!(
            whats,
            ["command", "event", "event"],
            "the paused tempo change is not logged"
        );
        // The replay picks up the unlogged change from the resume snapshot.
        let r = replay_log(&mut ctx, &json!({})).unwrap();
        assert_eq!(r["tempo_bpm"], 133.0);
        assert_eq!(r["drift"], 0);
        let early = replay_log(
            &mut ctx,
            &json!({ "until_seq": 1, "include_project": true }),
        )
        .unwrap();
        assert_eq!(early["project"]["tempo_bpm"], 90.0);

        // Forget everything so far: a preview first, then for real.
        let preview = forget_actions(&mut ctx, &json!({ "since_ms": 0 })).unwrap();
        assert_eq!(preview["entries"], 3);
        assert_eq!(log_entries(&ctx).len(), 3, "a preview deletes nothing");
        let done = forget_actions(&mut ctx, &json!({ "since_ms": 0, "confirm": true })).unwrap();
        assert_eq!(done["forgotten"]["entries"], 3);
        let left = log_entries(&ctx);
        assert_eq!(left.len(), 1);
        assert!(
            matches!(&left[0].action, studio_core::Action::Event { what, .. } if what == "log_forgotten")
        );
        assert!(forget_actions(&mut ctx, &json!({ "since_ms": 5, "until_ms": 1 })).is_err());
        assert_eq!(
            replay_log(&mut ctx, &json!({})).unwrap()["tempo_bpm"],
            133.0
        );
        let _ = std::fs::remove_dir_all(dir);
    }
}
