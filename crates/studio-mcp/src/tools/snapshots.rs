//! Mix snapshots: keep an analysis of the mix under a name, and later see what changed since
//! then, so an agent can tell whether its last moves helped (louder? less clipping? did the bass
//! get buried?) instead of judging each analysis on its own.
//!
//! A snapshot is the `analyze_mix` result itself, saved in `<data>/mix-snapshots/`; comparing
//! re-runs `analyze_mix` over the same range. Nothing in the project changes.

use crate::{args, Ctx, Tool};
use serde_json::{json, Map, Value};
use std::path::PathBuf;

const DIR: &str = "mix-snapshots";
/// Differences smaller than this (dB) are not listed as changes.
const NOTABLE_DB: f64 = 0.5;
/// Master figures compared, with how to say them.
const MASTER_FIELDS: [(&str, &str); 7] = [
    ("loudness_lufs", "integrated loudness (LUFS)"),
    ("peak_db", "peak (dBFS)"),
    ("true_peak_dbtp", "true peak (dBTP)"),
    ("rms_db", "RMS (dB)"),
    ("short_term_max_lufs", "loudest 3 s (LUFS)"),
    ("lra", "loudness range (LU)"),
    ("clipped_samples", "clipped samples"),
];

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "mix_snapshot",
            description: "Keep the mix's analysis under a `name` (the analyze_mix result for the range: master levels, loudness, bands, per-track levels), to compare against later with compare_mix_snapshot. Saving under an existing name replaces it. Nothing in the project changes.",
            input_schema: || json!({ "type": "object", "properties": {
                "name": { "type": "string", "description": "e.g. \"before eq\"" },
                "from_beats": { "type": "number", "description": "Where to start, default 0" },
                "seconds": { "type": "number", "description": "How long; default to the end plus a 2 s tail" },
            }, "required": ["name"] }),
            call: mix_snapshot,
        },
        Tool {
            name: "compare_mix_snapshot",
            description: "What changed in the mix since snapshot `name`: analyze_mix runs again over the snapshot's range and every figure is set against the snapshot (`now`, `then`, `delta`): master loudness, peak, true peak, RMS, LRA, clipped samples, stereo correlation, each band's balance, and each track's peak and RMS (tracks added or removed since are listed). `changes` says the notable ones in words, biggest first. Nothing in the project changes.",
            input_schema: || json!({ "type": "object", "properties": {
                "name": { "type": "string" },
            }, "required": ["name"] }),
            call: compare_mix_snapshot,
        },
        Tool {
            name: "list_mix_snapshots",
            description: "The mix snapshots kept so far: name, project revision and when they were taken, and their loudness.",
            input_schema: || json!({ "type": "object", "properties": {} }),
            call: list_mix_snapshots,
        },
    ]
}

fn dir(ctx: &Ctx) -> PathBuf {
    std::path::absolute(&ctx.data_dir)
        .unwrap_or_else(|_| ctx.data_dir.clone())
        .join(DIR)
}

/// The file a snapshot name is kept in: letters, digits, `-` and `_`, the rest as `_`.
fn file_of(ctx: &Ctx, name: &str) -> Result<PathBuf, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("`name` is empty".into());
    }
    let stem: String = name
        .chars()
        .take(80)
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    Ok(dir(ctx).join(format!("{stem}.json")))
}

/// Runs the `analyze_mix` tool with `args`.
fn analyze(ctx: &mut Ctx, args: &Value) -> Result<Value, String> {
    let tool = super::analysis::tools()
        .into_iter()
        .find(|t| t.name == "analyze_mix")
        .ok_or("analyze_mix is missing")?;
    (tool.call)(ctx, args)
}

fn range_args(a: &Value) -> Result<Value, String> {
    let mut r = json!({});
    if let Some(f) = args::opt_f64(a, "from_beats")? {
        r["from_beats"] = json!(f);
    }
    if let Some(s) = args::opt_f64(a, "seconds")? {
        r["seconds"] = json!(s);
    }
    Ok(r)
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn mix_snapshot(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let name = args::str(a, "name")?.trim().to_string();
    let path = file_of(ctx, &name)?;
    let range = range_args(a)?;
    let analysis = analyze(ctx, &range)?;
    let snap = json!({
        "name": name,
        "revision": ctx.session.revision(),
        "taken_at": now_secs(),
        "range": range,
        "analysis": analysis,
    });
    std::fs::create_dir_all(dir(ctx)).map_err(|e| format!("creating {DIR}: {e}"))?;
    let text = serde_json::to_string_pretty(&snap).map_err(|e| e.to_string())?;
    std::fs::write(&path, text).map_err(|e| format!("writing {}: {e}", path.display()))?;
    Ok(json!({
        "name": name,
        "revision": snap["revision"],
        "loudness_lufs": analysis["master"]["loudness_lufs"],
        "peak_db": analysis["master"]["peak_db"],
        "tracks": analysis["tracks"].as_array().map(|t| t.len()).unwrap_or(0),
    }))
}

fn load(ctx: &Ctx, name: &str) -> Result<Value, String> {
    let path = file_of(ctx, name)?;
    let text = std::fs::read_to_string(&path)
        .map_err(|_| format!("no mix snapshot named {name:?}: take one with mix_snapshot (list_mix_snapshots lists them)"))?;
    serde_json::from_str(&text).map_err(|e| format!("{} is not a snapshot: {e}", path.display()))
}

fn delta(now: &Value, then: &Value) -> Value {
    let (n, t) = (now.as_f64(), then.as_f64());
    json!({
        "now": now,
        "then": then,
        "delta": match (n, t) {
            (Some(n), Some(t)) => json!(((n - t) * 10.0).round() / 10.0),
            _ => Value::Null,
        },
    })
}

/// A notable change: its size (for ordering) and how to say it.
struct Change(f64, String);

fn moved(what: &str, now: &Value, then: &Value, out: &mut Vec<Change>) {
    if let (Some(n), Some(t)) = (now.as_f64(), then.as_f64()) {
        let d = n - t;
        if d.abs() >= NOTABLE_DB {
            out.push(Change(
                d.abs(),
                format!(
                    "{what}: {t} → {n} ({}{:.1})",
                    if d > 0.0 { "+" } else { "" },
                    d
                ),
            ));
        }
    } else if now != then && !(now.is_null() && then.is_null()) {
        out.push(Change(1.0, format!("{what}: {then} → {now}")));
    }
}

fn by_key(list: &Value, key: &str) -> Map<String, Value> {
    list.as_array()
        .map(|l| {
            l.iter()
                .filter_map(|x| Some((x.get(key)?.to_string(), x.clone())))
                .collect()
        })
        .unwrap_or_default()
}

fn compare_mix_snapshot(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let name = args::str(a, "name")?;
    let snap = load(ctx, name)?;
    let range = snap.get("range").cloned().unwrap_or(json!({}));
    let now = analyze(ctx, &range)?;
    let then = &snap["analysis"];
    let mut changes = Vec::new();

    let mut master = Map::new();
    for (field, what) in MASTER_FIELDS {
        let (n, t) = (&now["master"][field], &then["master"][field]);
        if n.is_null() && t.is_null() {
            continue;
        }
        master.insert(field.into(), delta(n, t));
        moved(&format!("master {what}"), n, t, &mut changes);
    }
    let (nc, tc) = (
        &now["master"]["stereo_correlation"],
        &then["master"]["stereo_correlation"],
    );
    master.insert("stereo_correlation".into(), delta(nc, tc));
    if let (Some(n), Some(t)) = (nc.as_f64(), tc.as_f64()) {
        if (n - t).abs() >= 0.1 {
            changes.push(Change(
                (n - t).abs() * 10.0,
                format!("master stereo correlation: {t} → {n}"),
            ));
        }
    }

    let mut bands = Map::new();
    let (nb, tb) = (
        by_key(&now["master"]["bands"], "name"),
        by_key(&then["master"]["bands"], "name"),
    );
    for (k, n) in &nb {
        let Some(t) = tb.get(k) else { continue };
        let label = k.trim_matches('"').to_string();
        bands.insert(label.clone(), delta(&n["rel_db"], &t["rel_db"]));
        moved(
            &format!("master {label} balance (dB from the loudest band)"),
            &n["rel_db"],
            &t["rel_db"],
            &mut changes,
        );
    }

    let (nt, tt) = (by_key(&now["tracks"], "id"), by_key(&then["tracks"], "id"));
    let mut tracks = Vec::new();
    for (id, n) in &nt {
        let tname = n["name"].as_str().unwrap_or("").to_string();
        match tt.get(id) {
            Some(t) => {
                for field in ["peak_db", "rms_db"] {
                    moved(
                        &format!(
                            "{tname} {}",
                            if field == "peak_db" { "peak" } else { "RMS" }
                        ),
                        &n[field],
                        &t[field],
                        &mut changes,
                    );
                }
                if n["dominant"] != t["dominant"] {
                    changes.push(Change(
                        0.6,
                        format!(
                            "{tname} now sits in {} (was {})",
                            n["dominant"], t["dominant"]
                        ),
                    ));
                }
                tracks.push(json!({
                    "id": n["id"],
                    "name": tname,
                    "peak_db": delta(&n["peak_db"], &t["peak_db"]),
                    "rms_db": delta(&n["rms_db"], &t["rms_db"]),
                }));
            }
            None => {
                changes.push(Change(3.0, format!("{tname} was added")));
                tracks.push(json!({ "id": n["id"], "name": tname, "added": true }));
            }
        }
    }
    for (id, t) in &tt {
        if !nt.contains_key(id) {
            let tname = t["name"].as_str().unwrap_or("");
            changes.push(Change(3.0, format!("{tname} was removed")));
            tracks.push(json!({ "id": t["id"], "name": tname, "removed": true }));
        }
    }
    changes.sort_by(|x, y| y.0.total_cmp(&x.0));
    Ok(json!({
        "name": snap["name"],
        "revision": { "then": snap["revision"], "now": ctx.session.revision() },
        "seconds_ago": now_secs().saturating_sub(snap["taken_at"].as_u64().unwrap_or(0)),
        "master": master,
        "bands": bands,
        "tracks": tracks,
        "changes": changes.into_iter().map(|c| c.1).collect::<Vec<_>>(),
    }))
}

fn list_mix_snapshots(ctx: &mut Ctx, _: &Value) -> Result<Value, String> {
    let mut list = Vec::new();
    if let Ok(entries) = std::fs::read_dir(dir(ctx)) {
        for e in entries.flatten() {
            let Ok(text) = std::fs::read_to_string(e.path()) else {
                continue;
            };
            let Ok(s) = serde_json::from_str::<Value>(&text) else {
                continue;
            };
            list.push(json!({
                "name": s["name"],
                "revision": s["revision"],
                "seconds_ago": now_secs().saturating_sub(s["taken_at"].as_u64().unwrap_or(0)),
                "loudness_lufs": s["analysis"]["master"]["loudness_lufs"],
                "range": s["range"],
            }));
        }
    }
    list.sort_by_key(|s| s["seconds_ago"].as_u64().unwrap_or(0));
    Ok(json!({ "snapshots": list }))
}

#[cfg(test)]
mod tests {
    use crate::testing::Studio;
    use serde_json::json;

    #[test]
    fn a_snapshot_shows_what_a_change_did() {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Bass", "instrument": "basic", "notes": "C2:4" }),
        );
        s.ok(
            "create_track",
            json!({ "name": "Lead", "instrument": "basic", "notes": "C5:4" }),
        );
        let v = s.ok(
            "mix_snapshot",
            json!({ "name": "Before lead cut", "seconds": 2.0 }),
        );
        assert_eq!(v["tracks"], 2);
        let before = s.project().clone();

        s.ok(
            "mix",
            json!({ "tracks": [{ "track": "Lead", "volume_db": -12.0 }] }),
        );
        s.ok(
            "create_track",
            json!({ "name": "Pad", "instrument": "basic", "notes": "E4:4" }),
        );
        let c = s.ok("compare_mix_snapshot", json!({ "name": "Before lead cut" }));
        let lead = c["tracks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == "Lead")
            .unwrap();
        let d = lead["rms_db"]["delta"].as_f64().unwrap();
        assert!((d + 12.0).abs() < 0.3, "{c}");
        let changes: Vec<&str> = c["changes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| x.as_str().unwrap())
            .collect();
        assert!(
            changes.iter().any(|x| x.starts_with("Lead RMS")),
            "{changes:?}"
        );
        assert!(changes.contains(&"Pad was added"), "{changes:?}");
        assert!(c["master"]["loudness_lufs"]["delta"].is_number());
        assert!(c["revision"]["now"].as_u64() > c["revision"]["then"].as_u64());
        assert_eq!(c["seconds_ago"].as_u64().map(|s| s < 60), Some(true));
        assert_ne!(s.project(), &before);

        let list = s.ok("list_mix_snapshots", json!({}));
        assert_eq!(list["snapshots"][0]["name"], "Before lead cut");
        assert!(s
            .call("compare_mix_snapshot", json!({ "name": "nope" }))
            .unwrap_err()
            .contains("no mix snapshot"));
        assert!(s.call("mix_snapshot", json!({ "name": "  " })).is_err());
    }

    #[test]
    fn an_unchanged_mix_has_no_changes() {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Keys", "instrument": "basic", "notes": "C4:2" }),
        );
        s.ok("mix_snapshot", json!({ "name": "same", "seconds": 1.0 }));
        let c = s.ok("compare_mix_snapshot", json!({ "name": "same" }));
        assert!(c["changes"].as_array().unwrap().is_empty(), "{c}");
    }
}
