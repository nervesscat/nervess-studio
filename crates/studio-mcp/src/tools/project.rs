//! Reading the project and changing it through commands.

use crate::{Ctx, Tool};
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
            description: "Undo the last change (yours or the human's).",
            input_schema: || json!({ "type": "object", "properties": {} }),
            call: |ctx, _| Ok(json!({ "undone": ctx.session.undo(&ctx.actor.clone(), Source::Mcp) })),
        },
        Tool {
            name: "redo",
            description: "Redo the last undone change.",
            input_schema: || json!({ "type": "object", "properties": {} }),
            call: |ctx, _| Ok(json!({ "redone": ctx.session.redo(&ctx.actor.clone(), Source::Mcp) })),
        },
    ]
}

fn get_project(ctx: &mut Ctx, _: &Value) -> Result<Value, String> {
    let mut v = serde_json::to_value(ctx.session.project()).map_err(|e| e.to_string())?;
    v["revision"] = json!(ctx.session.revision());
    Ok(v)
}

fn execute(ctx: &mut Ctx, args: &Value) -> Result<Value, String> {
    let commands: Vec<Command> =
        serde_json::from_value(args.get("commands").cloned().unwrap_or(Value::Null))
            .map_err(|e| format!("bad commands: {e}"))?;
    studio_engine::check_device_kinds(&commands)?;
    let actor = ctx.actor.clone();
    let outcomes = ctx
        .session
        .execute_batch(&actor, Source::Mcp, commands)
        .map_err(|e| e.to_string())?;
    Ok(json!({ "outcomes": outcomes, "revision": ctx.session.revision() }))
}

const COMMANDS_DOC: &str = "Apply commands to the project, as one undoable step (all or nothing). Each command is an object with \"type\" and its fields. \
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
