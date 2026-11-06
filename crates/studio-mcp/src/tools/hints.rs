//! Hints for agents that cannot listen: one track rendered alone, an estimate of the key and the
//! rhythmic feel from the notes, and A/B comparison of renders through saved snapshots.
//!
//! Like `analysis.rs`, every render works on a modified clone of the project (other tracks
//! muted, effects or faders stripped) and never touches the session. Snapshots are JSON files
//! under `<data_dir>/analysis/<label>.json`.

use super::analysis::{bands_json, db, lufs, peak_rms, solo, DOMINANT_WITHIN_DB};
use super::render::{range, SAMPLE_RATE};
use crate::pitch;
use crate::theory::scale::{detect_key, scale, Key};
use crate::{args, resolve, Ctx, Tool};
use serde_json::{json, Value};
use std::path::PathBuf;
use studio_core::{ClipContent, Id, Project, Source};
use studio_engine::analysis::{analyze, dominant_bands, spectrum_bands};
use studio_engine::Stereo;

/// Levels below this (dB) count as silence.
const SILENT_DB: f64 = -100.0;
/// Band and track changes smaller than this (dB) are not remarked on.
const REMARK_DB: f64 = 1.0;
/// Loudness and peak changes smaller than this (LU / dB) are not remarked on.
const REMARK_LU: f64 = 0.5;

fn range_props() -> Value {
    json!({
        "from_beats": { "type": "number", "description": "Where to start, in beats; default 0" },
        "seconds": { "type": "number", "description": "How long, in seconds (0.1..600); default to the end of the last clip plus a 2 s tail" }
    })
}

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "render_track",
            description: "Render one `track` (id or name) alone, whatever the mute/solo state, and measure it like render_and_analyze: peak_db, rms_db, loudness_lufs (BS.1770 gated, null for silence), clipped_samples, stereo_correlation, silent (peak below -100 dB) and dominant bands (within 6 dB of the loudest of sub/bass/low_mid/mid/high_mid/air). Options: `effects` (default true; false renders the dry instrument without the track's effect chain), `fader` (default true; false ignores the track's volume and pan), `post_master` (default false; true also runs the master chain and master fader). Levels are dBFS rounded to 0.1. `write_wav: true` writes the audio to <data dir>/renders/ and returns its path. Nothing in the project changes.",
            input_schema: || {
                let mut props = range_props();
                props["track"] = json!({ "type": ["integer", "string"], "description": "Track id or name" });
                props["effects"] = json!({ "type": "boolean", "description": "Include the track's effect chain, default true" });
                props["fader"] = json!({ "type": "boolean", "description": "Apply the track's volume and pan, default true" });
                props["post_master"] = json!({ "type": "boolean", "description": "Run through the master chain and master fader, default false" });
                props["write_wav"] = json!({ "type": "boolean", "description": "Also write a WAV and return its path, default false" });
                json!({ "type": "object", "properties": props, "required": ["track"] })
            },
            call: render_track,
        },
        Tool {
            name: "key_hint",
            description: "Estimate the key and feel from the notes (no rendering) of the whole project (default; drum tracks, synth.drums, are left out of the key), one `track`, or one `clip` (ids or names). Key: a pitch-class histogram weighted by note length in beats, matched against Krumhansl-Kessler major/minor profiles; returns `candidates` (top 3, each {key, score: correlation -1..1, in_key_share: fraction 0..1 of note time inside the scale}), and for the best: its notes, `out_of_key` notes with their share of note time, and `mode_hint` when a mode on the same tonic (lydian/mixolydian, dorian/phrygian/harmonic/melodic minor) fits the notes clearly better. `confidence` is the score gap between the first two (above ~0.1 is clear). Feel: `tempo_bpm`, `time_signature`, `onsets` (distinct note starts), `onsets_per_beat`, `onsets_per_second`, `median_ioi_beats` (median gap between onsets), and `feel` (\"half_time\", \"straight\" or \"double_time\") with a plain-English `suggestion`.",
            input_schema: || json!({ "type": "object", "properties": {
                "track": { "type": ["integer", "string"], "description": "Only this track's notes (id or name)" },
                "clip": { "type": ["integer", "string"], "description": "Only this clip's notes (id or name)" },
            } }),
            call: key_hint,
        },
        Tool {
            name: "snapshot_render",
            description: "Render the project (or a range) and save its measurements under `label` (letters, digits, - and _; up to 64 characters; an existing label is overwritten) in <data dir>/analysis/<label>.json, for compare_renders. Saved: master peak_db, rms_db, loudness_lufs, clipped_samples, the six band levels (rms_db and rel_db, as analyze_mix reports them), each track's solo peak_db and rms_db, the range, and the project revision. Returns the saved snapshot and its path. Nothing in the project changes.",
            input_schema: || {
                let mut props = range_props();
                props["label"] = json!({ "type": "string", "description": "Name of the snapshot, e.g. \"before-eq\"" });
                json!({ "type": "object", "properties": props, "required": ["label"] })
            },
            call: snapshot_render,
        },
        Tool {
            name: "compare_renders",
            description: "A/B two renders: snapshot `a` (a label saved by snapshot_render) against snapshot `b`, or against the current project when `b` is omitted (rendered over a's range). Deltas are b minus a: loudness_lufs (LU), peak_db and rms_db (dB), per band (dB of rms_db) and per track (dB of solo rms_db; tracks matched by id, then name; added or removed tracks listed). `remarks` puts what changed in plain English, biggest first, e.g. \"low end +3.2 dB\", \"Lead 4.0 dB quieter\"; changes under 1 dB (0.5 for loudness and peak) are left out. Lists the saved labels when `a` or `b` is unknown.",
            input_schema: || json!({ "type": "object", "properties": {
                "a": { "type": "string", "description": "Label of the reference snapshot" },
                "b": { "type": "string", "description": "Label to compare with; omit to compare with the current project" },
            }, "required": ["a"] }),
            call: compare_renders,
        },
    ]
}

fn note_render(ctx: &mut Ctx, tool: &str, from: f64, seconds: f64, extra: Value) {
    let actor = ctx.actor.clone();
    let mut info = json!({ "from_beats": from, "seconds": seconds, "tool": tool });
    if let (Some(o), Value::Object(e)) = (info.as_object_mut(), extra) {
        o.extend(e);
    }
    ctx.session.note_event(&actor, Source::Mcp, "render", info);
}

// ---- render_track ----

/// A clone of `p` in which only `track` sounds, optionally dry, unfaded or pre-master.
pub(crate) fn isolate(
    p: &Project,
    track: Id,
    effects: bool,
    fader: bool,
    post_master: bool,
) -> Project {
    let mut p = solo(p, track);
    if let Some(t) = p.tracks.iter_mut().find(|t| t.id == track) {
        if !effects {
            t.bus.effects.clear();
        }
        if !fader {
            t.bus.volume_db = 0.0;
            t.bus.pan = 0.0;
        }
    }
    if !post_master {
        p.master.effects.clear();
        p.master.volume_db = 0.0;
    }
    p
}

fn render_track(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let (from, seconds) = range(a)?;
    let effects = args::bool_or(a, "effects", true)?;
    let fader = args::bool_or(a, "fader", true)?;
    let post_master = args::bool_or(a, "post_master", false)?;
    let write_wav = args::bool_or(a, "write_wav", false)?;
    let p = ctx.session.project();
    let id = resolve::track_arg(p, a, "track")?;
    let name = p.track(id).map(|t| t.name.clone()).unwrap_or_default();
    let alone = isolate(p, id, effects, fader, post_master);
    let audio = studio_engine::render(&alone, SAMPLE_RATE, from, seconds);
    let m = analyze(&audio);
    let bands = spectrum_bands(&audio);
    let mut out = json!({
        "track": { "id": id, "name": name },
        "effects": effects,
        "fader": fader,
        "post_master": post_master,
        "seconds": (audio.seconds() * 10.0).round() / 10.0,
        "peak_db": db(m.peak_db),
        "rms_db": db(m.rms_db),
        "loudness_lufs": lufs(m.loudness_lufs),
        "clipped_samples": m.clipped_samples,
        "stereo_correlation": (m.stereo_correlation * 100.0).round() / 100.0,
        "silent": db(m.peak_db) < SILENT_DB,
        "dominant": dominant_bands(&bands, DOMINANT_WITHIN_DB),
    });
    if write_wav {
        let dir = ctx.data_dir.join("renders");
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let path = dir.join(format!("track-{id}-r{}.wav", ctx.session.revision()));
        studio_engine::wav::write(&path, &audio).map_err(|e| e.to_string())?;
        out["wav"] = json!(path);
    }
    note_render(
        ctx,
        "render_track",
        from,
        audio.seconds(),
        json!({ "target": name }),
    );
    Ok(out)
}

// ---- key_hint ----

/// A note's start in absolute beats and how long it sounds within its clip.
struct Played {
    pitch: u8,
    start: f64,
    length: f64,
}

/// The notes to look at, and whether drum tracks were left out of the key.
fn notes_in_scope(p: &Project, a: &Value) -> Result<(String, Vec<Played>, Vec<Played>), String> {
    let is_drums = |track: Id| {
        p.track(track)
            .and_then(|t| t.instrument.as_ref())
            .is_some_and(|d| d.kind == "synth.drums")
    };
    let (scope, clips): (String, Vec<&studio_core::Clip>) = if args::has(a, "clip") {
        if args::has(a, "track") {
            return Err("give `track` or `clip`, not both".into());
        }
        let c = p.clip(resolve::clip_arg(p, a, "clip")?).unwrap();
        (format!("clip {:?}", c.name), vec![c])
    } else if args::has(a, "track") {
        let t = resolve::track_arg(p, a, "track")?;
        let name = p.track(t).map(|t| t.name.clone()).unwrap_or_default();
        (format!("track {name:?}"), resolve::clips_of(p, t))
    } else {
        ("project".into(), p.clips.iter().collect())
    };
    let single = scope != "project";
    let (mut tonal, mut all) = (Vec::new(), Vec::new());
    for c in clips {
        let ClipContent::Midi { notes } = &c.content else {
            continue;
        };
        for n in notes {
            let length = n.length.min(c.length - n.start);
            if n.start < 0.0 || n.start >= c.length || length <= 0.0 {
                continue;
            }
            let played = || Played {
                pitch: n.pitch,
                start: c.start + n.start,
                length,
            };
            if single || !is_drums(c.track) {
                tonal.push(played());
            }
            all.push(played());
        }
    }
    Ok((scope, tonal, all))
}

/// Fraction of the histogram's weight inside `key`'s scale.
fn in_key_share(hist: &[f64; 12], key: &Key) -> f64 {
    let total: f64 = hist.iter().sum();
    if total <= 0.0 {
        return 0.0;
    }
    (0..12)
        .filter(|&pc| key.contains(pc as i32))
        .map(|pc| hist[pc])
        .sum::<f64>()
        / total
}

fn r3(x: f64) -> f64 {
    (x * 1000.0).round() / 1000.0
}

fn key_json(hist: &[f64; 12], key: &Key, score: f64) -> Value {
    json!({ "key": key.name(), "score": r3(score), "in_key_share": r3(in_key_share(hist, key)) })
}

/// A mode on the same tonic that holds clearly more of the notes than `best`.
fn mode_hint(hist: &[f64; 12], best: &Key) -> Option<Value> {
    let alternatives: &[&str] = if best.is_minor() {
        &["dorian", "phrygian", "harmonic_minor", "melodic_minor"]
    } else {
        &["lydian", "mixolydian"]
    };
    let base = in_key_share(hist, best);
    alternatives
        .iter()
        .filter_map(|n| scale(n))
        .map(|s| Key {
            tonic: best.tonic,
            scale: s,
        })
        .map(|k| (in_key_share(hist, &k), k))
        .filter(|(share, _)| *share > base + 0.03)
        .max_by(|x, y| x.0.total_cmp(&y.0))
        .map(|(share, k)| {
            json!({
                "key": k.name(),
                "in_key_share": r3(share),
                "why": format!("{} holds {:.0}% of the note time, {} {:.0}%", k.name(), share * 100.0, best.name(), base * 100.0),
            })
        })
}

fn feel(p: &Project, notes: &[Played]) -> Value {
    let mut onsets: Vec<f64> = notes.iter().map(|n| n.start).collect();
    onsets.sort_by(f64::total_cmp);
    onsets.dedup_by(|x, y| (*x - *y).abs() < 1e-3);
    let mut out = json!({
        "tempo_bpm": p.tempo_bpm,
        "time_signature": format!("{}/{}", p.time_signature.0, p.time_signature.1),
        "onsets": onsets.len(),
    });
    if onsets.len() < 2 {
        out["feel"] = json!("straight");
        out["suggestion"] = json!("too few notes to judge the feel");
        return out;
    }
    let first = onsets[0];
    let end = notes
        .iter()
        .map(|n| n.start + n.length)
        .fold(onsets[onsets.len() - 1], f64::max);
    let span = (end - first).max(1e-6);
    let per_beat = onsets.len() as f64 / span;
    let mut gaps: Vec<f64> = onsets.windows(2).map(|w| w[1] - w[0]).collect();
    gaps.sort_by(f64::total_cmp);
    let median = gaps[gaps.len() / 2];
    let bpm = p.tempo_bpm;
    let (feel, suggestion) = if per_beat >= 3.0 && median <= 0.25 + 1e-6 {
        (
            "double_time",
            format!("dense (about {per_beat:.1} onsets a beat, mostly 16ths or faster): at {bpm} bpm this can feel double-time, like {} bpm; thin the parts or lower the tempo for a calmer feel", bpm * 2.0),
        )
    } else if per_beat <= 0.6 && median >= 2.0 - 1e-6 {
        (
            "half_time",
            format!("sparse (about {per_beat:.2} onsets a beat, a note every {median} beats or more): at {bpm} bpm this can feel half-time, like {} bpm; add 8th or 16th movement for drive", bpm / 2.0),
        )
    } else {
        (
            "straight",
            format!("moderate density (about {per_beat:.1} onsets a beat): reads at the project tempo, {bpm} bpm"),
        )
    };
    out["onsets_per_beat"] = json!(r3(per_beat));
    out["onsets_per_second"] = json!(r3(per_beat * bpm / 60.0));
    out["median_ioi_beats"] = json!(r3(median));
    out["feel"] = json!(feel);
    out["suggestion"] = json!(suggestion);
    out
}

fn key_hint(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let (scope, tonal, all) = notes_in_scope(p, a)?;
    let mut hist = [0.0f64; 12];
    for n in &tonal {
        hist[(n.pitch % 12) as usize] += n.length;
    }
    let mut out = json!({ "scope": scope, "notes": tonal.len() });
    if hist.iter().sum::<f64>() <= 0.0 {
        out["key"] = Value::Null;
        out["candidates"] = json!([]);
        out["remark"] = json!("no pitched notes to estimate a key from");
    } else {
        let ranked = detect_key(&hist);
        let (best, score) = ranked[0];
        let total: f64 = hist.iter().sum();
        let flats = best.prefers_flats();
        let mut out_of_key: Vec<(u8, f64)> = (0..12u8)
            .filter(|&pc| hist[pc as usize] > 0.0 && !best.contains(pc as i32))
            .map(|pc| (pc, hist[pc as usize] / total))
            .collect();
        out_of_key.sort_by(|x, y| y.1.total_cmp(&x.1));
        out["key"] = json!(best.name());
        out["score"] = json!(r3(score));
        out["confidence"] = json!(r3(score - ranked[1].1));
        out["scale_notes"] = json!(best.note_names());
        out["candidates"] = Value::Array(
            ranked
                .iter()
                .take(3)
                .map(|(k, s)| key_json(&hist, k, *s))
                .collect(),
        );
        out["out_of_key"] = Value::Array(
            out_of_key
                .iter()
                .map(|(pc, share)| json!({ "note": pitch::spell(*pc, flats), "share": r3(*share) }))
                .collect(),
        );
        if let Some(m) = mode_hint(&hist, &best) {
            out["mode_hint"] = m;
        }
    }
    if tonal.len() < all.len() {
        out["drum_notes_ignored_for_key"] = json!(all.len() - tonal.len());
    }
    out["feel"] = feel(p, &all);
    Ok(out)
}

// ---- snapshots ----

fn snapshot_dir(ctx: &Ctx) -> PathBuf {
    ctx.data_dir.join("analysis")
}

fn check_label(label: &str) -> Result<&str, String> {
    let l = label.trim();
    if l.is_empty()
        || l.len() > 64
        || !l
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(format!(
            "a label is 1-64 letters, digits, - or _, got {label:?}"
        ));
    }
    Ok(l)
}

fn saved_labels(ctx: &Ctx) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(snapshot_dir(ctx))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            e.file_name()
                .to_str()
                .and_then(|n| n.strip_suffix(".json"))
                .map(String::from)
        })
        .collect();
    v.sort();
    v
}

fn load(ctx: &Ctx, label: &str) -> Result<Value, String> {
    let label = check_label(label)?;
    let path = snapshot_dir(ctx).join(format!("{label}.json"));
    let text = std::fs::read_to_string(&path).map_err(|_| {
        let saved = saved_labels(ctx);
        format!(
            "no snapshot {label:?}; saved: {}",
            if saved.is_empty() {
                "none yet (use snapshot_render)".into()
            } else {
                saved.join(", ")
            }
        )
    })?;
    serde_json::from_str(&text).map_err(|e| format!("snapshot {label:?} is unreadable: {e}"))
}

/// Measures the project over a range: what a snapshot holds (without label and revision).
fn measure(p: &Project, from: f64, seconds: Option<f64>) -> Value {
    let audio: Stereo = studio_engine::render(p, SAMPLE_RATE, from, seconds);
    let secs = audio.seconds();
    let m = analyze(&audio);
    let tracks: Vec<Value> = p
        .tracks
        .iter()
        .map(|t| {
            let alone = studio_engine::render(&solo(p, t.id), SAMPLE_RATE, from, Some(secs));
            let (peak_db, rms_db) = peak_rms(&alone);
            json!({ "id": t.id, "name": t.name, "peak_db": peak_db, "rms_db": rms_db })
        })
        .collect();
    json!({
        "from_beats": from,
        "seconds": secs,
        "master": {
            "peak_db": db(m.peak_db),
            "rms_db": db(m.rms_db),
            "loudness_lufs": lufs(m.loudness_lufs),
            "clipped_samples": m.clipped_samples,
            "bands": bands_json(&spectrum_bands(&audio)),
        },
        "tracks": tracks,
    })
}

fn snapshot_render(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let label = check_label(args::str(a, "label")?)?.to_string();
    let (from, seconds) = range(a)?;
    let mut snap = measure(ctx.session.project(), from, seconds);
    snap["label"] = json!(label);
    snap["revision"] = json!(ctx.session.revision());
    let dir = snapshot_dir(ctx);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join(format!("{label}.json"));
    let text = serde_json::to_string_pretty(&snap).map_err(|e| e.to_string())?;
    std::fs::write(&path, text).map_err(|e| e.to_string())?;
    let secs = snap["seconds"].as_f64().unwrap_or(0.0);
    note_render(
        ctx,
        "snapshot_render",
        from,
        secs,
        json!({ "label": label }),
    );
    snap["path"] = json!(path);
    Ok(snap)
}

/// How the bands read in remarks.
fn band_words(name: &str) -> &str {
    match name {
        "sub" => "sub",
        "bass" => "low end",
        "low_mid" => "low mids",
        "mid" => "mids",
        "high_mid" => "upper mids",
        "air" => "air",
        n => n,
    }
}

fn delta(a: &Value, b: &Value) -> Option<f64> {
    Some(db(((b.as_f64()?) - (a.as_f64()?)) as f32))
}

fn signed(x: f64) -> String {
    format!("{}{x:.1}", if x >= 0.0 { "+" } else { "" })
}

fn compare(a: &Value, b: &Value) -> Value {
    // (size of the change, remark) so the biggest come first.
    let mut remarks: Vec<(f64, String)> = Vec::new();
    let (ma, mb) = (&a["master"], &b["master"]);
    let lufs_d = delta(&ma["loudness_lufs"], &mb["loudness_lufs"]);
    let peak_d = delta(&ma["peak_db"], &mb["peak_db"]);
    let rms_d = delta(&ma["rms_db"], &mb["rms_db"]);
    match (ma["loudness_lufs"].is_null(), mb["loudness_lufs"].is_null()) {
        (true, false) => remarks.push((99.0, "was silent, now has sound".into())),
        (false, true) => remarks.push((99.0, "now silent".into())),
        _ => {}
    }
    if let Some(d) = lufs_d.filter(|d| d.abs() >= REMARK_LU) {
        let word = if d > 0.0 { "louder" } else { "quieter" };
        remarks.push((d.abs(), format!("overall {word}: {} LU", signed(d))));
    }
    if let Some(d) = peak_d.filter(|d| d.abs() >= REMARK_LU) {
        remarks.push((d.abs() * 0.5, format!("peak {} dB", signed(d))));
    }
    let clips_b = mb["clipped_samples"].as_u64().unwrap_or(0);
    if clips_b > 0 && ma["clipped_samples"].as_u64().unwrap_or(0) == 0 {
        remarks.push((98.0, format!("now clips ({clips_b} samples)")));
    }
    let empty = vec![];
    let bands_a = ma["bands"].as_array().unwrap_or(&empty);
    let bands_b = mb["bands"].as_array().unwrap_or(&empty);
    let mut bands = Vec::new();
    for ba in bands_a {
        let Some(bb) = bands_b.iter().find(|x| x["name"] == ba["name"]) else {
            continue;
        };
        let silent = |v: &Value| v["rms_db"].as_f64().unwrap_or(-180.0) < SILENT_DB;
        if silent(ba) && silent(bb) {
            continue;
        }
        let Some(d) = delta(&ba["rms_db"], &bb["rms_db"]) else {
            continue;
        };
        let name = ba["name"].as_str().unwrap_or("");
        bands.push(json!({ "name": name, "delta_db": d }));
        if d.abs() >= REMARK_DB && !silent(ba) && !silent(bb) {
            remarks.push((d.abs(), format!("{} {} dB", band_words(name), signed(d))));
        }
    }
    let tracks_a = a["tracks"].as_array().unwrap_or(&empty);
    let tracks_b = b["tracks"].as_array().unwrap_or(&empty);
    let find = |list: &'_ [Value], t: &Value| -> Option<Value> {
        list.iter()
            .find(|x| x["id"] == t["id"] && x["name"] == t["name"])
            .or_else(|| list.iter().find(|x| x["id"] == t["id"]))
            .or_else(|| list.iter().find(|x| x["name"] == t["name"]))
            .cloned()
    };
    let mut tracks = Vec::new();
    let mut removed = Vec::new();
    for ta in tracks_a {
        let Some(tb) = find(tracks_b, ta) else {
            removed.push(ta["name"].clone());
            continue;
        };
        let name = tb["name"].as_str().unwrap_or("").to_string();
        let ra = ta["rms_db"].as_f64().unwrap_or(-180.0);
        let rb = tb["rms_db"].as_f64().unwrap_or(-180.0);
        let d = db((rb - ra) as f32);
        let mut row = json!({ "id": tb["id"], "name": name, "delta_rms_db": d });
        if ra < SILENT_DB && rb < SILENT_DB {
            row["delta_rms_db"] = json!(0.0);
        } else if ra < SILENT_DB {
            row["note"] = json!("was silent");
            remarks.push((50.0, format!("{name} now audible")));
        } else if rb < SILENT_DB {
            row["note"] = json!("now silent");
            remarks.push((50.0, format!("{name} now silent")));
        } else {
            row["delta_peak_db"] = json!(delta(&ta["peak_db"], &tb["peak_db"]));
            if d.abs() >= REMARK_DB {
                let word = if d > 0.0 { "louder" } else { "quieter" };
                remarks.push((d.abs(), format!("{name} {:.1} dB {word}", d.abs())));
            }
        }
        tracks.push(row);
    }
    let added: Vec<Value> = tracks_b
        .iter()
        .filter(|tb| find(tracks_a, tb).is_none())
        .map(|tb| tb["name"].clone())
        .collect();
    for n in &added {
        remarks.push((40.0, format!("new track {}", n.as_str().unwrap_or(""))));
    }
    for n in &removed {
        remarks.push((40.0, format!("track {} gone", n.as_str().unwrap_or(""))));
    }
    remarks.sort_by(|x, y| y.0.total_cmp(&x.0));
    let mut remarks: Vec<String> = remarks.into_iter().map(|r| r.1).collect();
    if remarks.is_empty() {
        remarks.push("no audible difference (all changes under 1 dB)".into());
    }
    json!({
        "delta": {
            "loudness_lufs": lufs_d,
            "peak_db": peak_d,
            "rms_db": rms_d,
            "bands": bands,
            "tracks": tracks,
        },
        "tracks_added": added,
        "tracks_removed": removed,
        "remarks": remarks,
    })
}

fn compare_renders(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let label_a = args::str(a, "a")?.trim().to_string();
    let snap_a = load(ctx, &label_a)?;
    let (snap_b, b_name) = match args::opt_str(a, "b")? {
        Some(l) => (load(ctx, l)?, l.trim().to_string()),
        None => {
            let from = snap_a["from_beats"].as_f64().unwrap_or(0.0);
            let secs = snap_a["seconds"].as_f64().filter(|s| *s > 0.0);
            let mut m = measure(ctx.session.project(), from, secs);
            m["revision"] = json!(ctx.session.revision());
            note_render(
                ctx,
                "compare_renders",
                from,
                secs.unwrap_or(0.0),
                json!({ "against": label_a }),
            );
            (m, "current".to_string())
        }
    };
    let mut out = compare(&snap_a, &snap_b);
    out["a"] = json!({ "label": label_a, "revision": snap_a["revision"], "loudness_lufs": snap_a["master"]["loudness_lufs"] });
    out["b"] = json!({ "label": b_name, "revision": snap_b["revision"], "loudness_lufs": snap_b["master"]["loudness_lufs"] });
    Ok(out)
}

#[cfg(test)]
mod tests {
    use crate::testing::Studio;
    use serde_json::json;

    #[test]
    fn render_track_sounds_through_its_group() {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Kick", "instrument": "basic", "notes": "C3 C3 C3 C3" }),
        );
        s.ok(
            "create_track",
            json!({ "name": "Lead", "instrument": "basic", "notes": "C5 E5 G5 C6" }),
        );
        let kick = s.project().tracks[0].id;
        s.ok(
            "execute",
            json!({ "commands": [{ "type": "group_tracks", "tracks": [kick], "name": "Drums" }] }),
        );
        let group = s.project().track(kick).unwrap().group.unwrap();
        for track in [json!("Kick"), json!(group), json!("Lead")] {
            let r = s.ok("render_track", json!({ "track": track, "seconds": 1.0 }));
            assert_eq!(r["silent"], false, "{track}: {r}");
        }
        // The group alone is its tracks: as loud as the kick.
        let k = s.ok("render_track", json!({ "track": "Kick", "seconds": 1.0 }));
        let g = s.ok("render_track", json!({ "track": group, "seconds": 1.0 }));
        assert_eq!(k["rms_db"], g["rms_db"]);
        let mix = s.ok("analyze_mix", json!({}));
        let tracks = mix["tracks"].as_array().unwrap();
        let kick_level = tracks.iter().find(|t| t["name"] == "Kick").unwrap();
        assert!(
            kick_level["peak_db"].as_f64().is_some_and(|db| db > -60.0),
            "{mix}"
        );
    }

    #[test]
    fn render_track_alone_silent_and_playing() {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Lead", "instrument": "basic", "notes": "C4 E4 G4 C5" }),
        );
        s.ok(
            "create_track",
            json!({ "name": "Empty", "instrument": "basic" }),
        );
        s.ok(
            "mix",
            json!({ "tracks": [{ "track": "Lead", "mute": true }, { "track": "Empty", "solo": true }] }),
        );
        let before = s.project().clone();
        let lead = s.ok("render_track", json!({ "track": "lead", "seconds": 1.5 }));
        assert_eq!(lead["silent"], false, "{lead}");
        assert!(lead["peak_db"].as_f64().unwrap() > -40.0);
        assert!(lead["loudness_lufs"].as_f64().is_some());
        let empty = s.ok("render_track", json!({ "track": "Empty", "seconds": 1.0 }));
        assert_eq!(empty["silent"], true, "{empty}");
        assert!(empty["loudness_lufs"].is_null());
        assert_eq!(s.project(), &before, "rendering changes nothing");

        // The fader matters only when asked for.
        s.ok(
            "mix",
            json!({ "tracks": [{ "track": "Lead", "volume_db": -12 }] }),
        );
        let faded = s.ok("render_track", json!({ "track": "Lead", "seconds": 1.5 }));
        let raw = s.ok(
            "render_track",
            json!({ "track": "Lead", "seconds": 1.5, "fader": false, "effects": false, "post_master": true, "write_wav": true }),
        );
        let d = raw["rms_db"].as_f64().unwrap() - faded["rms_db"].as_f64().unwrap();
        assert!((d - 12.0).abs() < 0.3, "{d}");
        assert!(std::path::Path::new(raw["wav"].as_str().unwrap()).exists());
        assert!(s.call("render_track", json!({ "track": "Nope" })).is_err());
    }

    #[test]
    fn key_hint_finds_obvious_keys_and_feel() {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "C", "instrument": "basic", "notes": "C4:1 D4:0.5 E4:1 F4:0.5 G4:1 A4:0.5 B4:0.5 C5:2 E4 G4 C4:2" }),
        );
        let v = s.ok("key_hint", json!({ "track": "C" }));
        assert_eq!(v["key"], "C major", "{v}");
        assert_eq!(v["candidates"].as_array().unwrap().len(), 3);
        assert!(v["out_of_key"].as_array().unwrap().is_empty());
        assert_eq!(v["feel"]["tempo_bpm"], 120.0);

        s.ok(
            "create_track",
            json!({ "name": "Am", "instrument": "basic", "notes": "A3:2 C4 E4 A4:2 G4:0.5 F4:0.5 E4 D4:0.5 C4:0.5 B3 A3:2 E4 C4 A3:2" }),
        );
        let v = s.ok("key_hint", json!({ "track": "Am" }));
        assert_eq!(v["key"], "A minor", "{v}");

        // Dense 16ths read double-time.
        s.ok(
            "create_track",
            json!({ "name": "Hats", "instrument": "basic", "notes": "C5:1/16*32" }),
        );
        let v = s.ok("key_hint", json!({ "track": "Hats" }));
        assert_eq!(v["feel"]["feel"], "double_time", "{v}");
        assert!(s
            .call("key_hint", json!({ "track": "C", "clip": 1 }))
            .is_err());
    }

    #[test]
    fn compare_reports_a_louder_track() {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Bass", "instrument": "basic", "notes": "C2:2 G1:2" }),
        );
        s.ok(
            "create_track",
            json!({ "name": "Lead", "instrument": "basic", "volume_db": -12, "notes": "C5 E5 G5 C6" }),
        );
        let snap = s.ok(
            "snapshot_render",
            json!({ "label": "before", "seconds": 1.5 }),
        );
        assert!(std::path::Path::new(snap["path"].as_str().unwrap()).exists());
        s.ok(
            "mix",
            json!({ "tracks": [{ "track": "Lead", "volume_db": -4 }] }),
        );
        let v = s.ok("compare_renders", json!({ "a": "before" }));
        let lead = v["delta"]["tracks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == "Lead")
            .unwrap()
            .clone();
        assert!(
            (lead["delta_rms_db"].as_f64().unwrap() - 8.0).abs() < 0.3,
            "{v}"
        );
        let remarks: Vec<&str> = v["remarks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r.as_str().unwrap())
            .collect();
        assert!(remarks.contains(&"Lead 8.0 dB louder"), "{remarks:?}");
        assert!(v["delta"]["loudness_lufs"].as_f64().unwrap() > 0.5);

        s.ok(
            "snapshot_render",
            json!({ "label": "after", "seconds": 1.5 }),
        );
        let v = s.ok("compare_renders", json!({ "a": "after", "b": "before" }));
        assert!(
            v["remarks"]
                .as_array()
                .unwrap()
                .contains(&json!("Lead 8.0 dB quieter")),
            "{v}"
        );
        let same = s.ok("compare_renders", json!({ "a": "after" }));
        assert!(
            same["remarks"][0]
                .as_str()
                .unwrap()
                .starts_with("no audible"),
            "{same}"
        );
        let err = s
            .call("compare_renders", json!({ "a": "nope" }))
            .unwrap_err();
        assert!(err.contains("after, before"), "{err}");
        assert!(s
            .call("snapshot_render", json!({ "label": "../x" }))
            .is_err());
    }
}
