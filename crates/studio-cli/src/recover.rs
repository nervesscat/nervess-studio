//! `nervess recover`: the unsaved work a studio left in its data dir (after a crash, or a quit
//! without saving), from the command line, for when the studio itself will not start. Lists it,
//! saves one to a project file, or discards one. Built on `studio_files::recovery`.

use anyhow::{bail, Context, Result};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use studio_files::{project, recovery};

/// The unsaved work as JSON: `{crashed, items: [{n, autosave, source, name, at, saved_at,
/// tracks, clips}]}` (`n` counts from 1, as `--save` and `--discard` take it).
pub fn list(data: &Path) -> Value {
    let items: Vec<Value> = recovery::unsaved_work(data)
        .into_iter()
        .enumerate()
        .map(|(i, u)| {
            let mut v = json!(u);
            v["n"] = json!(i + 1);
            v
        })
        .collect();
    json!({ "crashed": recovery::crashed(data), "items": items })
}

pub fn markdown(v: &Value) -> String {
    let mut s = String::new();
    if !v["crashed"].is_null() {
        s.push_str("The last session did not stop cleanly.\n\n");
    }
    let items = v["items"].as_array().cloned().unwrap_or_default();
    if items.is_empty() {
        s.push_str("No unsaved work.\n");
        return s;
    }
    s.push_str("| # | Project | Tracks | Clips | File |\n|---|---|---|---|---|\n");
    for i in &items {
        s.push_str(&format!(
            "| {} | {} | {} | {} | {} |\n",
            i["n"],
            i["name"].as_str().unwrap_or(""),
            i["tracks"],
            i["clips"],
            i["source"].as_str().unwrap_or("(never saved)"),
        ));
    }
    s.push_str("\n`nervess recover --save N [-o file]` saves one; `--discard N` deletes one.\n");
    s
}

fn nth(data: &Path, n: usize) -> Result<recovery::Unsaved> {
    let all = recovery::unsaved_work(data);
    if n == 0 || n > all.len() {
        bail!(
            "no unsaved work #{n}: `nervess recover` lists {}",
            all.len()
        );
    }
    Ok(all[n - 1].clone())
}

/// Saves unsaved work `n` to `to`, else to the file it belongs to, else to
/// `<data>/projects/<name>.nervess`. A file it replaces is kept as a backup, as by any save.
pub fn save(data: &Path, n: usize, to: Option<PathBuf>) -> Result<Value> {
    let u = nth(data, n)?;
    let p =
        project::open(&u.autosave).with_context(|| format!("reading {}", u.autosave.display()))?;
    let to = to
        .or_else(|| u.source.clone())
        .unwrap_or_else(|| data.join("projects").join(project::file_stem(&u.name)));
    let written = project::save(&to, &p)?;
    recovery::discard(data, &u.autosave)?;
    if recovery::unsaved_work(data).is_empty() {
        recovery::dismiss_crash(data);
    }
    Ok(json!({ "saved": written, "from": u.autosave, "name": u.name }))
}

pub fn discard(data: &Path, n: usize) -> Result<Value> {
    let u = nth(data, n)?;
    recovery::discard(data, &u.autosave)?;
    if recovery::unsaved_work(data).is_empty() {
        recovery::dismiss_crash(data);
    }
    Ok(json!({ "discarded": u.autosave, "name": u.name }))
}
