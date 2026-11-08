//! Recording and live input as agents see it: the metronome, controller mappings (MIDI learn), the takes of
//! loop recordings, and what the human recorded (the action log's `recording` events, a strong
//! taste signal: what they played, on which track, how), and capture MIDI (what they played
//! while not recording, kept after the fact).

use crate::plan::{reply, Plan};
use crate::{args, resolve, Ctx, Tool};
use serde_json::{json, Value};
use studio_core::{ClickOutput, ClickSound, ClipContent, Command, MappingTarget, Project};

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "get_live_setup",
            description: "Live input as saved in the project: the metronome, every controller mapping (CC, channel, what it drives, range), the armed tracks, and the clips that hold recorded takes (each take's id and name, which one plays).",
            input_schema: || json!({ "type": "object", "properties": {} }),
            call: get_live_setup,
        },
        Tool {
            name: "set_metronome",
            description: "Change the metronome (only the fields given): enabled, volume_db (-60..6), accent (louder first beat of the bar), sound (click | beep | wood), count_in_bars (0..8, before a recording), only_while_recording, cue_output (first channel of a cue pair for headphones, or null for the master).",
            input_schema: || json!({ "type": "object", "properties": {
                "enabled": { "type": "boolean" },
                "volume_db": { "type": "number" },
                "accent": { "type": "boolean" },
                "sound": { "enum": ["click", "beep", "wood"] },
                "count_in_bars": { "type": "integer" },
                "only_while_recording": { "type": "boolean" },
                "cue_output": { "type": ["integer", "null"] },
            } }),
            call: set_metronome,
        },
        Tool {
            name: "map_controller",
            description: "Map a hardware controller's CC to a control, as MIDI learn would (a mapping for the same CC and channel is replaced). `control` is one of: param (with `device` id or path like \"Bass\" or \"Bass/Delay\", and `param` id), bypass (with `device`), volume, pan, mute, solo, arm (with `track` id or name), master_volume, tempo. `channel` 1..16 or omitted for any; `min`/`max` (0..1) are the part of the range the knob sweeps (min > max inverts).",
            input_schema: || json!({ "type": "object", "properties": {
                "cc": { "type": "integer" },
                "channel": { "type": "integer" },
                "control": { "enum": ["param", "bypass", "volume", "pan", "mute", "solo", "arm", "master_volume", "tempo"] },
                "device": { "type": ["integer", "string"] },
                "param": { "type": "string" },
                "track": { "type": ["integer", "string"] },
                "min": { "type": "number" },
                "max": { "type": "number" },
            }, "required": ["cc", "control"] }),
            call: map_controller,
        },
        Tool {
            name: "remove_mapping",
            description: "Remove a controller mapping by id (see get_live_setup).",
            input_schema: || json!({ "type": "object", "properties": {
                "mapping": { "type": "integer" },
            }, "required": ["mapping"] }),
            call: remove_mapping,
        },
        Tool {
            name: "choose_take",
            description: "Make one of a clip's recorded takes the one that plays (`take` is its id, its name like \"Take 2\", or its 1-based number); `delete: true` removes that take instead.",
            input_schema: || json!({ "type": "object", "properties": {
                "clip": { "type": ["integer", "string"] },
                "take": { "type": ["integer", "string"] },
                "delete": { "type": "boolean" },
            }, "required": ["clip", "take"] }),
            call: choose_take,
        },
        Tool {
            name: "capture_midi",
            description: "Capture MIDI: turn the last phrase the human played on a MIDI controller or the computer keyboard while NOT recording into a clip (a recording after the fact), as one undo step. A phrase is what followed the last silence of 2 s or more. Lands on `track` (id or name) if given, else on the armed instrument tracks (else the track last played on). Played along with the transport, the notes keep the beats they were played at; played while stopped, the first note lands on `start` (beats; default the playhead on its nearest beat) and the rest follow at the tempo. The record settings' mode and quantise apply. get_live_setup's `capture_notes` says how many notes are waiting. Only available inside the studio.",
            input_schema: || json!({ "type": "object", "properties": {
                "track": { "type": ["integer", "string"] },
                "start": { "type": "number", "minimum": 0 },
            } }),
            call: capture_midi,
        },
        Tool {
            name: "read_recordings",
            description: "The human's recent live recordings from the action log, newest last: when, which tracks, notes played, loop passes, record mode, quantise, punch, tempo, audio file, and the clips they made. What someone chooses to play live says a lot about their taste.",
            input_schema: || json!({ "type": "object", "properties": {
                "limit": { "type": "integer" },
            } }),
            call: read_recordings,
        },
    ]
}

fn target_json(p: &Project, t: &MappingTarget) -> Value {
    let track_name = |id| p.track(id).map(|t| t.name.clone());
    match t {
        MappingTarget::Param { device, param } => {
            let loc = resolve::locate(p, *device);
            json!({
                "control": "param",
                "device": device,
                "device_name": loc.as_ref().map(|l| l.device.name.clone()),
                "track": loc.as_ref().and_then(|l| l.track.map(|t| t.name.clone())),
                "param": param,
            })
        }
        MappingTarget::Bypass { device } => json!({ "control": "bypass", "device": device,
            "device_name": resolve::locate(p, *device).map(|l| l.device.name.clone()) }),
        MappingTarget::TrackVolume { track } => {
            json!({ "control": "volume", "track": track, "track_name": track_name(*track) })
        }
        MappingTarget::TrackPan { track } => {
            json!({ "control": "pan", "track": track, "track_name": track_name(*track) })
        }
        MappingTarget::TrackMute { track } => {
            json!({ "control": "mute", "track": track, "track_name": track_name(*track) })
        }
        MappingTarget::TrackSolo { track } => {
            json!({ "control": "solo", "track": track, "track_name": track_name(*track) })
        }
        MappingTarget::TrackArmed { track } => {
            json!({ "control": "arm", "track": track, "track_name": track_name(*track) })
        }
        MappingTarget::MasterVolume => json!({ "control": "master_volume" }),
        MappingTarget::Tempo => json!({ "control": "tempo" }),
    }
}

fn get_live_setup(ctx: &mut Ctx, _: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let mappings: Vec<Value> = p
        .midi_mappings
        .iter()
        .map(|m| {
            json!({
                "id": m.id,
                "cc": m.cc,
                "channel": m.channel.map(|c| c + 1),
                "target": target_json(p, &m.target),
                "min": m.min,
                "max": m.max,
            })
        })
        .collect();
    let takes: Vec<Value> = p
        .clips
        .iter()
        .filter(|c| !c.takes.is_empty())
        .map(|c| {
            json!({
                "clip": c.id,
                "name": c.name,
                "track": c.track,
                "active_take": c.active_take,
                "takes": c.takes.iter().map(|t| {
                    let notes = match &t.content {
                        ClipContent::Midi { notes } => Some(notes.len()),
                        ClipContent::Audio { .. } => None,
                    };
                    let mut v = json!({ "id": t.id, "name": t.name, "notes": notes });
                    // A comp says which take plays where (beats from the clip's start).
                    if !t.comp.is_empty() {
                        let name = |id| c.takes.iter().find(|x| x.id == id).map(|x| x.name.clone());
                        v["comp"] = t.comp.iter().map(|s| json!({
                            "take": s.take, "take_name": name(s.take), "start": s.start, "end": s.end,
                        })).collect::<Vec<_>>().into();
                    }
                    v
                }).collect::<Vec<_>>(),
            })
        })
        .collect();
    let armed: Vec<Value> = p
        .tracks
        .iter()
        .filter(|t| t.armed)
        .map(|t| json!({ "id": t.id, "name": t.name, "kind": t.kind }))
        .collect();
    let capture_notes = ctx.host.as_mut().and_then(|h| h.capture_notes());
    Ok(json!({
        "metronome": p.metronome,
        "mappings": mappings,
        "armed_tracks": armed,
        "clips_with_takes": takes,
        "capture_notes": capture_notes,
    }))
}

fn capture_midi(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let track = match a.get("track") {
        None | Some(Value::Null) => None,
        Some(_) => Some(resolve::track_arg(ctx.session.project(), a, "track")?),
    };
    let start = match args::opt_f64(a, "start")? {
        Some(s) if !(s.is_finite() && s >= 0.0) => return Err("start: a beat >= 0".into()),
        s => s,
    };
    let host = ctx
        .host
        .as_mut()
        .ok_or("no live input here: this MCP server is not running inside the studio")?;
    let cap = host.capture_midi(track, start)?.ok_or(
        "nothing to capture: no notes were played live since the last capture or recording",
    )?;
    let outcomes = crate::plan::run(ctx, cap.commands)?;
    let created: Vec<_> = outcomes.into_iter().flat_map(|o| o.created).collect();
    let mut detail = cap.detail;
    detail["created"] = json!(created);
    let actor = ctx.actor.clone();
    ctx.session.note_event(
        &actor,
        studio_core::Source::Mcp,
        "recording",
        detail.clone(),
    );
    Ok(reply(
        ctx,
        json!({
            "created": created,
            "start": detail["start"],
            "end": detail["end"],
            "placed": detail["placed"],
            "notes": detail["midi"]["notes"],
            "tracks": detail["midi"]["tracks"],
        }),
    ))
}

fn set_metronome(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let mut m = ctx.session.project().metronome.clone();
    if let Some(v) = args::opt_bool(a, "enabled")? {
        m.enabled = v;
    }
    if let Some(v) = args::opt_f64(a, "volume_db")? {
        m.volume_db = args::in_range("volume_db", v, -60.0, 6.0)? as f32;
    }
    if let Some(v) = args::opt_bool(a, "accent")? {
        m.accent = v;
    }
    if let Some(v) = args::opt_str(a, "sound")? {
        m.sound = match v {
            "click" => ClickSound::Click,
            "beep" => ClickSound::Beep,
            "wood" => ClickSound::Wood,
            other => return Err(format!("sound is click, beep or wood, not {other:?}")),
        };
    }
    if let Some(v) = args::opt_u64(a, "count_in_bars")? {
        m.count_in_bars = args::in_range("count_in_bars", v as f64, 0.0, 8.0)? as u8;
    }
    if let Some(v) = args::opt_bool(a, "only_while_recording")? {
        m.only_while_recording = v;
    }
    match a.get("cue_output") {
        None => {}
        Some(Value::Null) => m.output = ClickOutput::Master,
        Some(_) => {
            let first = args::u64(a, "cue_output")?;
            m.output = ClickOutput::Cue {
                first: args::in_range("cue_output", first as f64, 0.0, 62.0)? as u16,
            };
        }
    }
    crate::plan::run(ctx, vec![Command::SetMetronome { metronome: m }])?;
    Ok(reply(
        ctx,
        json!({ "metronome": ctx.session.project().metronome }),
    ))
}

fn map_controller(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let cc = args::in_range("cc", args::u64(a, "cc")? as f64, 0.0, 127.0)? as u8;
    let channel = match args::opt_u64(a, "channel")? {
        Some(c) => Some(args::in_range("channel", c as f64, 1.0, 16.0)? as u8 - 1),
        None => None,
    };
    let track = || resolve::track_arg(p, a, "track");
    let target = match args::str(a, "control")? {
        "param" => {
            let device = resolve::device_arg(p, a, "device")?;
            let param = args::str(a, "param")?.to_string();
            let kind = &p.device(device).ok_or("no such device")?.kind;
            if let Some(info) = studio_engine::device_info(kind) {
                if !info.params.iter().any(|x| x.id == param) {
                    let ids: Vec<_> = info.params.iter().map(|x| x.id).collect();
                    return Err(format!(
                        "{kind} has no param {param:?}; params: {}",
                        ids.join(", ")
                    ));
                }
            }
            MappingTarget::Param { device, param }
        }
        "bypass" => MappingTarget::Bypass {
            device: resolve::device_arg(p, a, "device")?,
        },
        "volume" => MappingTarget::TrackVolume { track: track()? },
        "pan" => MappingTarget::TrackPan { track: track()? },
        "mute" => MappingTarget::TrackMute { track: track()? },
        "solo" => MappingTarget::TrackSolo { track: track()? },
        "arm" => MappingTarget::TrackArmed { track: track()? },
        "master_volume" => MappingTarget::MasterVolume,
        "tempo" => MappingTarget::Tempo,
        other => return Err(format!("unknown control {other:?}")),
    };
    let unit = |k: &str| -> Result<Option<f32>, String> {
        Ok(match args::opt_f64(a, k)? {
            Some(v) => Some(args::in_range(k, v, 0.0, 1.0)? as f32),
            None => None,
        })
    };
    let (min, max) = (unit("min")?, unit("max")?);
    let mut plan = Plan::new(ctx);
    let out = plan.push(Command::AddMidiMapping {
        channel,
        cc,
        target,
        min,
        max,
    })?;
    plan.commit(ctx)?;
    let setup = get_live_setup(ctx, &Value::Null)?;
    Ok(reply(
        ctx,
        json!({ "mapping": out.created.first(), "setup": setup["mappings"] }),
    ))
}

fn remove_mapping(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let mapping = args::u64(a, "mapping")?;
    crate::plan::run(ctx, vec![Command::RemoveMidiMapping { mapping }])?;
    Ok(reply(ctx, json!({ "removed": mapping })))
}

fn choose_take(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let clip_id = resolve::clip_arg(p, a, "clip")?;
    let clip = p.clip(clip_id).ok_or("no such clip")?;
    if clip.takes.is_empty() {
        return Err(format!("clip {:?} has no takes", clip.name));
    }
    let v = a.get("take").ok_or("missing argument `take`")?;
    let take = clip
        .takes
        .iter()
        .find(|t| v.as_u64() == Some(t.id))
        .or_else(|| {
            v.as_str()
                .and_then(|s| clip.takes.iter().find(|t| t.name.eq_ignore_ascii_case(s)))
        })
        .or_else(|| {
            v.as_u64()
                .filter(|n| *n >= 1)
                .and_then(|n| clip.takes.get(n as usize - 1))
        })
        .ok_or_else(|| {
            let names: Vec<_> = clip.takes.iter().map(|t| t.name.as_str()).collect();
            format!("no take {v}; takes: {}", names.join(", "))
        })?
        .id;
    let cmd = if args::bool_or(a, "delete", false)? {
        Command::RemoveTake {
            clip: clip_id,
            take,
        }
    } else {
        Command::SelectTake {
            clip: clip_id,
            take,
        }
    };
    crate::plan::run(ctx, vec![cmd])?;
    let c = ctx.session.project().clip(clip_id);
    Ok(reply(
        ctx,
        json!({
            "clip": clip_id,
            "active_take": c.and_then(|c| c.active_take),
            "takes": c.map(|c| c.takes.iter().map(|t| json!({ "id": t.id, "name": t.name })).collect::<Vec<_>>()),
        }),
    ))
}

fn read_recordings(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let limit = args::opt_u64(a, "limit")?.unwrap_or(20) as usize;
    let entries = studio_log::read_all(&ctx.data_dir.join("actions.jsonl")).unwrap_or_default();
    let recs: Vec<Value> = entries
        .iter()
        .filter_map(|e| match &e.action {
            studio_core::Action::Event { what, detail } if what == "recording" => Some(json!({
                "seq": e.seq,
                "at_ms": e.at_ms,
                "actor": e.actor,
                "detail": detail,
            })),
            _ => None,
        })
        .collect();
    let start = recs.len().saturating_sub(limit);
    Ok(json!({ "recordings": recs[start..] }))
}

#[cfg(test)]
mod tests {
    use crate::testing::Studio;
    use serde_json::json;
    use studio_core::{Actor, Command, NoteSpec, RecordMode, Source};

    #[test]
    fn metronome_mappings_and_takes_round_trip_through_the_tools() {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Keys", "instrument": "basic" }),
        );
        let m = s.ok(
            "set_metronome",
            json!({ "enabled": true, "sound": "wood", "count_in_bars": 2, "cue_output": 2 }),
        );
        assert_eq!(m["metronome"]["sound"], "wood");
        assert!(s
            .call("set_metronome", json!({ "sound": "cowbell" }))
            .is_err());

        let out = s.ok(
            "map_controller",
            json!({ "cc": 74, "channel": 1, "control": "param", "device": "Keys", "param": "cutoff" }),
        );
        assert_eq!(out["setup"][0]["target"]["param"], "cutoff");
        assert_eq!(out["setup"][0]["channel"], 1);
        assert!(s
            .call(
                "map_controller",
                json!({ "cc": 74, "control": "param", "device": "Keys", "param": "nope" })
            )
            .unwrap_err()
            .contains("params:"));
        s.ok(
            "map_controller",
            json!({ "cc": 7, "control": "volume", "track": "Keys" }),
        );
        let setup = s.ok("get_live_setup", json!({}));
        assert_eq!(setup["mappings"].as_array().unwrap().len(), 2);
        let id = setup["mappings"][1]["id"].clone();
        s.ok("remove_mapping", json!({ "mapping": id }));
        assert_eq!(s.project().midi_mappings.len(), 1);

        // A loop recording with two passes, then pick the first.
        let t = s.project().tracks[0].id;
        let n = |pitch| NoteSpec {
            pitch,
            start: 0.0,
            length: 1.0,
            velocity: 0.8,
        };
        s.session
            .execute(
                &Actor::human(),
                Source::Ui,
                Command::RecordMidi {
                    track: t,
                    start: 0.0,
                    length: 4.0,
                    mode: RecordMode::Overdub,
                    takes: vec![vec![n(60)], vec![n(62), n(64)]],
                },
            )
            .unwrap();
        let setup = s.ok("get_live_setup", json!({}));
        let c = &setup["clips_with_takes"][0];
        assert_eq!(c["takes"][1]["notes"], 2);
        // A comp lists where each take plays.
        let comped = s.ok(
            "comp_takes",
            json!({ "clip": c["clip"], "segments": [{ "take": 1, "start": 0, "end": 2 }, { "take": 2, "start": 2, "end": 4 }] }),
        );
        assert_eq!(comped["clips"][0]["comp"][1]["take"], "Take 2");
        let setup = s.ok("get_live_setup", json!({}));
        let comp = &setup["clips_with_takes"][0]["takes"][2];
        assert_eq!(comp["name"], "Comp");
        assert_eq!(comp["comp"][0]["take_name"], "Take 1");
        assert_eq!(comp["comp"][1]["end"], 4.0);
        assert!(setup["clips_with_takes"][0]["takes"][0]
            .get("comp")
            .is_none());
        let c = &setup["clips_with_takes"][0];
        let clip = c["clip"].clone();
        let out = s.ok("choose_take", json!({ "clip": clip, "take": 1 }));
        assert_eq!(out["active_take"], c["takes"][0]["id"]);
        s.ok(
            "choose_take",
            json!({ "clip": clip, "take": "take 2", "delete": true }),
        );
        assert_eq!(s.project().clips[0].takes.len(), 2, "take 1 and the comp");
        assert_eq!(s.ok("read_recordings", json!({}))["recordings"], json!([]));
        std::fs::create_dir_all(&s.data_dir).unwrap();
        let mut log = studio_log::ActionLog::open(s.data_dir.join("actions.jsonl")).unwrap();
        use studio_core::ActionSink;
        log.record(
            &Actor::human(),
            Source::Ui,
            &studio_core::Action::Event {
                what: "recording".into(),
                detail: json!({ "midi": { "notes": 3 } }),
            },
            s.project(),
        );
        drop(log);
        let r = s.ok("read_recordings", json!({}));
        assert_eq!(r["recordings"][0]["detail"]["midi"]["notes"], 3);
    }

    #[test]
    fn capture_midi_runs_what_the_studio_captured_as_one_undo_step() {
        use crate::testing::FakeHost;
        let mut s = Studio::new();
        assert!(s.call("capture_midi", json!({})).is_err(), "no live input");
        let t = s.ok(
            "create_track",
            json!({ "name": "Keys", "instrument": "basic" }),
        )["track"]
            .as_u64()
            .unwrap();
        s.host = Some(FakeHost::default());
        assert!(s
            .call("capture_midi", json!({}))
            .unwrap_err()
            .contains("nothing to capture"));
        assert_eq!(s.ok("get_live_setup", json!({}))["capture_notes"], 0);
        let note = NoteSpec {
            pitch: 60,
            start: 0.5,
            length: 1.0,
            velocity: 0.8,
        };
        s.host.as_mut().unwrap().capture = Some(crate::CapturedMidi {
            commands: vec![Command::RecordMidi {
                track: t,
                start: 4.0,
                length: 4.0,
                mode: RecordMode::Overdub,
                takes: vec![vec![note]],
            }],
            detail: json!({ "capture": true, "start": 4.0, "end": 8.0, "midi": { "notes": 1, "tracks": [t] } }),
        });
        let out = s.ok("capture_midi", json!({ "track": "Keys", "start": 4 }));
        assert_eq!(out["notes"], 1);
        assert_eq!(s.host.as_ref().unwrap().captures[1], (Some(t), Some(4.0)));
        assert_eq!(s.project().clips[0].start, 4.0);
        s.session.undo(&Actor::human(), Source::Ui);
        assert!(s.project().clips.is_empty());
        assert!(s.call("capture_midi", json!({ "start": -1 })).is_err());
    }
}
