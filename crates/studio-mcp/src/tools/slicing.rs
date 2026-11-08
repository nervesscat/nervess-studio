//! Transients and slicing: find the hits in an audio clip, cut it at them, turn them into MIDI,
//! or slice the clip into a sampler with one key per slice and a MIDI clip that plays it back.

use crate::notation::{beats_per_bar, format_position};
use crate::plan::{reply, Plan};
use crate::{args, resolve, Ctx, Tool};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use studio_core::{Beats, Clip, ClipContent, Command, Id, NoteSpec, Project, TrackKind};
use studio_engine::clip_audio::{mono, render_clip};
use studio_engine::samples::SampleCache;
use studio_engine::transients::{self, Settings, Transient};
use studio_engine::Stereo;

/// Rate clips are rendered at for analysis and slices.
pub(crate) const RATE: u32 = 48_000;
/// The sampler's keys run from here up, one slice each.
const FIRST_NOTE: u8 = 36;

fn settings_schema() -> serde_json::Map<String, Value> {
    let v = json!({
        "clip": { "type": ["integer", "string"], "description": "Audio clip id or name" },
        "sensitivity": { "type": "number", "minimum": 0, "maximum": 1, "description": "0..1, default 0.5; higher finds softer hits" },
        "min_gap_ms": { "type": "number", "minimum": 1, "description": "Hits closer than this to the previous are dropped; default 50" },
    });
    v.as_object().unwrap().clone()
}

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "detect_transients",
            description: "Find the hits (transients) in an audio clip, as it plays (fades, reverse and gain included). Answers each as {at_seconds (into the clip), beat (song position), at (\"bar.beat\"), strength 0..1}. `sensitivity` 0..1 (default 0.5) finds softer hits when higher; `min_gap_ms` (default 50) merges hits closer than that. Nothing changes.",
            input_schema: || {
                let p = settings_schema();
                json!({ "type": "object", "properties": p, "required": ["clip"] })
            },
            call: detect_transients,
        },
        Tool {
            name: "slice_clip",
            description: "Cut an audio clip into pieces, in one undoable step: at its transients (default, see detect_transients), or with `grid` (beats, e.g. 0.25 for 16ths) at every grid line. The cuts land on zero crossings at transients so they do not click. Answers the pieces' clip ids in order.",
            input_schema: || {
                let mut p = settings_schema();
                p.insert("grid".into(), json!({ "type": "number", "description": "Cut every this many beats instead of at transients" }));
                json!({ "type": "object", "properties": p, "required": ["clip"] })
            },
            call: slice_clip,
        },
        Tool {
            name: "transients_to_midi",
            description: "Turn an audio clip's hits into MIDI notes (groove extraction, or a trigger track for drum replacement), one undoable step: a MIDI clip at the same place on `track` (an instrument track, id or name), or on a new instrument track (with `instrument`, default synth.drumkit) when `track` is left out. Each hit becomes a `pitch` note (default 36, a kick) with velocity from its strength, `note_length` beats long (default 0.25).",
            input_schema: || {
                let mut p = settings_schema();
                p.insert("track".into(), json!({ "type": ["integer", "string"], "description": "Instrument track for the MIDI clip; default a new one" }));
                p.insert("instrument".into(), json!({ "type": "string", "description": "Instrument of the new track, default synth.drumkit" }));
                p.insert("pitch".into(), json!({ "type": "integer", "minimum": 0, "maximum": 127 }));
                p.insert("note_length".into(), json!({ "type": "number", "minimum": 0.01 }));
                json!({ "type": "object", "properties": p, "required": ["clip"] })
            },
            call: transients_to_midi,
        },
        Tool {
            name: "slice_to_sampler",
            description: "Slice an audio clip at its transients (or every `grid` beats) into a sampler: each slice is written to a WAV file and mapped to its own key of a synth.sampler (from C1 = 36 up, one-shot) on a new instrument track, with a MIDI clip at the clip's place that plays the slices back as they were. Rearrange the notes to remix the loop. The original clip is muted unless `keep_original` is true. One undoable step; answers the track, the sampler, the MIDI clip and the slices.",
            input_schema: || {
                let mut p = settings_schema();
                p.insert("grid".into(), json!({ "type": "number", "description": "Slice every this many beats instead of at transients" }));
                p.insert("name".into(), json!({ "type": "string", "description": "Name of the new track; default the clip's name + \" slices\"" }));
                p.insert("keep_original".into(), json!({ "type": "boolean", "description": "Leave the audio clip playing too (default false: it is muted by muting its track if it is alone there, else left as is)" }));
                json!({ "type": "object", "properties": p, "required": ["clip"] })
            },
            call: slice_to_sampler,
        },
    ]
}

/// Where audio clips' relative sample paths resolve: next to the open project's file, else in
/// `<data>/projects`, as the studio's engine resolves them.
pub(crate) fn sample_dir(ctx: &Ctx) -> PathBuf {
    let data = std::path::absolute(&ctx.data_dir).unwrap_or_else(|_| ctx.data_dir.clone());
    ctx.host
        .as_ref()
        .and_then(|h| h.project_file())
        .and_then(|f| f.parent().map(Path::to_path_buf))
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or_else(|| data.join("projects"))
}

pub(crate) fn audio_clip(p: &Project, a: &Value) -> Result<Clip, String> {
    let id = resolve::clip_arg(p, a, "clip")?;
    let c = p.clip(id).ok_or("no such clip")?;
    match c.content {
        ClipContent::Audio { .. } => Ok(c.clone()),
        ClipContent::Midi { .. } => Err(format!("clip {id} holds notes, not audio")),
    }
}

pub(crate) fn clip_audio(ctx: &Ctx, clip: &Clip) -> Result<Stereo, String> {
    let mut cache = SampleCache::new();
    cache.set_base_dir(Some(sample_dir(ctx)));
    render_clip(ctx.session.project(), clip, RATE, &mut cache).ok_or_else(|| {
        let ClipContent::Audio { source, .. } = &clip.content else {
            unreachable!()
        };
        match cache.error(source) {
            Some(e) => format!("cannot read the clip's audio: {e}"),
            None => "cannot read the clip's audio".to_string(),
        }
    })
}

fn settings(a: &Value) -> Result<Settings, String> {
    let sensitivity = args::in_range(
        "sensitivity",
        args::f64_or(a, "sensitivity", 0.5)?,
        0.0,
        1.0,
    )?;
    let gap = args::in_range(
        "min_gap_ms",
        args::f64_or(a, "min_gap_ms", 50.0)?,
        1.0,
        10_000.0,
    )?;
    Ok(Settings {
        sensitivity: sensitivity as f32,
        min_gap_seconds: gap / 1000.0,
    })
}

/// The song beat `seconds` into `clip`.
pub(crate) fn beat_at(p: &Project, clip: &Clip, seconds: f64) -> Beats {
    p.seconds_to_beats(p.beats_to_seconds(clip.start) + seconds)
}

fn hits(ctx: &Ctx, clip: &Clip, a: &Value) -> Result<(Stereo, Vec<Transient>), String> {
    let audio = clip_audio(ctx, clip)?;
    let found = transients::detect(&mono(&audio), RATE, settings(a)?);
    Ok((audio, found))
}

/// Cut points inside the clip, as (seconds into the clip, strength): at transients, or on a
/// beat grid when `grid` is given. The clip's own start is never one.
fn cut_points(ctx: &Ctx, clip: &Clip, a: &Value) -> Result<(Stereo, Vec<(f64, f32)>), String> {
    const EDGE: f64 = 0.005;
    let p = ctx.session.project();
    let length = p.beats_to_seconds(clip.start + clip.length) - p.beats_to_seconds(clip.start);
    let (audio, points) = match args::opt_f64(a, "grid")? {
        Some(g) => {
            let g = args::in_range("grid", g, 1.0 / 64.0, 64.0)?;
            let audio = clip_audio(ctx, clip)?;
            let start = p.beats_to_seconds(clip.start);
            let n = (clip.length / g).ceil() as usize;
            let pts: Vec<(f64, f32)> = (1..n)
                .map(|i| (p.beats_to_seconds(clip.start + i as f64 * g) - start, 1.0))
                .collect();
            (audio, pts)
        }
        None => {
            let (audio, found) = hits(ctx, clip, a)?;
            let pts = found
                .iter()
                .map(|t| (t.frame as f64 / RATE as f64, t.strength))
                .collect();
            (audio, pts)
        }
    };
    let points = points
        .into_iter()
        .filter(|(s, _)| *s > EDGE && *s < length - EDGE)
        .collect();
    Ok((audio, points))
}

fn detect_transients(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let clip = audio_clip(ctx.session.project(), a)?;
    let (_, found) = hits(ctx, &clip, a)?;
    let p = ctx.session.project();
    let bpb = beats_per_bar(p.time_signature);
    let list: Vec<Value> = found
        .iter()
        .map(|t| {
            let s = t.frame as f64 / RATE as f64;
            let beat = beat_at(p, &clip, s);
            json!({
                "at_seconds": (s * 10_000.0).round() / 10_000.0,
                "beat": (beat * 10_000.0).round() / 10_000.0,
                "at": format_position(beat, bpb),
                "strength": (t.strength * 100.0).round() / 100.0,
            })
        })
        .collect();
    Ok(json!({ "clip": clip.id, "count": list.len(), "transients": list }))
}

fn slice_clip(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let clip = audio_clip(ctx.session.project(), a)?;
    let (_, points) = cut_points(ctx, &clip, a)?;
    if points.is_empty() {
        return Err("no cut points inside the clip: raise `sensitivity` or give a `grid`".into());
    }
    let mut plan = Plan::new(ctx);
    let mut pieces = vec![clip.id];
    let mut last = clip.start;
    for (s, _) in &points {
        let at = beat_at(plan.project(), &clip, *s);
        if at <= last + 1e-6 {
            continue;
        }
        let right = plan.create(Command::SplitClip {
            clip: *pieces.last().unwrap(),
            at,
        })?;
        pieces.push(right);
        last = at;
    }
    plan.commit(ctx)?;
    Ok(reply(
        ctx,
        json!({ "pieces": pieces, "count": pieces.len() }),
    ))
}

/// A new instrument track named `name` with `instrument`; answers (track, instrument device).
fn new_instrument_track(plan: &mut Plan, name: &str, instrument: &str) -> Result<(Id, Id), String> {
    let track = plan.create(Command::AddTrack {
        name: name.to_string(),
        kind: TrackKind::Instrument,
        color: None,
        index: None,
    })?;
    plan.push(Command::SetInstrument {
        track,
        kind: instrument.to_string(),
        name: None,
    })?;
    let device = plan
        .project()
        .track(track)
        .and_then(|t| t.instrument.as_ref())
        .map(|d| d.id)
        .ok_or("the track has no instrument")?;
    Ok((track, device))
}

fn transients_to_midi(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let clip = audio_clip(p, a)?;
    let pitch = args::opt_u64(a, "pitch")?.unwrap_or(36);
    if pitch > 127 {
        return Err("`pitch` must be 0..127".into());
    }
    let note_length = args::in_range(
        "note_length",
        args::f64_or(a, "note_length", 0.25)?,
        0.01,
        64.0,
    )?;
    let track = match a.get("track").filter(|v| !v.is_null()) {
        Some(v) => {
            let t = resolve::track(p, v)?;
            if p.track(t).map(|t| t.kind) != Some(TrackKind::Instrument) {
                return Err("`track` must be an instrument track".into());
            }
            Some(t)
        }
        None => None,
    };
    let (_, found) = hits(ctx, &clip, a)?;
    if found.is_empty() {
        return Err("no transients found: raise `sensitivity`".into());
    }
    let instrument = args::opt_str(a, "instrument")?.unwrap_or("synth.drumkit");
    let mut plan = Plan::new(ctx);
    let track = match track {
        Some(t) => t,
        None => new_instrument_track(&mut plan, &format!("{} hits", clip.name), instrument)?.0,
    };
    let midi = plan.create(Command::AddMidiClip {
        track,
        start: clip.start,
        length: clip.length,
        name: Some(format!("{} hits", clip.name)),
    })?;
    let notes: Vec<NoteSpec> = found
        .iter()
        .map(|t| {
            let start = beat_at(plan.project(), &clip, t.frame as f64 / RATE as f64) - clip.start;
            NoteSpec {
                pitch: pitch as u8,
                start: start.max(0.0),
                length: note_length.min(clip.length - start).max(0.01),
                velocity: 0.4 + 0.6 * t.strength,
            }
        })
        .filter(|n| n.start < clip.length)
        .collect();
    let count = notes.len();
    plan.push(Command::AddNotes { clip: midi, notes })?;
    plan.commit(ctx)?;
    Ok(reply(
        ctx,
        json!({ "track": track, "clip": midi, "notes": count }),
    ))
}

/// A file name piece from a clip name.
fn slug(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let s = s.trim_matches('-').to_string();
    if s.is_empty() {
        "clip".into()
    } else {
        s
    }
}

fn slice_to_sampler(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let clip = audio_clip(ctx.session.project(), a)?;
    let (audio, points) = cut_points(ctx, &clip, a)?;
    let mut edges: Vec<usize> = vec![0];
    for (s, _) in &points {
        let f = (s * RATE as f64) as usize;
        if f > *edges.last().unwrap() {
            edges.push(f);
        }
    }
    edges.push(audio.len());
    let slices = edges.len() - 1;
    let max = (127 - FIRST_NOTE) as usize + 1;
    if slices > max {
        return Err(format!(
            "{slices} slices is more than the sampler's {max} keys: lower `sensitivity`, raise `min_gap_ms` or use a coarser `grid`"
        ));
    }
    // The slice files go in a folder next to the project's audio.
    let dir = sample_dir(ctx).join("slices");
    std::fs::create_dir_all(&dir).map_err(|e| format!("cannot make {}: {e}", dir.display()))?;
    let stem = format!("{}-{}", slug(&clip.name), clip.id);
    let mut files = Vec::with_capacity(slices);
    for i in 0..slices {
        let (a0, a1) = (edges[i], edges[i + 1]);
        let piece = Stereo {
            sample_rate: RATE,
            left: audio.left[a0..a1].to_vec(),
            right: audio.right[a0..a1].to_vec(),
        };
        let path = dir.join(format!("{stem}-{:03}.wav", i + 1));
        studio_engine::wav::write(&path, &piece)
            .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
        files.push(path);
    }

    let name = args::opt_str(a, "name")?
        .map(str::to_string)
        .unwrap_or_else(|| format!("{} slices", clip.name));
    let mut plan = Plan::new(ctx);
    let (track, sampler) = new_instrument_track(&mut plan, &name, "synth.sampler")?;
    // Each slice plays as it was: one-shot, no filter, unity gain, at its own pitch.
    for (param, value) in [
        ("one_shot", 1.0),
        ("cutoff", 20_000.0),
        ("gain", 0.0),
        ("attack", 0.0),
        ("release", 0.01),
        ("vel_sens", 0.0),
    ] {
        plan.push(Command::SetParam {
            device: sampler,
            param: param.into(),
            value,
        })?;
    }
    for (i, path) in files.iter().enumerate() {
        let key = FIRST_NOTE as usize + i;
        plan.push(Command::SetDeviceData {
            device: sampler,
            key: format!("zone.s{:03}", i + 1),
            value: format!("{key} {key} {key} {}", path.display()),
        })?;
    }
    let midi = plan.create(Command::AddMidiClip {
        track,
        start: clip.start,
        length: clip.length,
        name: Some(name.clone()),
    })?;
    let mut notes = Vec::with_capacity(slices);
    for i in 0..slices {
        let p = plan.project();
        let from = beat_at(p, &clip, edges[i] as f64 / RATE as f64) - clip.start;
        let to = beat_at(p, &clip, edges[i + 1] as f64 / RATE as f64) - clip.start;
        notes.push(NoteSpec {
            pitch: FIRST_NOTE + i as u8,
            start: from.max(0.0),
            length: (to - from).max(0.01),
            velocity: 1.0,
        });
    }
    plan.push(Command::AddNotes { clip: midi, notes })?;
    let keep = args::bool_or(a, "keep_original", false)?;
    let alone = plan
        .project()
        .clips
        .iter()
        .filter(|c| c.track == clip.track)
        .count()
        == 1;
    let muted = !keep && alone;
    if muted {
        plan.push(Command::SetTrackMute {
            track: clip.track,
            mute: true,
        })?;
    }
    plan.commit(ctx)?;
    let list: Vec<Value> = (0..slices)
        .map(|i| {
            json!({
                "note": FIRST_NOTE as usize + i,
                "file": files[i],
                "seconds": (edges[i + 1] - edges[i]) as f64 / RATE as f64,
            })
        })
        .collect();
    Ok(reply(
        ctx,
        json!({ "track": track, "sampler": sampler, "clip": midi, "original_muted": muted, "slices": list }),
    ))
}

#[cfg(test)]
mod tests {
    use crate::testing::Studio;
    use serde_json::json;
    use studio_core::ClipContent;
    use studio_engine::Stereo;

    /// Four hits a beat apart at 120 bpm (0.5 s) in a 2 s file under the studio's projects dir.
    fn studio_with_loop() -> (Studio, u64) {
        let mut s = Studio::new();
        let dir = s.data_dir.join("projects");
        std::fs::create_dir_all(&dir).unwrap();
        let mut x = vec![0f32; 96_000];
        for k in 0..4 {
            for n in 0..12_000 {
                let env = (-(n as f32) / 1500.0).exp();
                x[k * 24_000 + 100 + n] =
                    0.8 * env * (n as f32 * 150.0 * std::f32::consts::TAU / 48_000.0).sin();
            }
        }
        studio_engine::wav::write(
            &dir.join("loop.wav"),
            &Stereo {
                sample_rate: 48_000,
                left: x.clone(),
                right: x,
            },
        )
        .unwrap();
        s.ok("create_track", json!({ "name": "Loop", "kind": "audio" }));
        let v = s.ok(
            "add_clip",
            json!({ "track": "Loop", "start": 0, "length": 4, "source": "loop.wav" }),
        );
        let id = v["clip"]
            .as_u64()
            .or_else(|| v["clips"][0].as_u64())
            .unwrap();
        (s, id)
    }

    #[test]
    fn finds_the_hits_and_slices_at_them_in_one_step() {
        let (mut s, c) = studio_with_loop();
        let v = s.ok("detect_transients", json!({ "clip": c }));
        assert_eq!(v["count"], 4, "{v}");
        let beat = v["transients"][2]["beat"].as_f64().unwrap();
        assert!((beat - 2.0).abs() < 0.02, "{beat}");
        let v = s.ok("slice_clip", json!({ "clip": c }));
        assert_eq!(v["count"], 4, "{v}");
        assert_eq!(s.project().clips.len(), 4);
        s.ok("undo", json!({}));
        assert_eq!(s.project().clips.len(), 1);
        let v = s.ok("slice_clip", json!({ "clip": c, "grid": 0.5 }));
        assert_eq!(v["count"], 8);
    }

    #[test]
    fn hits_become_midi_notes() {
        let (mut s, c) = studio_with_loop();
        let v = s.ok("transients_to_midi", json!({ "clip": c, "pitch": 38 }));
        assert_eq!(v["notes"], 4);
        let midi = s.project().clip(v["clip"].as_u64().unwrap()).unwrap();
        let ClipContent::Midi { notes } = &midi.content else {
            panic!()
        };
        assert!(notes.iter().all(|n| n.pitch == 38));
        assert!((notes[1].start - 1.0).abs() < 0.02);
    }

    #[test]
    fn slices_into_a_sampler_that_plays_the_loop_back() {
        let (mut s, c) = studio_with_loop();
        let v = s.ok("slice_to_sampler", json!({ "clip": c }));
        let slices = v["slices"].as_array().unwrap();
        assert_eq!(slices.len(), 4, "{v}");
        assert!(std::path::Path::new(slices[0]["file"].as_str().unwrap()).exists());
        assert_eq!(v["original_muted"], true);
        let p = s.project();
        let t = p.track(v["track"].as_u64().unwrap()).unwrap();
        let sampler = t.instrument.as_ref().unwrap();
        assert_eq!(sampler.kind, "synth.sampler");
        assert_eq!(
            sampler
                .data
                .keys()
                .filter(|k| k.starts_with("zone."))
                .count(),
            4
        );
        let midi = p.clip(v["clip"].as_u64().unwrap()).unwrap();
        let ClipContent::Midi { notes } = &midi.content else {
            panic!()
        };
        assert_eq!(
            notes.iter().map(|n| n.pitch).collect::<Vec<_>>(),
            [36, 37, 38, 39]
        );
        // And the whole thing is one undo step.
        s.ok("undo", json!({}));
        assert_eq!(s.project().tracks.len(), 1);
        assert!(!s.project().tracks[0].mute);
    }
}
