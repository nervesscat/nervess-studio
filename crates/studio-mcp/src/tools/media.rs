//! The project's audio files: which ones its clips play, which are missing, where a missing one
//! went (found by name in folders), and relinking clips to it (`RelinkAudio`, one undo step).

use super::files::{data_dir, sample_dir};
use crate::plan::{self, reply};
use crate::{args, Ctx, Tool};
use serde_json::{json, Value};
use std::path::PathBuf;
use studio_core::Command;
use studio_files::media;

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "list_media",
            description: "Every audio file the project plays (audio clips and frozen tracks): {source (as the clips have it), path (resolved), exists, bytes, uses, tracks}, plus `base` (the folder relative sources resolve in) and `missing` (how many are not found). A project with missing files plays silence there: find_missing_media then relink_media.",
            input_schema: || json!({ "type": "object", "properties": {} }),
            call: list_media,
        },
        Tool {
            name: "find_missing_media",
            description: "Look for the project's missing audio files by name (case aside; the same name with another audio extension counts after exact matches) in `folders` and their subfolders (6 levels). Default folders: the project's folder and the one above, <data>/projects, <data>/samples and ~/Music. Returns {folders, found: [{source, candidates (best first)}]}; nothing is changed.",
            input_schema: || json!({ "type": "object", "properties": {
                "folders": { "type": "array", "items": { "type": "string" }, "description": "Absolute folders to search" },
            } }),
            call: find_missing_media,
        },
        Tool {
            name: "relink_media",
            description: "Point every clip playing `from` (a source from list_media) at the file `to` (absolute; stored relative to the project's folder when inside it). With `auto: true` instead, every missing file that find_missing_media finds is relinked to its best candidate. One undo step either way. Returns what was relinked and the missing files left.",
            input_schema: || json!({ "type": "object", "properties": {
                "from": { "type": "string" },
                "to": { "type": "string" },
                "auto": { "type": "boolean" },
                "folders": { "type": "array", "items": { "type": "string" }, "description": "For auto: where to look (default as find_missing_media)" },
            } }),
            call: relink_media,
        },
    ]
}

fn folders_arg(ctx: &Ctx, args: &Value) -> Result<Vec<PathBuf>, String> {
    let given: Option<Vec<String>> = args::opt(args, "folders")?;
    Ok(match given.filter(|f| !f.is_empty()) {
        Some(f) => f.into_iter().map(PathBuf::from).collect(),
        None => media::default_folders(&sample_dir(ctx), &data_dir(ctx)),
    })
}

fn list_media(ctx: &mut Ctx, _: &Value) -> Result<Value, String> {
    let base = sample_dir(ctx);
    let files = media::pool(ctx.session.project(), &base);
    let missing = files.iter().filter(|f| !f.exists).count();
    Ok(json!({ "base": base, "files": files, "missing": missing }))
}

fn missing_sources(ctx: &Ctx) -> Vec<String> {
    media::missing(ctx.session.project(), &sample_dir(ctx))
        .into_iter()
        .map(|m| m.source)
        .collect()
}

fn find_missing_media(ctx: &mut Ctx, args: &Value) -> Result<Value, String> {
    let folders = folders_arg(ctx, args)?;
    let found = media::search(&missing_sources(ctx), &folders);
    Ok(json!({ "folders": folders, "found": found }))
}

fn relink_media(ctx: &mut Ctx, args: &Value) -> Result<Value, String> {
    let base = sample_dir(ctx);
    let mut links: Vec<(String, PathBuf)> = Vec::new();
    if args::bool_or(args, "auto", false)? {
        let folders = folders_arg(ctx, args)?;
        for f in media::search(&missing_sources(ctx), &folders) {
            if let Some(best) = f.candidates.first() {
                links.push((f.source, best.clone()));
            }
        }
    } else {
        let from = args::str(args, "from")?.to_string();
        let to = PathBuf::from(args::str(args, "to")?.trim());
        if !to.is_absolute() {
            return Err("`to` must be an absolute path".into());
        }
        links.push((from, to));
    }
    if let Some((_, to)) = links.iter().find(|(_, to)| !to.is_file()) {
        return Err(format!("{} is not a file", to.display()));
    }
    let relinked: Vec<Value> = links
        .iter()
        .map(|(from, to)| json!({ "from": from, "to": media::source_for(&base, to) }))
        .collect();
    let commands: Vec<Command> = links
        .iter()
        .map(|(from, to)| Command::RelinkAudio {
            from: from.clone(),
            to: media::source_for(&base, to),
        })
        .collect();
    if !commands.is_empty() {
        plan::run(ctx, commands)?;
    }
    let v = json!({ "relinked": relinked, "missing": missing_sources(ctx) });
    Ok(reply(ctx, v))
}

#[cfg(test)]
mod tests {
    use crate::testing::Studio;
    use serde_json::json;

    #[test]
    fn a_missing_file_is_found_and_relinked_in_one_step() {
        let mut s = Studio::new();
        let dir = s.data_dir.join("moved");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("Vox.wav"), b"RIFF").unwrap();
        s.ok("create_track", json!({ "name": "Loops", "kind": "audio" }));
        let t = s.project().tracks[0].id;
        s.ok(
            "execute",
            json!({ "commands": [{ "type": "add_audio_clip", "track": t, "start": 0.0, "length": 4.0, "source": "/gone/vox.wav", "name": null }] }),
        );
        let m = s.ok("list_media", json!({}));
        assert_eq!(m["missing"], 1);
        let f = s.ok("find_missing_media", json!({ "folders": [dir] }));
        assert_eq!(
            f["found"][0]["candidates"].as_array().unwrap().len(),
            1,
            "{f}"
        );
        let r = s.ok("relink_media", json!({ "auto": true, "folders": [dir] }));
        assert_eq!(r["missing"], json!([]), "{r}");
        assert_eq!(s.ok("list_media", json!({}))["missing"], 0);
        s.ok("undo", json!({}));
        assert_eq!(s.ok("list_media", json!({}))["missing"], 1);
    }
}
