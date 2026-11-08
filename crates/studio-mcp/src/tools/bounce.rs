//! Bounce in place: tracks rendered over a span onto a new audio track, one undoable step
//! ([`studio_core::Command::BounceToTrack`]). The audio goes to `<data>/samples/bounces`.

use crate::plan::reply;
use crate::{args, resolve, Ctx, Tool};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use studio_core::{Id, Source};
use studio_files::bounce_in_place::{bounce_in_place, Request};

pub fn tools() -> Vec<Tool> {
    vec![Tool {
        name: "bounce_in_place",
        description: "Bounce in place, as one undoable step: render `tracks` (ids or names) soloed, through their effects, faders, pans and group buses (sends to returns included) but without the master chain, from `from_beats` to `to_beats` plus `tail_seconds` (0..60, default 0) for releases, into a WAV in <data>/samples/bounces; then add a new audio track right after the last of them (after its whole group) holding that audio as one clip at `from_beats`. `mute_sources: true` mutes the tracks so the song sounds the same; `name` default \"<track> bounce\" (\"Bounce\" for several). Use it to commit a synth part to audio, print effects, or free CPU. Returns the new track and clip ids, the file, its seconds and peak_db.",
        input_schema: || json!({ "type": "object", "properties": {
            "tracks": { "type": "array", "items": { "type": ["integer", "string"] }, "description": "Track ids or names" },
            "from_beats": { "type": "number", "description": "Start of the span, beats (>= 0)" },
            "to_beats": { "type": "number", "description": "End of the span, beats (after from_beats)" },
            "tail_seconds": { "type": "number", "description": "Release tail after to_beats, 0..60, default 0" },
            "mute_sources": { "type": "boolean", "description": "Mute the bounced tracks; default false" },
            "name": { "type": "string", "description": "The new track's name" },
        }, "required": ["tracks", "from_beats", "to_beats"] }),
        call: bounce_in_place_tool,
    }]
}

/// Where audio clips' relative sample paths resolve, as the studio's engine resolves them.
fn sample_dir(ctx: &Ctx) -> PathBuf {
    ctx.host
        .as_ref()
        .and_then(|h| h.project_file())
        .and_then(|f| f.parent().map(Path::to_path_buf))
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or_else(|| ctx.data_dir.join("projects"))
}

fn bounce_in_place_tool(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let list = a
        .get("tracks")
        .and_then(Value::as_array)
        .ok_or("`tracks` is a list of track ids or names")?;
    let mut tracks: Vec<Id> = Vec::new();
    for v in list {
        let id = resolve::track(p, v)?;
        if !tracks.contains(&id) {
            tracks.push(id);
        }
    }
    if tracks.is_empty() {
        return Err("`tracks` is empty".into());
    }
    let req = Request {
        tracks,
        from_beats: args::f64(a, "from_beats")?,
        to_beats: args::f64(a, "to_beats")?,
        tail_seconds: args::in_range(
            "tail_seconds",
            args::f64_or(a, "tail_seconds", 0.0)?,
            0.0,
            studio_engine::MAX_BOUNCE_TAIL_SECONDS,
        )?,
        mute_sources: args::bool_or(a, "mute_sources", false)?,
        name: args::opt_str(a, "name")?
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .map(String::from),
    };
    let b = bounce_in_place(p, &req, &ctx.data_dir, Some(sample_dir(ctx)))
        .map_err(|e| e.to_string())?;
    let actor = ctx.actor.clone();
    let out = match ctx.session.execute(&actor, Source::Mcp, b.command) {
        Ok(out) => out,
        Err(e) => {
            let _ = std::fs::remove_file(&b.path);
            return Err(e.to_string());
        }
    };
    let (track, clip) = (out.created[0], out.created[1]);
    let name = ctx.session.project().track(track).map(|t| t.name.clone());
    Ok(reply(
        ctx,
        json!({
            "track": track,
            "name": name,
            "clip": clip,
            "path": b.path,
            "seconds": b.seconds,
            "peak_db": b.peak_db,
            "muted": if req.mute_sources { json!(req.tracks) } else { json!([]) },
        }),
    ))
}

#[cfg(test)]
mod tests {
    use crate::testing::Studio;
    use serde_json::json;
    use studio_core::TrackKind;

    #[test]
    fn bounces_a_track_to_audio_and_undoes() {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Lead", "instrument": "basic", "notes": "C4 E4 G4" }),
        );
        s.ok(
            "create_track",
            json!({ "name": "Bass", "instrument": "basic", "notes": "C2" }),
        );
        let r = s.ok(
            "bounce_in_place",
            json!({ "tracks": ["Lead"], "from_beats": 0, "to_beats": 4, "tail_seconds": 0.5, "mute_sources": true }),
        );
        assert!(r["peak_db"].as_f64().unwrap() > -40.0, "{r}");
        assert!((r["seconds"].as_f64().unwrap() - 2.5).abs() < 1e-3, "{r}");
        assert_eq!(r["name"], "Lead bounce");
        let p = s.project();
        let names: Vec<&str> = p.tracks.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["Lead", "Lead bounce", "Bass"]);
        assert_eq!(p.tracks[1].kind, TrackKind::Audio);
        assert!(p.tracks[0].mute && !p.tracks[2].mute);
        let path = std::path::PathBuf::from(r["path"].as_str().unwrap());
        assert!(path.exists() && path.to_string_lossy().contains("samples/bounces"));

        s.ok("undo", json!({}));
        assert_eq!(s.project().tracks.len(), 2);
        assert!(!s.project().tracks[0].mute);

        for bad in [
            json!({ "tracks": [], "from_beats": 0, "to_beats": 4 }),
            json!({ "tracks": ["Nope"], "from_beats": 0, "to_beats": 4 }),
            json!({ "tracks": ["Lead"], "from_beats": 4, "to_beats": 4 }),
            json!({ "tracks": ["Lead"], "from_beats": 0 }),
            json!({ "tracks": ["Lead"], "from_beats": 0, "to_beats": 4, "tail_seconds": 99 }),
        ] {
            assert!(s.call("bounce_in_place", bad.clone()).is_err(), "{bad}");
        }
        assert_eq!(s.project().tracks.len(), 2);
    }
}
