//! Consolidating and bouncing audio, and trimming audio clips to zero crossings.
//!
//! - `consolidate_clips` renders an audio track's clips over a range (fades, crossfades and clip
//!   properties applied, no effects) into one new WAV and replaces them with one clip.
//! - `bounce_selection` renders a track (any kind, its effects included) over a range into a new
//!   audio track: MIDI to audio, or printing effects.
//! - `trim_audio_clip` moves an audio clip's edges, landing them on zero crossings, and slips
//!   its content inside the clip.

use super::hints::isolate;
use super::slicing::sample_dir;
use crate::notation::{beats_per_bar, format_position, parse_position};
use crate::plan::{reply, Plan};
use crate::{args, resolve, Ctx, Tool};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use studio_core::{Beats, ClipContent, Command, Id, Project, TrackKind};
use studio_engine::clip_audio::{mono, render_region};
use studio_engine::samples::SampleCache;
use studio_engine::transients::nearest_zero_crossing;
use studio_engine::{Stereo, Syncer};

const RATE: u32 = 48_000;
const EPS: Beats = 1e-6;
/// How far a trim looks for a zero crossing, in seconds.
const SNAP_SECONDS: f64 = 0.005;

/// The longest range bounce_selection renders, as render's longest.
const MAX_BOUNCE_SECONDS: f64 = 600.0;

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "consolidate_clips",
            description: "Consolidate an audio track's clips over a range into one new audio file and one clip, in one undoable step: what plays there (gain, fades, crossfades, reverse, normalize, envelopes; not the track's effects) is written to a WAV and the clips are replaced by a clip of it. Clips crossing the range's edges are cut there. Give `track` with `from`/`to` (beats or \"bar.beat\"), or `clips` (ids or names, all on one track) to consolidate their span. Answers the new clip and file.",
            input_schema: || json!({ "type": "object", "properties": {
                "track": { "type": ["integer", "string"], "description": "Audio track id or name" },
                "from": { "type": ["number", "string"] },
                "to": { "type": ["number", "string"] },
                "clips": { "type": "array", "items": { "type": ["integer", "string"] } },
                "name": { "type": "string", "description": "Name of the new clip" },
            } }),
            call: consolidate_clips,
        },
        Tool {
            name: "bounce_selection",
            description: "Bounce a track (any kind: an instrument track's MIDI through its instrument, or an audio track) over `from`..`to` (beats or \"bar.beat\"; default the track's clips) to a new audio file, placed as a clip on a new audio track below it. `effects` (default true) prints the track's effects; the fader, pan and master are left out. `mute_original` (default true) mutes the source track so the bounce replaces it. One undoable step.",
            input_schema: || json!({ "type": "object", "properties": {
                "track": { "type": ["integer", "string"], "description": "Track id or name" },
                "from": { "type": ["number", "string"] },
                "to": { "type": ["number", "string"] },
                "effects": { "type": "boolean" },
                "mute_original": { "type": "boolean" },
            }, "required": ["track"] }),
            call: bounce_selection,
        },
        Tool {
            name: "trim_audio_clip",
            description: "Trim an audio clip's edges and slip its content, in one undoable step. `start` / `end` move the left / right edge to that song position (beats or \"bar.beat\"); the audio stays where it is in time. `snap` (default \"zero_crossing\") moves each new edge to the nearest zero crossing of the audio within 5 ms so the cut does not click; \"none\" cuts exactly. `slip_seconds` moves the audio inside the clip by that much (positive plays later material at the same place), keeping the clip where it is.",
            input_schema: || json!({ "type": "object", "properties": {
                "clip": { "type": ["integer", "string"], "description": "Audio clip id or name" },
                "start": { "type": ["number", "string"] },
                "end": { "type": ["number", "string"] },
                "snap": { "type": "string", "enum": ["zero_crossing", "none"] },
                "slip_seconds": { "type": "number" },
            }, "required": ["clip"] }),
            call: trim_audio_clip,
        },
    ]
}

fn position(p: &Project, a: &Value, key: &str) -> Result<Option<Beats>, String> {
    let bpb = beats_per_bar(p.time_signature);
    match a.get(key).filter(|v| !v.is_null()) {
        None => Ok(None),
        Some(v) => parse_position(v, bpb).map(Some),
    }
}

/// A new file name under `dir/sub` that is not taken: `<stem>-<n>.wav`.
fn fresh_file(dir: &Path, sub: &str, stem: &str) -> Result<(PathBuf, String), String> {
    let folder = dir.join(sub);
    std::fs::create_dir_all(&folder)
        .map_err(|e| format!("cannot make {}: {e}", folder.display()))?;
    let stem: String = stem
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let stem = stem.trim_matches('-');
    let stem = if stem.is_empty() { "audio" } else { stem };
    for n in 1.. {
        let name = format!("{stem}-{n}.wav");
        let path = folder.join(&name);
        if !path.exists() {
            return Ok((path, format!("{sub}/{name}")));
        }
    }
    unreachable!()
}

fn write(path: &Path, audio: &Stereo) -> Result<(), String> {
    studio_engine::wav::write(path, audio)
        .map_err(|e| format!("cannot write {}: {e}", path.display()))
}

fn consolidate_clips(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let (track, from, to) = if args::has(a, "clips") {
        let ids = a["clips"]
            .as_array()
            .ok_or("`clips` is a list of clip ids or names")?
            .iter()
            .map(|v| resolve::clip(p, v))
            .collect::<Result<Vec<Id>, String>>()?;
        let clips: Vec<_> = ids.iter().filter_map(|id| p.clip(*id)).collect();
        let track = clips.first().ok_or("`clips` is empty")?.track;
        if clips.iter().any(|c| c.track != track) {
            return Err("the clips must all be on one track".into());
        }
        let from = clips.iter().map(|c| c.start).fold(f64::MAX, f64::min);
        let to = clips
            .iter()
            .map(|c| c.start + c.length)
            .fold(f64::MIN, f64::max);
        (track, from, to)
    } else {
        let track = resolve::track_arg(p, a, "track")?;
        let on: Vec<_> = p.clips.iter().filter(|c| c.track == track).collect();
        let from = match position(p, a, "from")? {
            Some(f) => f,
            None => on.iter().map(|c| c.start).fold(f64::MAX, f64::min),
        };
        let to = match position(p, a, "to")? {
            Some(t) => t,
            None => on
                .iter()
                .map(|c| c.start + c.length)
                .fold(f64::MIN, f64::max),
        };
        (track, from, to)
    };
    if p.track(track).map(|t| t.kind) != Some(TrackKind::Audio) {
        return Err(
            "consolidate works on an audio track; bounce_selection renders any track".into(),
        );
    }
    if !(from.is_finite() && to.is_finite() && to > from + EPS && from >= 0.0) {
        return Err("nothing to consolidate: the range is empty".into());
    }
    let inside: Vec<Id> = p
        .clips
        .iter()
        .filter(|c| c.track == track && c.start < to - EPS && c.start + c.length > from + EPS)
        .map(|c| c.id)
        .collect();
    if inside.is_empty() {
        return Err("no clips in that range".into());
    }
    let mut cache = SampleCache::new();
    let dir = sample_dir(ctx);
    cache.set_base_dir(Some(dir.clone()));
    let audio = render_region(p, track, from, to, RATE, &mut cache);
    let track_name = p.track(track).map(|t| t.name.clone()).unwrap_or_default();
    let (path, source) = fresh_file(&dir, "consolidated", &track_name)?;
    write(&path, &audio)?;

    let mut plan = Plan::new(ctx);
    for id in inside {
        let Some(c) = plan.project().clip(id).cloned() else {
            continue;
        };
        let mut piece = c.id;
        if c.start < from - EPS {
            piece = plan.create(Command::SplitClip {
                clip: c.id,
                at: from,
            })?;
        }
        if c.start + c.length > to + EPS {
            plan.push(Command::SplitClip {
                clip: piece,
                at: to,
            })?;
        }
        plan.push(Command::RemoveClip { clip: piece })?;
    }
    let name = args::opt_str(a, "name")?
        .map(str::to_string)
        .unwrap_or_else(|| format!("{track_name} consolidated"));
    let clip = plan.create(Command::AddAudioClip {
        track,
        start: from,
        length: to - from,
        source: source.clone(),
        name: Some(name),
    })?;
    plan.commit(ctx)?;
    let bpb = beats_per_bar(ctx.session.project().time_signature);
    Ok(reply(
        ctx,
        json!({ "clip": clip, "file": path, "source": source, "start": format_position(from, bpb), "length": to - from }),
    ))
}

fn bounce_selection(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let track = resolve::track_arg(p, a, "track")?;
    let t = p.track(track).ok_or("no such track")?;
    if matches!(t.kind, TrackKind::Return | TrackKind::Group) {
        return Err("bounce a track that has clips (an instrument or audio track)".into());
    }
    let on: Vec<_> = p.clips.iter().filter(|c| c.track == track).collect();
    let from = match position(p, a, "from")? {
        Some(f) => f,
        None => on.iter().map(|c| c.start).fold(f64::MAX, f64::min),
    };
    let to = match position(p, a, "to")? {
        Some(t) => t,
        None => on
            .iter()
            .map(|c| c.start + c.length)
            .fold(f64::MIN, f64::max),
    };
    if !(from.is_finite() && to.is_finite() && to > from + EPS && from >= 0.0) {
        return Err("nothing to bounce: the range is empty".into());
    }
    let effects = args::bool_or(a, "effects", true)?;
    let alone = isolate(p, track, effects, false, false);
    let seconds = p.beats_to_seconds(to) - p.beats_to_seconds(from);
    // As render does: a bounce is rendered whole before anything is written, so a range far past
    // the song (`to: 1e12`) would keep the studio busy for minutes.
    if seconds > MAX_BOUNCE_SECONDS {
        return Err(format!(
            "the range is {seconds:.0} s long; bounce at most {MAX_BOUNCE_SECONDS:.0} s at a time"
        ));
    }
    let mut syncer = Syncer::new(RATE as f32);
    let dir = sample_dir(ctx);
    syncer.samples().set_base_dir(Some(dir.clone()));
    let audio = studio_engine::render_with(&mut syncer, &alone, from, Some(seconds));
    let name = t.name.clone();
    let index = p.tracks.iter().position(|x| x.id == track).map(|i| i + 1);
    let (path, source) = fresh_file(&dir, "bounces", &name)?;
    write(&path, &audio)?;

    let mut plan = Plan::new(ctx);
    let new_track = plan.create(Command::AddTrack {
        name: format!("{name} bounce"),
        kind: TrackKind::Audio,
        color: None,
        index,
    })?;
    let clip = plan.create(Command::AddAudioClip {
        track: new_track,
        start: from,
        length: to - from,
        source: source.clone(),
        name: Some(format!("{name} bounce")),
    })?;
    let mute = args::bool_or(a, "mute_original", true)?;
    if mute {
        plan.push(Command::SetTrackMute { track, mute: true })?;
    }
    plan.commit(ctx)?;
    Ok(reply(
        ctx,
        json!({ "track": new_track, "clip": clip, "file": path, "source": source, "original_muted": mute }),
    ))
}

fn trim_audio_clip(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let id = resolve::clip_arg(p, a, "clip")?;
    let c = p.clip(id).ok_or("no such clip")?.clone();
    let ClipContent::Audio {
        source,
        offset_seconds,
        props,
        ..
    } = &c.content
    else {
        return Err(format!("clip {id} holds notes, not audio"));
    };
    let snap = match args::opt_str(a, "snap")?.unwrap_or("zero_crossing") {
        "zero_crossing" => true,
        "none" => false,
        s => {
            return Err(format!(
                "`snap` must be \"zero_crossing\" or \"none\", got {s:?}"
            ))
        }
    };
    let mut start = position(p, a, "start")?;
    let mut end = position(p, a, "end")?;
    let slip = args::opt_f64(a, "slip_seconds")?;
    if start.is_none() && end.is_none() && slip.is_none() {
        return Err("nothing to change: give start, end or slip_seconds".into());
    }
    let offset = (*offset_seconds + slip.unwrap_or(0.0)).max(0.0);
    if snap && (start.is_some() || end.is_some()) {
        let mut cache = SampleCache::new();
        cache.set_base_dir(Some(sample_dir(ctx)));
        let file = cache.get(source).ok_or_else(|| {
            format!(
                "cannot read the clip's audio to find zero crossings: {}",
                cache.error(source).unwrap_or("unknown error")
            )
        })?;
        let rate = file.sample_rate as f64;
        let m = mono(&file);
        let clip_start = p.beats_to_seconds(c.start);
        // A song beat → the file frame it plays → the nearest crossing → back to a song beat.
        let snap_beat = |beat: Beats| -> Beats {
            let q = offset + p.beats_to_seconds(beat) - clip_start;
            let f = props.file_seconds(q) * rate;
            if f < 0.0 || f >= m.len() as f64 {
                return beat;
            }
            let z = nearest_zero_crossing(&m, f.round() as usize, (SNAP_SECONDS * rate) as usize);
            let q2 = props.file_seconds(z as f64 / rate);
            p.seconds_to_beats(clip_start + q2 - offset)
        };
        start = start.map(snap_beat);
        end = end.map(snap_beat);
    }
    let mut plan = Plan::new(ctx);
    if slip.is_some() {
        plan.push(Command::SetAudioClip {
            clip: id,
            offset_seconds: Some(offset),
            gain_db: None,
            fade_in_beats: None,
            fade_out_beats: None,
        })?;
    }
    if let Some(s) = start {
        plan.push(Command::TrimClipStart { clip: id, start: s })?;
    }
    if let Some(e) = end {
        let now = plan.project().clip(id).map(|c| c.start).unwrap_or(c.start);
        if e <= now + EPS {
            return Err("the end must come after the start".into());
        }
        plan.push(Command::ResizeClip {
            clip: id,
            length: e - now,
        })?;
    }
    plan.commit(ctx)?;
    let c = ctx.session.project().clip(id).unwrap();
    let ClipContent::Audio { offset_seconds, .. } = &c.content else {
        unreachable!()
    };
    let out = json!({ "clip": id, "start": c.start, "length": c.length, "offset_seconds": offset_seconds });
    Ok(reply(ctx, out))
}

#[cfg(test)]
mod tests {
    use crate::testing::Studio;
    use serde_json::json;
    use studio_core::ClipContent;
    use studio_engine::Stereo;

    fn write_sine(s: &Studio, name: &str, hz: f32) {
        let dir = s.data_dir.join("projects");
        std::fs::create_dir_all(&dir).unwrap();
        let x: Vec<f32> = (0..96_000)
            .map(|n| 0.5 * (n as f32 * hz * std::f32::consts::TAU / 48_000.0).sin())
            .collect();
        studio_engine::wav::write(
            &dir.join(name),
            &Stereo {
                sample_rate: 48_000,
                left: x.clone(),
                right: x,
            },
        )
        .unwrap();
    }

    fn audio_track(s: &mut Studio) {
        s.ok("create_track", json!({ "name": "Gtr", "kind": "audio" }));
    }

    fn clip_at(s: &mut Studio, start: f64, length: f64, source: &str) -> u64 {
        let v = s.ok(
            "add_clip",
            json!({ "track": "Gtr", "start": start, "length": length, "source": source }),
        );
        v["clip"]
            .as_u64()
            .or_else(|| v["clips"][0].as_u64())
            .unwrap()
    }

    #[test]
    fn consolidates_clips_into_one_file_and_clip() {
        let mut s = Studio::new();
        write_sine(&s, "a.wav", 220.0);
        audio_track(&mut s);
        let a = clip_at(&mut s, 0.0, 2.0, "a.wav");
        let b = clip_at(&mut s, 2.0, 2.0, "a.wav");
        let v = s.ok("consolidate_clips", json!({ "clips": [a, b] }));
        let p = s.project();
        assert_eq!(p.clips.len(), 1, "{v}");
        let c = &p.clips[0];
        assert_eq!((c.start, c.length), (0.0, 4.0));
        let ClipContent::Audio { source, .. } = &c.content else {
            panic!()
        };
        assert!(source.starts_with("consolidated/"));
        let file =
            studio_engine::wav::read(std::path::Path::new(v["file"].as_str().unwrap())).unwrap();
        assert_eq!(file.len(), 96_000);
        let loud = file.left[40_000..50_000]
            .iter()
            .fold(0f32, |m, x| m.max(x.abs()));
        assert!(loud > 0.4, "{loud}");
        s.ok("undo", json!({}));
        assert_eq!(s.project().clips.len(), 2);
    }

    #[test]
    fn a_range_cuts_the_clips_at_its_edges() {
        let mut s = Studio::new();
        write_sine(&s, "a.wav", 220.0);
        audio_track(&mut s);
        clip_at(&mut s, 0.0, 4.0, "a.wav");
        s.ok(
            "consolidate_clips",
            json!({ "track": "Gtr", "from": 1.0, "to": 3.0 }),
        );
        let mut spans: Vec<(f64, f64)> = s
            .project()
            .clips
            .iter()
            .map(|c| (c.start, c.length))
            .collect();
        spans.sort_by(|a, b| a.0.total_cmp(&b.0));
        assert_eq!(spans, [(0.0, 1.0), (1.0, 2.0), (3.0, 1.0)]);
    }

    #[test]
    fn bounces_an_instrument_track_to_audio() {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Lead", "instrument": "synth.basic" }),
        );
        s.ok(
            "add_clip",
            json!({ "track": "Lead", "start": 0, "notes": "C4:2 E4:2" }),
        );
        let v = s.ok("bounce_selection", json!({ "track": "Lead" }));
        let file =
            studio_engine::wav::read(std::path::Path::new(v["file"].as_str().unwrap())).unwrap();
        let loud = file.left.iter().fold(0f32, |m, x| m.max(x.abs()));
        assert!(loud > 0.01, "the bounce has sound");
        let p = s.project();
        assert_eq!(p.tracks.len(), 2);
        assert!(p.tracks[0].mute);
        assert_eq!(p.tracks[1].kind, studio_core::TrackKind::Audio);
    }

    #[test]
    fn a_bounce_far_past_the_song_is_refused_at_once() {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Lead", "instrument": "synth.basic" }),
        );
        s.ok(
            "add_clip",
            json!({ "track": "Lead", "start": 0, "notes": "C4:2" }),
        );
        let t = std::time::Instant::now();
        let e = s
            .call("bounce_selection", json!({ "track": "Lead", "to": 1e12 }))
            .unwrap_err();
        assert!(e.contains("at most 600 s"), "{e}");
        assert!(t.elapsed() < std::time::Duration::from_secs(1));
        assert_eq!(s.project().tracks.len(), 1, "nothing made");
    }

    #[test]
    fn trims_land_on_zero_crossings_and_slips_move_the_audio() {
        let mut s = Studio::new();
        write_sine(&s, "a.wav", 100.0);
        audio_track(&mut s);
        let c = clip_at(&mut s, 0.0, 4.0, "a.wav");
        // Beat 0.5 is 0.25 s: 12000 frames; 100 Hz crosses zero every 240 frames, so 12000 is
        // one. Ask for a little off it.
        let v = s.ok(
            "trim_audio_clip",
            json!({ "clip": c, "start": 0.5 + 100.0 / 24_000.0 }),
        );
        let start = v["start"].as_f64().unwrap();
        let frame = start * 24_000.0;
        assert!((frame - 12_000.0).abs() <= 1.5, "{frame}");
        let off = v["offset_seconds"].as_f64().unwrap();
        assert!((off * 48_000.0 - 12_000.0).abs() <= 1.5, "{off}");
        // Exactly, without the snap; the end moves too.
        let v = s.ok(
            "trim_audio_clip",
            json!({ "clip": c, "end": 3.0, "snap": "none", "slip_seconds": 0.1 }),
        );
        assert_eq!(
            v["start"].as_f64().unwrap() + v["length"].as_f64().unwrap(),
            3.0
        );
        assert!((v["offset_seconds"].as_f64().unwrap() - off - 0.1).abs() < 1e-9);
        assert!(s.call("trim_audio_clip", json!({ "clip": c })).is_err());
    }
}
