//! Reading the project and changing it through commands.

use crate::{args, Ctx, Tool};
use serde_json::{json, Value};
use studio_core::{Command, Source};

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "get_project",
            description: "The whole project: tempo, tracks (with instrument, effects, volume, pan), clips with their notes, master bus. Ids in it are what commands take.",
            input_schema: || json!({ "type": "object", "properties": {} }),
            call: get_project,
        },
        Tool {
            name: "execute",
            description: COMMANDS_DOC,
            input_schema: || json!({
                "type": "object",
                "properties": {
                    "commands": { "type": "array", "items": { "type": "object", "properties": { "type": { "type": "string" } }, "required": ["type"] } }
                },
                "required": ["commands"]
            }),
            call: execute,
        },
        Tool {
            name: "undo",
            description: "Undo the newest change. It is undone when it is yours; the human's or another agent's is refused unless `force: true` (undo_history shows whose each step is).",
            input_schema: || json!({ "type": "object", "properties": {
                "force": { "type": "boolean", "description": "Undo the newest step even when another actor made it" }
            } }),
            call: undo,
        },
        Tool {
            name: "redo",
            description: "Redo the next undone change. It is redone when it is yours; the human's or another agent's is refused unless `force: true` (undo_history shows whose each step is).",
            input_schema: || json!({ "type": "object", "properties": {
                "force": { "type": "boolean", "description": "Redo the next step even when another actor made it" }
            } }),
            call: redo,
        },
    ]
}

/// Undoes the newest step unless another actor made it and `force` is not set.
fn undo(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let force = args::bool_or(a, "force", false)?;
    let history = ctx.session.history();
    if let Some(step) = history
        .position
        .checked_sub(1)
        .and_then(|i| history.steps.get(i))
    {
        if !force && (step.actor.kind != ctx.actor.kind || step.actor.name != ctx.actor.name) {
            return Err(format!(
                "the newest step is \"{}\" by {}; not undone. undo_history shows the steps; pass force: true to undo another actor's step",
                step.label, step.actor.name
            ));
        }
    }
    let undone = ctx.session.undo(&ctx.actor.clone(), Source::Mcp);
    Ok(json!({ "undone": undone }))
}

/// Redoes the next undone step unless another actor made it and `force` is not set.
fn redo(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let force = args::bool_or(a, "force", false)?;
    let history = ctx.session.history();
    if let Some(step) = history.steps.get(history.position) {
        if !force && (step.actor.kind != ctx.actor.kind || step.actor.name != ctx.actor.name) {
            return Err(format!(
                "the next step to redo is \"{}\" by {}; not redone. undo_history shows the steps; pass force: true to redo another actor's step",
                step.label, step.actor.name
            ));
        }
    }
    let redone = ctx.session.redo(&ctx.actor.clone(), Source::Mcp);
    Ok(json!({ "redone": redone }))
}

/// Rewrites the note velocities of raw commands to studio-core's 0..1 scale (see
/// [`crate::notation::velocity_value`]), for every command that carries absolute velocities:
/// `add_notes`/`set_notes` notes, `update_note` and `record_midi` takes. Values that are not
/// numbers are left as they are, so deserialisation reports them.
fn normalize_velocities(commands: &mut Value) -> Result<(), String> {
    let Some(list) = commands.as_array_mut() else {
        return Ok(());
    };
    for (i, command) in list.iter_mut().enumerate() {
        let Some(cmd) = command.as_object_mut() else {
            continue;
        };
        let ty = cmd
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let at = |what: &str| format!("commands[{i}] {ty}: {what}");
        match ty.as_str() {
            "add_notes" | "set_notes" => {
                if let Some(notes) = cmd.get_mut("notes").and_then(Value::as_array_mut) {
                    for (j, note) in notes.iter_mut().enumerate() {
                        if let Some(v) = note.get_mut("velocity") {
                            normalize_velocity(v)
                                .map_err(|e| at(&format!("notes[{j}].velocity: {e}")))?;
                        }
                    }
                }
            }
            "update_note" => {
                if let Some(v) = cmd.get_mut("velocity") {
                    normalize_velocity(v).map_err(|e| at(&format!("velocity: {e}")))?;
                }
            }
            "record_midi" => {
                if let Some(takes) = cmd.get_mut("takes").and_then(Value::as_array_mut) {
                    for (k, take) in takes.iter_mut().enumerate() {
                        if let Some(notes) = take.as_array_mut() {
                            for (j, note) in notes.iter_mut().enumerate() {
                                if let Some(v) = note.get_mut("velocity") {
                                    normalize_velocity(v).map_err(|e| {
                                        at(&format!("takes[{k}][{j}].velocity: {e}"))
                                    })?;
                                }
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }
    Ok(())
}

fn normalize_velocity(v: &mut Value) -> Result<(), String> {
    let Some(n) = v.as_f64() else {
        return Ok(());
    };
    let vel = crate::notation::velocity_value(n)?;
    *v = serde_json::to_value(vel).map_err(|e| e.to_string())?;
    Ok(())
}

fn get_project(ctx: &mut Ctx, _: &Value) -> Result<Value, String> {
    let mut v = serde_json::to_value(ctx.session.project()).map_err(|e| e.to_string())?;
    v["revision"] = json!(ctx.session.revision());
    Ok(v)
}

fn execute(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    // Note velocities come in as studio-core wants them (0..1), but a raw command may name a
    // MIDI velocity (1..127) as every note tool does: normalize those first.
    let mut raw = a.get("commands").cloned().unwrap_or(Value::Null);
    normalize_velocities(&mut raw).map_err(|e| format!("bad commands: {e}"))?;
    let commands: Vec<Command> =
        serde_json::from_value(raw).map_err(|e| format!("bad commands: {e}"))?;
    studio_engine::check_device_kinds(&commands)?;
    let actor = ctx.actor.clone();
    let outcomes = ctx
        .session
        .execute_batch(&actor, Source::Mcp, commands)
        .map_err(|e| e.to_string())?;
    Ok(json!({ "outcomes": outcomes, "revision": ctx.session.revision() }))
}

const COMMANDS_DOC: &str = "Apply commands to the project, as one undoable step (all or nothing). Each command is an object with \"type\" and its fields. Note velocities are 0..1 or MIDI 1..127 (above 1 is divided by 127). \
Beats are quarter notes; ids come from get_project or from the \"created\" ids in the outcomes. Types: \
set_project_name{name}, set_tempo{bpm}, set_time_signature{numerator,denominator}, set_loop_region{region:[start,end]|null}, \
add_marker{beat,name?,color?} (a marker starts an arrangement section that runs to the next), move_marker{marker,beat}, rename_marker{marker,name}, set_marker_color{marker,color:\"\" for the theme's}, remove_marker{marker}, \
add_track{name,kind:\"instrument\"|\"audio\"|\"return\" (an effect bus other tracks send to),color?,index?}, remove_track{track}, rename_track{track,name}, set_track_color{track,color}, move_track{track,index}, \
set_track_volume{track,volume_db}, set_track_pan{track,pan:-1..1}, set_track_mute{track,mute}, set_track_solo{track,solo}, set_track_armed{track,armed}, set_send{track,target:a return or group track,level_db,pre_fader}, remove_send{track,target}, set_master_volume{volume_db} (after the master effects, so a master limiter does not catch it), \
set_instrument{track,kind,name?}, add_effect{track:id|null for master,kind,name?,index?}, remove_device{device}, move_effect{device,index}, move_effect_to_track{device,track:id|null for master,index} (keeps params, bypass, sidechain), \
set_param{device,param,value}, set_params{device,params:{id:value}}, set_bypass{device,bypass}, set_device_data{device,key,value:\"\" removes} (e.g. key \"sample\" = WAV path for synth.sampler), \
add_midi_clip{track,start,length,name?}, add_audio_clip{track,start,length,source,name?}, move_clip{clip,start,track?}, resize_clip{clip,length}, rename_clip{clip,name}, duplicate_clip{clip,start?}, remove_clip{clip}, \
add_notes{clip,notes:[{pitch,start,length,velocity?}]}, update_note{clip,note,pitch?,start?,length?,velocity?}, remove_notes{clip,notes:[ids]}, set_notes{clip,notes:[...]}, \
select_take{clip,take}, remove_take{clip,take} (a loop recording's passes are a clip's \"takes\"), comp_takes{clip,segments:[{take,start,end}]} (beats from the clip's start), rename_take{clip,take,name}, flatten_takes{clip} (keep what plays, drop the takes), \
add_midi_mapping{cc,channel?:0..15|null,target:{type:\"param\",device,param}|{type:\"bypass\",device}|{type:\"track_volume\"|\"track_pan\"|\"track_mute\"|\"track_solo\"|\"track_armed\",track}|{type:\"master_volume\"}|{type:\"tempo\"},min?:0..1,max?:0..1}, remove_midi_mapping{mapping}, \
set_metronome{metronome:{enabled,volume_db,accent,sound:\"click\"|\"beep\"|\"wood\",output:{type:\"master\"}|{type:\"cue\",first},count_in_bars,only_while_recording}}. \
Note starts are relative to the clip. Device kinds and their params: list_devices.";

#[cfg(test)]
mod tests {
    use crate::testing::Studio;
    use serde_json::json;
    use studio_core::{Actor, Command, Source};

    #[test]
    fn undo_refuses_a_human_step_unless_forced() {
        let mut s = Studio::new();
        let track = s.ok(
            "create_track",
            json!({ "name": "Lead", "instrument": "synth.basic" }),
        )["track"]
            .as_u64()
            .unwrap();
        // The human renames the track after the agent's step: the newest step is the human's.
        s.session
            .execute(
                &Actor::human(),
                Source::Ui,
                Command::RenameTrack {
                    track,
                    name: "Human name".into(),
                },
            )
            .unwrap();
        let before = s.project().clone();
        let position = s.session.history().position;
        let e = s.call("undo", json!({})).unwrap_err();
        assert!(e.contains("Rename track"), "{e}");
        assert!(e.contains("human"), "{e}");
        assert!(e.contains("force"), "{e}");
        assert_eq!(s.session.history().position, position, "nothing was undone");
        assert_eq!(s.project(), &before);
        // With force the human's step goes back, and the agent's own step undoes without it.
        assert_eq!(s.ok("undo", json!({ "force": true }))["undone"], true);
        assert_eq!(s.project().tracks[0].name, "Lead");
        assert_eq!(s.ok("undo", json!({}))["undone"], true);
        assert!(s.project().tracks.is_empty());
    }

    #[test]
    fn undo_refuses_another_agents_step() {
        let mut s = Studio::new();
        s.session
            .execute(
                &Actor::agent("other"),
                Source::Mcp,
                Command::SetTempo { bpm: 90.0 },
            )
            .unwrap();
        let before = s.project().clone();
        let position = s.session.history().position;
        let e = s.call("undo", json!({})).unwrap_err();
        assert!(e.contains("Set tempo"), "{e}");
        assert!(e.contains("other"), "{e}");
        assert!(e.contains("force"), "{e}");
        assert_eq!(s.session.history().position, position);
        assert_eq!(s.project(), &before);
        assert_eq!(s.ok("undo", json!({ "force": true }))["undone"], true);
        assert_ne!(s.project().tempo_bpm, 90.0);
    }

    #[test]
    fn undo_and_redo_answer_false_with_no_history_and_own_steps_work() {
        let mut s = Studio::new();
        assert_eq!(s.ok("undo", json!({}))["undone"], false);
        assert_eq!(s.ok("redo", json!({}))["redone"], false);
        s.ok(
            "execute",
            json!({ "commands": [{ "type": "set_tempo", "bpm": 90.0 }] }),
        );
        assert_eq!(s.ok("undo", json!({}))["undone"], true);
        assert_eq!(s.ok("redo", json!({}))["redone"], true);
        assert_eq!(s.project().tempo_bpm, 90.0);
    }

    #[test]
    fn redo_refuses_another_actors_step_unless_forced() {
        let mut s = Studio::new();
        // The human sets the tempo and undoes it: the next redo step is the human's.
        s.session
            .execute(
                &Actor::human(),
                Source::Ui,
                Command::SetTempo { bpm: 100.0 },
            )
            .unwrap();
        assert!(s.session.undo(&Actor::human(), Source::Ui));
        let before = s.project().clone();
        let position = s.session.history().position;
        let e = s.call("redo", json!({})).unwrap_err();
        assert!(e.contains("Set tempo"), "{e}");
        assert!(e.contains("human"), "{e}");
        assert!(e.contains("force"), "{e}");
        assert_eq!(s.session.history().position, position);
        assert_eq!(s.project(), &before);
        assert_eq!(s.ok("redo", json!({ "force": true }))["redone"], true);
        assert_eq!(s.project().tempo_bpm, 100.0);
        // An agent's own undo can be redone without force.
        s.ok(
            "execute",
            json!({ "commands": [{ "type": "set_tempo", "bpm": 111.0 }] }),
        );
        assert_eq!(s.ok("undo", json!({}))["undone"], true);
        assert_eq!(s.ok("redo", json!({}))["redone"], true);
        assert_eq!(s.project().tempo_bpm, 111.0);
    }
}
