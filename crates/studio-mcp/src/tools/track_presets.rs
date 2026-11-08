//! Track presets: a whole track saved to add again in any project — its instrument and effects,
//! fader, pan, sends (to returns by name) and, as a track template, its clips. Saving and
//! deleting touch files only; adding one is one undoable step.

use crate::notation::{beats_per_bar, position_arg};
use crate::plan::{self, reply};
use crate::{args, resolve, Ctx, Tool};
use serde_json::{json, Value};
use studio_core::Source;
use studio_files::track_presets::{track_commands, track_preset_of, TrackPreset, TrackPresetStore};

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "save_track_preset",
            description: "Save a track (id or name) as a track preset: its kind, colour, instrument and effects with their settings, fader, pan and sends (to returns, by name); with `keep_clips` its clips too, as a track template. Groups are not saved. Refused if the name exists unless `overwrite`.",
            input_schema: || json!({ "type": "object", "properties": {
                "track": { "type": ["integer", "string"] },
                "name": { "type": "string" },
                "tags": { "type": "array", "items": { "type": "string" } },
                "category": { "type": "string" },
                "keep_clips": { "type": "boolean", "description": "Save the track's clips too (default false)" },
                "overwrite": { "type": "boolean" },
            }, "required": ["track", "name"] }),
            call: save_track_preset,
        },
        Tool {
            name: "list_track_presets",
            description: "The saved track presets: name, tags, category, track kind, instrument, effects and how many clips each holds. Filter by `query` (words in the name, tags, category or device kinds).",
            input_schema: || json!({ "type": "object", "properties": { "query": { "type": "string" } } }),
            call: list_track_presets,
        },
        Tool {
            name: "add_track_from_preset",
            description: "Add a new track from a track preset (name), in one undoable step: its instrument, effects, mixer and sends (to the returns of the same names here), and its clips (if it kept any) from `at` (beats or \"bar.beat\", default the start). `index` places the track (default last). Answers the new track's id.",
            input_schema: || json!({ "type": "object", "properties": {
                "preset": { "type": "string" },
                "index": { "type": "integer", "minimum": 0 },
                "at": { "type": ["number", "string"] },
            }, "required": ["preset"] }),
            call: add_track_from_preset,
        },
        Tool {
            name: "delete_track_preset",
            description: "Delete a saved track preset by name. Touches the preset file only, not the project.",
            input_schema: || json!({ "type": "object", "properties": { "name": { "type": "string" } }, "required": ["name"] }),
            call: delete_track_preset,
        },
    ]
}

fn store(ctx: &Ctx) -> TrackPresetStore {
    TrackPresetStore::new(&ctx.data_dir)
}

fn err(e: studio_files::Error) -> String {
    match e {
        studio_files::Error::Invalid { reason, .. } => reason,
        e => e.to_string(),
    }
}

fn summary(t: &TrackPreset) -> Value {
    json!({
        "name": t.name,
        "tags": t.tags,
        "category": t.category,
        "kind": t.kind,
        "track_name": t.track_name,
        "instrument": t.chain.instrument.as_ref().map(|d| d.kind.clone()),
        "effects": t.chain.effects.iter().map(|d| d.kind.clone()).collect::<Vec<_>>(),
        "sends": t.sends.iter().map(|s| s.target.clone()).collect::<Vec<_>>(),
        "clips": t.clips.len(),
    })
}

fn save_track_preset(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let track = resolve::track_arg(p, a, "track")?;
    let tags = args::opt::<Vec<String>>(a, "tags")?.unwrap_or_default();
    let preset = track_preset_of(
        p,
        track,
        args::str(a, "name")?,
        &tags,
        args::opt_str(a, "category")?.unwrap_or(""),
        args::bool_or(a, "keep_clips", false)?,
    )?;
    let overwrite = args::bool_or(a, "overwrite", false)?;
    let saved = store(ctx).save(preset, overwrite).map_err(err)?;
    Ok(json!({ "saved": summary(&saved) }))
}

fn list_track_presets(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let words: Vec<String> = args::opt_str(a, "query")?
        .map(|q| q.split_whitespace().map(str::to_lowercase).collect())
        .unwrap_or_default();
    let all: Vec<Value> = store(ctx)
        .list()
        .iter()
        .map(summary)
        .filter(|s| {
            let hay = s.to_string().to_lowercase();
            words.iter().all(|w| hay.contains(w))
        })
        .collect();
    Ok(json!({ "presets": all }))
}

fn find(ctx: &Ctx, name: &str) -> Result<TrackPreset, String> {
    let st = store(ctx);
    if let Some(t) = st.get(name) {
        return Ok(t);
    }
    let all = st.list();
    let n = name.trim().to_lowercase();
    let hits: Vec<&TrackPreset> = all
        .iter()
        .filter(|t| t.name.to_lowercase().contains(&n))
        .collect();
    match hits.as_slice() {
        [one] => Ok((*one).clone()),
        [] => Err(format!(
            "no track preset {name:?} (saved: {})",
            all.iter()
                .map(|t| t.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        )),
        many => Err(format!(
            "{} track presets match {name:?}: {}",
            many.len(),
            many.iter()
                .map(|t| t.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}

fn add_track_from_preset(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let preset = find(ctx, args::str(a, "preset")?)?;
    let p = ctx.session.project();
    let at = position_arg(a, "at", beats_per_bar(p.time_signature))?.unwrap_or(0.0);
    let index = args::opt_u64(a, "index")?.map(|i| i as usize);
    let (cmds, track) = track_commands(p, &preset, index, at)?;
    plan::run(ctx, cmds)?;
    let actor = ctx.actor.clone();
    ctx.session.note_event(
        &actor,
        Source::Mcp,
        "track_preset_load",
        json!({ "track": track, "preset": preset.name }),
    );
    Ok(reply(
        ctx,
        json!({ "track": track, "preset": preset.name, "clips": preset.clips.len() }),
    ))
}

fn delete_track_preset(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let name = args::str(a, "name")?;
    store(ctx).delete(name).map_err(err)?;
    Ok(json!({ "deleted": name }))
}

#[cfg(test)]
mod tests {
    use crate::testing::Studio;
    use serde_json::json;

    #[test]
    fn a_track_saved_with_its_clips_comes_back_in_another_place() {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Bass", "instrument": "synth.basic" }),
        );
        s.ok(
            "add_clip",
            json!({ "track": "Bass", "start": 4, "length": 4, "notes": "C2:2 G2:2" }),
        );
        let v = s.ok(
            "save_track_preset",
            json!({ "track": "Bass", "name": "Dub Bass", "tags": ["bass"], "keep_clips": true }),
        );
        assert_eq!(v["saved"]["clips"], 1);
        assert!(s
            .call(
                "save_track_preset",
                json!({ "track": "Bass", "name": "dub bass" })
            )
            .unwrap_err()
            .contains("exists"));
        let list = s.ok("list_track_presets", json!({ "query": "basic" }));
        assert_eq!(list["presets"].as_array().unwrap().len(), 1);
        let v = s.ok(
            "add_track_from_preset",
            json!({ "preset": "dub", "at": "5.1", "index": 0 }),
        );
        let track = v["track"].as_u64().unwrap();
        let p = s.project();
        assert_eq!(p.tracks[0].id, track, "placed first");
        assert_eq!(p.tracks[0].instrument.as_ref().unwrap().kind, "synth.basic");
        let clip = p.clips.iter().find(|c| c.track == track).unwrap();
        assert_eq!(clip.start, 16.0, "bar 5, as asked");
        s.ok("delete_track_preset", json!({ "name": "Dub Bass" }));
        assert!(s
            .call("add_track_from_preset", json!({ "preset": "Dub Bass" }))
            .is_err());
    }
}
