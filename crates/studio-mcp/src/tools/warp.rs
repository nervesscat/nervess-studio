//! Warping and pitch of audio clips: make a loop follow the project's tempo (its original tempo
//! given or detected from the audio), pin moments of the sample to beats with warp markers, and
//! transpose it independently of its speed.

use super::tempo::estimate;
use crate::notation::{beats_per_bar, format_position, parse_position};
use crate::plan::{reply, Plan};
use crate::{args, resolve, Ctx, Tool};
use serde_json::{json, Value};
use std::path::Path;
use studio_core::{Beats, ClipContent, Command, Id, Project, Warp, WarpMode};

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "warp_clip",
            description: "Make an audio clip follow the project's tempo, and/or set its pitch, in one undoable step. `warp` true/false turns tempo-following on or off. `original_bpm` is the tempo the sample was played at; `detect: true` finds it instead: the tempo the file's name states (\"Break 120 BPM\"), else an estimate from the audio (between `min_bpm` and `max_bpm`, default 70..180). `mode`: \"tonal\" (phase vocoder: pads, vocals, mixes), \"beats\" (keeps drum attacks tight) or \"repitch\" (varispeed: pitch follows speed). `transpose` in semitones (-48..48), `cents` (-100..100) and `preserve_formants` change pitch without changing speed. `fit: true` resizes the clip so it ends where its sample does, at the warped speed (a 2-bar loop then spans 2 bars). `song_tempo: true` sets the project's tempo to the clip's original tempo instead of stretching the clip to the project's. Fields left out stay. Answers the clip's warp as get_warp does. Example: {\"clip\": \"Break\", \"warp\": true, \"detect\": true, \"mode\": \"beats\"}.",
            input_schema: || json!({ "type": "object", "properties": {
                "clip": { "type": ["integer", "string"], "description": "Audio clip id or name" },
                "warp": { "type": "boolean", "description": "Follow the project's tempo" },
                "original_bpm": { "type": "number", "description": "The sample's own tempo, 20..999" },
                "detect": { "type": "boolean", "description": "Find original_bpm from the file's name or the audio" },
                "min_bpm": { "type": "number" },
                "max_bpm": { "type": "number" },
                "mode": { "type": "string", "enum": ["tonal", "beats", "repitch"] },
                "transpose": { "type": "number", "description": "Semitones, -48..48" },
                "cents": { "type": "number", "description": "-100..100" },
                "preserve_formants": { "type": "boolean" },
                "fit": { "type": "boolean", "description": "Resize the clip to end where its sample ends (after the warp)" },
                "song_tempo": { "type": "boolean", "description": "Set the project's tempo to the clip's original tempo" },
            }, "required": ["clip"] }),
            call: warp_clip,
        },
        Tool {
            name: "get_warp",
            description: "An audio clip's warp: whether it follows the tempo, original_bpm, mode, pitch, and its warp markers in sample order, each with its id, `sample_seconds`, `beat` (from the clip's start), `at` (\"bar.beat\" in the arrangement) and the tempo the sample plays at up to the next marker (`segment_bpm`; the sample's speed against its original is segment_bpm / original_bpm).",
            input_schema: || json!({ "type": "object", "properties": {
                "clip": { "type": ["integer", "string"], "description": "Audio clip id or name" },
            }, "required": ["clip"] }),
            call: |ctx, a| {
                let p = ctx.session.project();
                let id = audio_clip(p, a)?;
                Ok(describe(p, id))
            },
        },
        Tool {
            name: "set_warp_markers",
            description: "Add or move an audio clip's warp markers in one undoable step: each entry of `markers` pins `sample_seconds` (seconds into the sample) to a place: `at` (arrangement position, beats or \"bar.beat\") or `beat` (beats from the clip's start); with neither it is pinned where it plays now. An entry with `id` moves that marker instead (its sample point too if `sample_seconds` is given). `snap` (beats, e.g. 1 or 0.25) rounds each place to that grid of the arrangement. Markers keep their order: one moved past a neighbour stops next to it. `replace: true` removes the existing markers first. Turns warp on if it was off. Answers the clip's warp as get_warp does.",
            input_schema: || json!({ "type": "object", "properties": {
                "clip": { "type": ["integer", "string"], "description": "Audio clip id or name" },
                "markers": { "type": "array", "items": { "type": "object", "properties": {
                    "id": { "type": "integer", "description": "A marker to move" },
                    "sample_seconds": { "type": "number" },
                    "at": { "type": ["number", "string"], "description": "Arrangement position: beats or \"bar.beat\"" },
                    "beat": { "type": "number", "description": "Or beats from the clip's start" },
                } } },
                "snap": { "type": "number", "description": "Grid in beats" },
                "replace": { "type": "boolean" },
            }, "required": ["clip", "markers"] }),
            call: set_warp_markers,
        },
        Tool {
            name: "remove_warp_markers",
            description: "Remove warp markers from an audio clip in one undoable step: the ids in `markers`, or all of them when it is left out. The clip keeps following the tempo from where its start plays. Answers the clip's warp as get_warp does.",
            input_schema: || json!({ "type": "object", "properties": {
                "clip": { "type": ["integer", "string"], "description": "Audio clip id or name" },
                "markers": { "type": "array", "items": { "type": "integer" } },
            }, "required": ["clip"] }),
            call: remove_warp_markers,
        },
    ]
}

pub(crate) fn audio_clip(p: &Project, a: &Value) -> Result<Id, String> {
    let id = resolve::clip_arg(p, a, "clip")?;
    match p.clip(id).map(|c| &c.content) {
        Some(ClipContent::Audio { .. }) => Ok(id),
        _ => Err(format!("clip {id} holds notes, not audio")),
    }
}

/// The clip's sample, offset and warp.
pub(crate) fn audio_of(p: &Project, clip: Id) -> (Beats, &str, f64, &Warp) {
    let c = p.clip(clip).expect("an audio clip");
    match &c.content {
        ClipContent::Audio {
            source,
            offset_seconds,
            warp,
            ..
        } => (c.start, source, *offset_seconds, warp),
        ClipContent::Midi { .. } => unreachable!(),
    }
}

fn round(x: f64, places: i32) -> f64 {
    let k = 10f64.powi(places);
    (x * k).round() / k
}

/// What get_warp answers.
pub fn describe(p: &Project, clip: Id) -> Value {
    let (start, _, offset, w) = audio_of(p, clip);
    let bpb = beats_per_bar(p.time_signature);
    let markers: Vec<Value> = w
        .markers
        .iter()
        .enumerate()
        .map(|(i, m)| {
            let mut v = json!({
                "id": m.id,
                "sample_seconds": round(m.sample_seconds, 4),
                "beat": round(m.beat, 4),
                "at": format_position((start + m.beat).max(0.0), bpb),
            });
            if let Some(n) = w.markers.get(i + 1) {
                let ds = n.sample_seconds - m.sample_seconds;
                if ds > 0.0 {
                    v["segment_bpm"] = json!(round((n.beat - m.beat) / ds * 60.0, 2));
                }
            }
            v
        })
        .collect();
    let map = w.map(offset, p.tempo_bpm);
    json!({
        "clip": clip,
        "warp": w.enabled,
        "original_bpm": w.original_bpm,
        "mode": w.mode.name(),
        "transpose": w.transpose,
        "cents": w.cents,
        "preserve_formants": w.preserve_formants,
        "offset_seconds": round(offset, 4),
        // What plays at the clip's start, and the sample's tempo there.
        "start_bpm": round(map.beats_per_second_at(0.0) * 60.0, 2),
        "markers": markers,
    })
}

/// A clip's warp and pitch as list_clips and get_audio_clip give it, `None` for a plain clip.
pub fn brief(w: &Warp) -> Option<Value> {
    (!w.is_plain()).then(|| {
        json!({
            "enabled": w.enabled,
            "original_bpm": w.original_bpm,
            "mode": w.mode.name(),
            "markers": w.markers.len(),
            "transpose": w.transpose,
            "cents": w.cents,
            "preserve_formants": w.preserve_formants,
        })
    })
}

/// A clip's warp and pitch in a few words ("warped from 96 bpm (beats), 4 markers, +3 st"),
/// `None` for a plain clip.
pub fn summary(w: &Warp) -> Option<String> {
    let mut parts = Vec::new();
    if w.enabled {
        let from = w
            .original_bpm
            .map_or(String::new(), |b| format!(" from {} bpm", round(b, 2)));
        parts.push(format!("warped{from} ({})", w.mode.name()));
        match w.markers.len() {
            0 => {}
            1 => parts.push("1 marker".into()),
            n => parts.push(format!("{n} markers")),
        }
    }
    let semis = w.transpose as f64;
    if semis != 0.0 || w.cents != 0.0 {
        let mut p = String::new();
        if semis != 0.0 {
            p.push_str(&format!("{semis:+} st"));
        }
        if w.cents != 0.0 {
            if !p.is_empty() {
                p.push(' ');
            }
            p.push_str(&format!("{:+} ct", w.cents));
        }
        if w.preserve_formants {
            p.push_str(", formants kept");
        }
        parts.push(p);
    }
    (!parts.is_empty()).then(|| parts.join(", "))
}

fn mode_arg(a: &Value) -> Result<Option<WarpMode>, String> {
    match args::opt_str(a, "mode")? {
        None => Ok(None),
        Some(m) => WarpMode::ALL
            .into_iter()
            .find(|x| x.name() == m.trim().to_lowercase())
            .map(Some)
            .ok_or_else(|| format!("unknown mode {m:?}: tonal, beats or repitch")),
    }
}

/// The sample's tempo: the one its name states, else estimated from its audio (always estimated
/// when the caller says between which tempos).
fn detect_bpm(ctx: &Ctx, source: &str, a: &Value) -> Result<f64, String> {
    let min = args::in_range("min_bpm", args::f64_or(a, "min_bpm", 70.0)?, 20.0, 400.0)?;
    let max = args::in_range("max_bpm", args::f64_or(a, "max_bpm", 180.0)?, 20.0, 400.0)?;
    if max < min * 1.1 {
        return Err(format!(
            "max_bpm ({max}) must be at least 10% above min_bpm ({min})"
        ));
    }
    let path = Path::new(source.trim());
    if a.get("min_bpm").is_none() && a.get("max_bpm").is_none() {
        let stem = path.file_stem().and_then(|s| s.to_str());
        if let Some(bpm) = stem.and_then(studio_library::analysis::bpm_in_name) {
            return Ok(bpm);
        }
    }
    let path = if path.is_absolute() {
        path.to_path_buf()
    } else {
        ctx.data_dir.join(path)
    };
    let audio = studio_engine::wav::read(&path)
        .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    estimate(&audio, min, max)
        .map(|e| e.bpm)
        .ok_or_else(|| "no clear tempo in the audio: give original_bpm".to_string())
}

fn warp_clip(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let clip = audio_clip(p, a)?;
    let (_, source, _, _) = audio_of(p, clip);
    let source = source.to_string();
    let mut original_bpm = args::opt_f64(a, "original_bpm")?;
    let mut detected = None;
    if args::bool_or(a, "detect", false)? {
        if original_bpm.is_some() {
            return Err("give `original_bpm` or `detect`, not both".into());
        }
        let bpm = detect_bpm(ctx, &source, a)?;
        original_bpm = Some(bpm);
        detected = Some(bpm);
    }
    let enabled = args::opt_bool(a, "warp")?;
    let mode = mode_arg(a)?;
    let transpose = args::opt_f64(a, "transpose")?.map(|v| v as f32);
    let cents = args::opt_f64(a, "cents")?.map(|v| v as f32);
    let preserve_formants = args::opt_bool(a, "preserve_formants")?;
    let mut plan = Plan::new(ctx);
    if enabled.is_some() || original_bpm.is_some() || mode.is_some() {
        plan.push(Command::SetAudioWarp {
            clip,
            enabled,
            original_bpm,
            mode,
        })?;
    }
    if transpose.is_some() || cents.is_some() || preserve_formants.is_some() {
        plan.push(Command::SetAudioPitch {
            clip,
            transpose,
            cents,
            preserve_formants,
        })?;
    }
    if args::bool_or(a, "song_tempo", false)? {
        let (_, _, _, w) = audio_of(plan.project(), clip);
        let bpm = w
            .original_bpm
            .ok_or("`song_tempo` needs the clip's original tempo: give original_bpm or detect")?;
        plan.push(Command::SetTempo { bpm })?;
    }
    if args::bool_or(a, "fit", false)? {
        let length = fitted_length(ctx, plan.project(), clip)?;
        plan.push(Command::ResizeClip { clip, length })?;
    }
    if plan.is_empty() {
        return Err(
            "nothing to change: give warp, original_bpm, detect, mode, transpose, cents, preserve_formants, fit or song_tempo"
                .into(),
        );
    }
    plan.commit(ctx)?;
    let mut out = describe(ctx.session.project(), clip);
    if let Some(bpm) = detected {
        out["detected_bpm"] = json!(bpm);
    }
    Ok(reply(ctx, out))
}

/// The length (beats) at which a warped clip ends where its sample ends.
fn fitted_length(ctx: &Ctx, p: &Project, clip: Id) -> Result<Beats, String> {
    let (_, source, offset, w) = audio_of(p, clip);
    if !w.enabled {
        return Err("`fit` needs warp on: give `warp: true` with it".into());
    }
    let path = Path::new(source.trim());
    let path = if path.is_absolute() {
        path.to_path_buf()
    } else {
        ctx.data_dir.join(path)
    };
    let audio = studio_engine::wav::read(&path)
        .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let end = w.map(offset, p.tempo_bpm).beat_at(audio.seconds());
    if !(end.is_finite() && end > 1e-3) {
        return Err("the sample ends before the clip starts: nothing to fit".into());
    }
    // To a thousandth of a beat, so a loop fits exactly and reads back cleanly.
    Ok((end * 1000.0).round() / 1000.0)
}

fn set_warp_markers(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let clip = audio_clip(p, a)?;
    let bpb = beats_per_bar(p.time_signature);
    let list = a
        .get("markers")
        .and_then(Value::as_array)
        .ok_or("`markers` is a list of {sample_seconds, at or beat} or {id, at or beat}")?;
    let snap = args::opt_f64(a, "snap")?;
    if let Some(g) = snap {
        if !(g.is_finite() && g > 0.0) {
            return Err("`snap` is a grid in beats, above 0".into());
        }
    }
    let mut plan = Plan::new(ctx);
    if !audio_of(plan.project(), clip).3.enabled {
        plan.push(Command::SetAudioWarp {
            clip,
            enabled: Some(true),
            original_bpm: None,
            mode: None,
        })?;
    }
    if args::bool_or(a, "replace", false)? {
        let ids: Vec<Id> = audio_of(plan.project(), clip)
            .3
            .markers
            .iter()
            .map(|m| m.id)
            .collect();
        for marker in ids {
            plan.push(Command::RemoveWarpMarker { clip, marker })?;
        }
    }
    for (i, m) in list.iter().enumerate() {
        let at = |e: String| format!("markers[{i}]: {e}");
        let start = plan.project().clip(clip).map_or(0.0, |c| c.start);
        let beat = match (m.get("at"), args::opt_f64(m, "beat").map_err(at)?) {
            (Some(v), _) if !v.is_null() => Some(parse_position(v, bpb).map_err(at)? - start),
            (_, b) => b,
        };
        let sample_seconds = args::opt_f64(m, "sample_seconds").map_err(at)?;
        match args::opt_u64(m, "id").map_err(at)? {
            Some(marker) => {
                let w = audio_of(plan.project(), clip).3;
                let old = w
                    .marker(marker)
                    .ok_or_else(|| at(format!("clip {clip} has no warp marker {marker}")))?;
                plan.push(Command::MoveWarpMarker {
                    clip,
                    marker,
                    beat: beat.unwrap_or(old.beat),
                    sample_seconds,
                    snap,
                })
                .map_err(at)?;
            }
            None => {
                let sample_seconds = sample_seconds
                    .ok_or_else(|| at("a new marker needs `sample_seconds`".into()))?;
                plan.push(Command::AddWarpMarker {
                    clip,
                    sample_seconds,
                    beat,
                    snap,
                })
                .map_err(at)?;
            }
        }
    }
    plan.commit(ctx)?;
    let out = describe(ctx.session.project(), clip);
    Ok(reply(ctx, out))
}

fn remove_warp_markers(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let clip = audio_clip(p, a)?;
    let ids: Vec<Id> = match a.get("markers") {
        Some(v) if !v.is_null() => serde_json::from_value(v.clone())
            .map_err(|_| "`markers` is a list of marker ids".to_string())?,
        _ => audio_of(p, clip).3.markers.iter().map(|m| m.id).collect(),
    };
    let mut plan = Plan::new(ctx);
    for marker in ids {
        plan.push(Command::RemoveWarpMarker { clip, marker })?;
    }
    plan.commit(ctx)?;
    let out = describe(ctx.session.project(), clip);
    Ok(reply(ctx, out))
}

#[cfg(test)]
mod tests {
    use crate::testing::Studio;
    use serde_json::json;
    use studio_core::{Actor, Command, Source, TrackKind};

    fn studio_with_loop() -> (Studio, u64) {
        let mut s = Studio::new();
        let me = Actor::human();
        let t = s
            .session
            .execute(
                &me,
                Source::Ui,
                Command::AddTrack {
                    name: "Drums".into(),
                    kind: TrackKind::Audio,
                    color: None,
                    index: None,
                },
            )
            .unwrap()
            .created[0];
        let c = s
            .session
            .execute(
                &me,
                Source::Ui,
                Command::AddAudioClip {
                    track: t,
                    start: 4.0,
                    length: 8.0,
                    source: "break.wav".into(),
                    name: Some("Break".into()),
                },
            )
            .unwrap()
            .created[0];
        (s, c)
    }

    #[test]
    fn warps_a_clip_and_sets_its_pitch_in_one_step() {
        let (mut s, c) = studio_with_loop();
        let v = s.ok(
            "warp_clip",
            json!({ "clip": "Break", "warp": true, "original_bpm": 96, "mode": "beats", "transpose": -3, "cents": 10 }),
        );
        assert_eq!(v["warp"], true);
        assert_eq!(v["original_bpm"], 96.0);
        assert_eq!(v["mode"], "beats");
        assert_eq!(v["transpose"], -3.0);
        assert_eq!(v["start_bpm"], 96.0);
        assert!(s
            .call("warp_clip", json!({ "clip": c, "mode": "stretchy" }))
            .unwrap_err()
            .contains("unknown mode"));
        assert!(s.call("warp_clip", json!({ "clip": c })).is_err());
        s.ok("undo", json!({}));
        assert_eq!(s.ok("get_warp", json!({ "clip": c }))["warp"], false);
    }

    #[test]
    fn fit_resizes_a_warped_loop_to_its_bars() {
        let (mut s, c) = studio_with_loop();
        std::fs::create_dir_all(&s.data_dir).unwrap();
        // 7.5 s of audio: 12 beats at 96 bpm, so 3 bars once warped (the clip is 2).
        let tone = studio_engine::Stereo {
            sample_rate: 48_000,
            left: vec![0.1; 360_000],
            right: vec![0.1; 360_000],
        };
        studio_engine::wav::write(&s.data_dir.join("break.wav"), &tone).unwrap();
        assert!(s
            .call("warp_clip", json!({ "clip": c, "fit": true }))
            .unwrap_err()
            .contains("needs warp on"));
        s.ok(
            "warp_clip",
            json!({ "clip": c, "warp": true, "original_bpm": 96, "fit": true }),
        );
        assert_eq!(s.project().clip(c).unwrap().length, 12.0);
        // One step: undo takes the warp and the resize back together.
        s.ok("undo", json!({}));
        assert_eq!(s.project().clip(c).unwrap().length, 8.0);
        assert_eq!(s.ok("get_warp", json!({ "clip": c }))["warp"], false);
        std::fs::remove_dir_all(&s.data_dir).ok();
    }

    #[test]
    fn song_tempo_takes_the_clips_original_tempo() {
        let (mut s, c) = studio_with_loop();
        assert!(s
            .call("warp_clip", json!({ "clip": c, "song_tempo": true }))
            .unwrap_err()
            .contains("original tempo"));
        s.ok(
            "warp_clip",
            json!({ "clip": c, "original_bpm": 96, "song_tempo": true }),
        );
        assert_eq!(s.project().tempo_bpm, 96.0);
        s.ok("undo", json!({}));
        assert_eq!(s.project().tempo_bpm, 120.0);
    }

    fn agents_see_a_clips_warp_in_describe_and_list_clips() {
        let (mut s, c) = studio_with_loop();
        s.ok(
            "warp_clip",
            json!({ "clip": c, "warp": true, "original_bpm": 96, "mode": "beats", "transpose": 3 }),
        );
        let d = s.ok("describe_project", json!({ "detail": "full" }));
        let text = d.to_string();
        assert!(text.contains("warped from 96 bpm (beats), +3 st"), "{text}");
        let l = s.ok("list_clips", json!({}));
        assert_eq!(l["clips"][0]["warp"]["original_bpm"], 96.0);
        assert_eq!(l["clips"][0]["warp"]["transpose"], 3.0);
        let g = s.ok("get_audio_clip", json!({ "clip": c }));
        assert_eq!(g["warp"]["mode"], "beats");
        assert_eq!(
            super::summary(&studio_core::Warp::default()),
            None,
            "a plain clip says nothing"
        );
    }

    #[test]
    fn detects_the_original_tempo_from_the_audio() {
        let (mut s, c) = studio_with_loop();
        // Clicks at 100 bpm for 8 s.
        let sr = 48_000u32;
        let mut left = vec![0.0f32; 8 * sr as usize];
        let every = (sr as f64 * 0.6) as usize;
        for start in (0..left.len()).step_by(every) {
            for (k, x) in left[start..].iter_mut().take(400).enumerate() {
                *x = (1.0 - k as f32 / 400.0) * if k % 2 == 0 { 0.8 } else { -0.8 };
            }
        }
        std::fs::create_dir_all(&s.data_dir).unwrap();
        studio_engine::wav::write(
            &s.data_dir.join("break.wav"),
            &studio_engine::Stereo {
                sample_rate: sr,
                right: left.clone(),
                left,
            },
        )
        .unwrap();
        let v = s.ok(
            "warp_clip",
            json!({ "clip": c, "warp": true, "detect": true }),
        );
        let bpm = v["detected_bpm"].as_f64().unwrap();
        assert!((bpm - 100.0).abs() < 1.5, "{bpm}");
        assert_eq!(v["original_bpm"], v["detected_bpm"]);
        std::fs::remove_dir_all(&s.data_dir).ok();
    }

    #[test]
    fn a_tempo_in_the_file_name_wins_over_an_estimate() {
        let (mut s, _) = studio_with_loop();
        let track = s.session.project().tracks[0].id;
        let c = s
            .session
            .execute(
                &Actor::human(),
                Source::Ui,
                Command::AddAudioClip {
                    track,
                    start: 16.0,
                    length: 8.0,
                    source: "samples/Bassline 120 BPM Em-85ba00.flac".into(),
                    name: None,
                },
            )
            .unwrap()
            .created[0];
        // There is no such file: the name is enough.
        let v = s.ok(
            "warp_clip",
            json!({ "clip": c, "warp": true, "detect": true }),
        );
        assert_eq!(v["original_bpm"], 120.0);
        assert_eq!(v["warp"], true);
    }

    #[test]
    fn markers_are_added_snapped_moved_and_removed() {
        let (mut s, c) = studio_with_loop();
        s.ok(
            "warp_clip",
            json!({ "clip": c, "warp": true, "original_bpm": 120 }),
        );
        let v = s.ok(
            "set_warp_markers",
            json!({ "clip": c, "snap": 1, "markers": [
                { "sample_seconds": 0.0, "at": "2.1" },
                { "sample_seconds": 2.0, "at": 8.4 },
            ] }),
        );
        let m = v["markers"].as_array().unwrap();
        assert_eq!(m.len(), 2);
        assert_eq!(m[0]["beat"], 0.0);
        assert_eq!(m[0]["at"], "2.1");
        // 8.4 snaps to 8: 4 beats after the first marker in 2 s, so 120 bpm.
        assert_eq!(m[1]["beat"], 4.0);
        assert_eq!(m[0]["segment_bpm"], 120.0);
        let id = m[1]["id"].as_u64().unwrap();
        let v = s.ok(
            "set_warp_markers",
            json!({ "clip": c, "markers": [{ "id": id, "beat": 2.0 }] }),
        );
        // Squeezed into 2 beats: the sample now plays at 60 bpm there.
        assert_eq!(v["markers"][0]["segment_bpm"], 60.0);
        assert!(s
            .call(
                "set_warp_markers",
                json!({ "clip": c, "markers": [{ "at": 3 }] })
            )
            .unwrap_err()
            .contains("markers[0]"));
        let v = s.ok("remove_warp_markers", json!({ "clip": c, "markers": [id] }));
        assert_eq!(v["markers"].as_array().unwrap().len(), 1);
        let v = s.ok("remove_warp_markers", json!({ "clip": c }));
        assert!(v["markers"].as_array().unwrap().is_empty());
        s.ok("undo", json!({}));
        assert_eq!(
            s.ok("get_warp", json!({ "clip": c }))["markers"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
    }
}
