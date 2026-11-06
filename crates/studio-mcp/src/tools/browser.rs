//! The sample browser for agents: search the built-in library, imported samples and the
//! user's folders by words, tags, tempo and key; preview what a sample is; place one on the
//! playlist, into a sampler or onto a drum pad (MIDI files become tracks).

use crate::plan::{reply, Plan};
use crate::{args, resolve, Ctx, Tool};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use studio_core::{Command, Source, TrackKind};
use studio_library::analysis;
use studio_library::index::{self, Entry, FileKind, Index};

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "search_samples",
            description: "Search the sample browser: the built-in library (808/909/707/Linn kits, percussion, drum and musical loops at several tempos and keys, bass and chord one-shots, risers, impacts, FX), samples imported into the studio, and the user's own folders (places). `text`: words that must all appear in the name, folders, tags or category; `tags` all required (e.g. [\"kick\", \"808\"]); `category` (Drums, Percussion, Loops, Bass, Stabs, One-Shots, Risers, Impacts, FX, or a place's top folder); `kind` audio|midi; `loops` true/false; `bpm_min`/`bpm_max`, or `near_tempo: true` for loops within 6% of the project tempo (or half/double); `key` (\"Am\", \"F#\"); `place`; `favourites`. Answers up to `limit` (default 20) entries with path, name, seconds, bpm, key, loop, tags, category, and for loops `stretch` (project tempo / sample tempo). Use a path with preview_sample or place_sample. While the library is first being generated, `status` says so.",
            input_schema: || json!({ "type": "object", "properties": {
                "text": { "type": "string" },
                "tags": { "type": "array", "items": { "type": "string" } },
                "category": { "type": "string" },
                "kind": { "type": "string", "enum": ["audio", "midi"] },
                "loops": { "type": "boolean" },
                "bpm_min": { "type": "number" },
                "bpm_max": { "type": "number" },
                "near_tempo": { "type": "boolean", "description": "Loops that fit the project tempo (within 6%, or at half/double time)" },
                "key": { "type": "string" },
                "place": { "type": "string" },
                "favourites": { "type": "boolean" },
                "sort": { "type": "string", "enum": ["name", "bpm", "key", "seconds", "modified", "path", "taste"], "description": "\"taste\": most like the human's favourites and recently used samples first" },
                "limit": { "type": "integer", "minimum": 1, "maximum": 200 },
                "offset": { "type": "integer", "minimum": 0 },
            } }),
            call: search_samples,
        },
        Tool {
            name: "preview_sample",
            description: "Preview a sample from the browser without changing the project: its length, rate, channels, tempo, key, loop, tags, and how it sounds: peak and RMS level (dBFS), attack (ms to its peak), whether it decays (one-shot) or sustains, brightness (spectral centroid, Hz) and a 16-step loudness envelope (0..1). For loops, `stretch` against the project tempo. The audition is logged as a taste event. `path` from search_samples.",
            input_schema: || json!({ "type": "object", "properties": {
                "path": { "type": "string" },
            }, "required": ["path"] }),
            call: preview_sample,
        },
        Tool {
            name: "place_sample",
            description: "Put a browser sample into the project, as one undoable step. `target`: \"playlist\" (default: an audio clip at `start` beats on audio `track`, or on a new audio track named after the sample; a MIDI file becomes tracks with its notes at `start`), \"sampler\" (loads it as the `sample` of synth.sampler `device`: id or track name) or \"pad\" (onto synth.drumsampler `device`'s `pad` 1..16, by default the pad its name suggests: kick 1, rim 2, snare 3, clap 4, closed hat 7, open hat 11, ...). Audio is copied into the studio's samples folder so the project keeps working if the original moves. Returns what was made.",
            input_schema: || json!({ "type": "object", "properties": {
                "path": { "type": "string" },
                "target": { "type": "string", "enum": ["playlist", "sampler", "pad"] },
                "track": { "type": ["integer", "string"], "description": "Audio track (playlist target)" },
                "start": { "type": "number", "description": "Beats, default 0" },
                "device": { "type": ["integer", "string"], "description": "Sampler or drum sampler: device id, or a track name for its instrument" },
                "pad": { "type": "integer", "minimum": 1, "maximum": 16 },
            }, "required": ["path"] }),
            call: place_sample,
        },
        Tool {
            name: "sample_places",
            description: "The sample browser's places: the built-in Library, Imported samples, and the user's own folders. With no `add`/`remove`, lists them with how many files each holds and the index's status (files, scanning, library generation). `add`: a folder path (absolute, or starting with ~) to index, with an optional `name`; `remove`: a user place's name (its files stay on disk). Use it when the human points you at their sample folder.",
            input_schema: || json!({ "type": "object", "properties": {
                "add": { "type": "string", "description": "Folder to add as a place" },
                "name": { "type": "string", "description": "Name for the added place (default: the folder's name)" },
                "remove": { "type": "string", "description": "Name of a user place to remove" },
            } }),
            call: sample_places,
        },
        Tool {
            name: "similar_samples",
            description: "Samples that sound like the one at `path` (from search_samples): close in character (brightness, attack, sustain), length, loop or one-shot, tempo (half/double time counts) and category, sharing tags. Answers up to `limit` (default 10) entries, closest first, each with a `distance` (0 = alike). Use it to find alternatives: \"a kick like this but from another kit\".",
            input_schema: || json!({ "type": "object", "properties": {
                "path": { "type": "string" },
                "limit": { "type": "integer", "minimum": 1, "maximum": 100 },
            }, "required": ["path"] }),
            call: similar_samples,
        },
        Tool {
            name: "tag_sample",
            description: "Give a browser sample the user's own tags (searchable with search_samples `tags` or `text`, kept across rescans): `add` and/or `remove` tags, or `tags` to replace them all. Returns the sample's user tags. Use the human's words (\"verse\", \"keeper\", \"too bright\").",
            input_schema: || json!({ "type": "object", "properties": {
                "path": { "type": "string" },
                "tags": { "type": "array", "items": { "type": "string" } },
                "add": { "type": "array", "items": { "type": "string" } },
                "remove": { "type": "array", "items": { "type": "string" } },
            }, "required": ["path"] }),
            call: tag_sample,
        },
        Tool {
            name: "load_kit",
            description: "Load a drum kit onto a synth.drumsampler (or synth.drummachine), as one undoable step: `kit` is a built-in library kit by name (\"808 Classic\", \"808 Trap\", \"808 Boom Bap\", \"909 House\", \"909 Techno\", \"707 Dance\", \"LM-1 Classic\", \"Linn Funk\", \"Lo-Fi Crunch\", \"Latin Perc\"; call with no `kit` to list them) or a folder of hits (absolute path; files named like 01 Kick, Snare, Closed Hat land on their pads). `device`: a drum sampler or drum machine (id or track name); without it a new drum sampler track named after the kit is made.",
            input_schema: || json!({ "type": "object", "properties": {
                "kit": { "type": "string", "description": "Library kit name, or a folder path" },
                "device": { "type": ["integer", "string"], "description": "Drum sampler device id, or a track name" },
            } }),
            call: load_kit,
        },
    ]
}

fn sample_places(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let index = the_index(ctx);
    let mut done = Value::Null;
    if let Some(path) = args::opt_str(a, "add")?
        .map(str::trim)
        .filter(|p| !p.is_empty())
    {
        let path = match (path.strip_prefix('~'), std::env::var_os("HOME")) {
            (Some(rest), Some(home)) if rest.is_empty() || rest.starts_with('/') => {
                PathBuf::from(home).join(rest.trim_start_matches('/'))
            }
            _ => PathBuf::from(path),
        };
        let place = index.add_place(&path, args::opt_str(a, "name")?)?;
        // Index it now, so a search right after sees its files.
        index.scan();
        done = json!({ "added": place.name, "path": place.path });
    }
    if let Some(name) = args::opt_str(a, "remove")? {
        index.remove_place(name)?;
        done = json!({ "removed": name });
    }
    let places: Vec<Value> = index
        .places()
        .into_iter()
        .map(|p| {
            let files = index
                .search(&index::Query {
                    place: Some(p.name.clone()),
                    limit: Some(0),
                    ..Default::default()
                })
                .total;
            json!({ "name": p.name, "path": p.path, "builtin": p.builtin, "files": files })
        })
        .collect();
    Ok(json!({ "places": places, "status": index.status(), "done": done }))
}

fn similar_samples(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let (index, e) = entry_arg(ctx, a)?;
    if e.kind != FileKind::Audio {
        return Err(format!(
            "{} is a MIDI file; similar_samples compares audio",
            e.name
        ));
    }
    let limit = args::opt_u64(a, "limit")?.unwrap_or(10).clamp(1, 100) as usize;
    let bpm = ctx.session.project().tempo_bpm;
    let list = index.similar(&e.path, limit).unwrap_or_default();
    Ok(json!({
        "like": entry_json(bpm, &e),
        "samples": list.iter().map(|(d, x)| {
            let mut v = entry_json(bpm, x);
            v["distance"] = json!(d);
            v
        }).collect::<Vec<_>>(),
    }))
}

fn tag_sample(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let (index, e) = entry_arg(ctx, a)?;
    let replace: Option<Vec<String>> = args::opt(a, "tags")?;
    let add: Vec<String> = args::opt(a, "add")?.unwrap_or_default();
    let remove: Vec<String> = args::opt(a, "remove")?.unwrap_or_default();
    if replace.is_none() && add.is_empty() && remove.is_empty() {
        return Err("give `tags`, `add` or `remove`".into());
    }
    let mut tags = replace.unwrap_or_else(|| e.user_tags.clone());
    tags.extend(add);
    let remove: Vec<String> = remove.iter().map(|t| t.trim().to_lowercase()).collect();
    tags.retain(|t| !remove.contains(&t.trim().to_lowercase()));
    let stored = index.set_user_tags(&e.path, &tags)?;
    Ok(json!({ "path": e.path, "name": e.name, "user_tags": stored, "tags": e.tags }))
}

fn load_kit(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let manifest = studio_library::load(&ctx.data_dir);
    let lib = studio_library::dir(&ctx.data_dir);
    let Some(kit) = args::opt_str(a, "kit")?
        .map(str::trim)
        .filter(|k| !k.is_empty())
    else {
        let kits: Vec<Value> = manifest
            .iter()
            .flat_map(|m| m.kits.iter())
            .map(|k| json!({ "name": k.name, "tags": k.tags }))
            .collect();
        return Ok(json!({
            "kits": kits,
            "hint": if kits.is_empty() { "the built-in library is still being generated; try again shortly" } else { "load one with load_kit{kit: <name>}" },
        }));
    };
    let folder = match manifest
        .as_ref()
        .and_then(|m| m.kits.iter().find(|k| k.name.eq_ignore_ascii_case(kit)))
    {
        Some(k) => k.folder.split('/').fold(lib.clone(), |p, c| p.join(c)),
        None => {
            let p = PathBuf::from(kit);
            if !p.is_absolute() || !p.is_dir() {
                return Err(format!(
                    "{kit:?} is neither a library kit (call load_kit with no kit to list them) nor a folder"
                ));
            }
            p
        }
    };
    let hits = std::fs::read_dir(&folder)
        .map_err(|e| format!("{}: {e}", folder.display()))?
        .filter_map(|e| e.ok())
        .filter(|e| studio_synths::sampler::is_audio_file(&e.path()))
        .count();
    if hits == 0 {
        return Err(format!("{} holds no .wav or .flac files", folder.display()));
    }
    let name = folder
        .file_name()
        .map_or_else(|| kit.to_string(), |n| n.to_string_lossy().into_owned());
    let mut plan = Plan::new(ctx);
    let device = match a.get("device").filter(|v| !v.is_null()) {
        Some(_) => {
            let p = ctx.session.project();
            let d = resolve::device_arg(p, a, "device")?;
            let kind = p.device(d).map(|d| d.kind.clone()).unwrap_or_default();
            if !studio_library::KIT_KINDS.contains(&kind.as_str()) {
                return Err(format!(
                    "device {d} is {kind}; kits load onto {}",
                    studio_library::KIT_KINDS.join(" or ")
                ));
            }
            d
        }
        None => {
            let track = plan.create(Command::AddTrack {
                name: name.clone(),
                kind: TrackKind::Instrument,
                color: None,
                index: None,
            })?;
            plan.create(Command::SetInstrument {
                track,
                kind: "synth.drumsampler".into(),
                name: None,
            })?
        }
    };
    plan.push(Command::SetDeviceData {
        device,
        key: "kit".into(),
        value: folder.to_string_lossy().into_owned(),
    })?;
    plan.commit(ctx)?;
    Ok(reply(
        ctx,
        json!({ "device": device, "kit": name, "folder": folder, "hits": hits, "hint": "pads 1..16 play on notes 36..51 (kick 36, snare 38, closed hat 42, open hat 46)" }),
    ))
}

fn the_index(ctx: &Ctx) -> std::sync::Arc<Index> {
    let index = index::shared(&ctx.data_dir);
    index.ensure_scanned();
    index
}

/// Project tempo / sample tempo, rounded, for loops with a tempo.
fn stretch(project_bpm: f64, e: &Entry) -> Option<f64> {
    e.bpm
        .filter(|_| e.is_loop)
        .filter(|b| *b > 0.0)
        .map(|b| (project_bpm / b * 1000.0).round() / 1000.0)
}

fn entry_json(project_bpm: f64, e: &Entry) -> Value {
    let mut v = json!({
        "path": e.path,
        "name": e.name,
        "place": e.place,
        "category": e.category,
        "kind": e.kind,
        "seconds": e.seconds,
        "bpm": e.bpm,
        "key": e.key,
        "loop": e.is_loop,
        "tags": e.tags,
    });
    if !e.user_tags.is_empty() {
        v["user_tags"] = json!(e.user_tags);
    }
    if let Some(s) = stretch(project_bpm, e) {
        v["stretch"] = json!(s);
    }
    v
}

fn search_samples(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let kind = match args::opt_str(a, "kind")? {
        None => None,
        Some("audio") => Some(FileKind::Audio),
        Some("midi") => Some(FileKind::Midi),
        Some(k) => return Err(format!("`kind` is audio or midi, got {k:?}")),
    };
    let tags: Vec<String> = args::opt(a, "tags")?.unwrap_or_default();
    let limit = args::opt_u64(a, "limit")?.unwrap_or(20).clamp(1, 200) as usize;
    let offset = args::opt_u64(a, "offset")?.unwrap_or(0) as usize;
    let near = args::bool_or(a, "near_tempo", false)?;
    if let Some(k) = args::opt_str(a, "key")? {
        if analysis::parse_key(k).is_none() {
            return Err(format!(
                "`key` is like \"Am\", \"C\" or \"F# minor\", got {k:?}"
            ));
        }
    }
    let q = index::Query {
        text: args::opt_str(a, "text")?.unwrap_or("").to_string(),
        tags,
        place: args::opt_str(a, "place")?.map(String::from),
        folder: None,
        category: args::opt_str(a, "category")?.map(String::from),
        kind,
        loops: if near {
            Some(true)
        } else {
            args::opt_bool(a, "loops")?
        },
        bpm_min: args::opt_f64(a, "bpm_min")?,
        bpm_max: args::opt_f64(a, "bpm_max")?,
        key: args::opt_str(a, "key")?.map(String::from),
        favourites: args::bool_or(a, "favourites", false)?,
        sort: args::opt_str(a, "sort")?.map(String::from),
        offset: if near { 0 } else { offset },
        limit: Some(if near { 2000 } else { limit }),
    };
    let index = the_index(ctx);
    let bpm = ctx.session.project().tempo_bpm;
    let mut r = index.search(&q);
    if near {
        let fits = |e: &Entry| {
            e.bpm.is_some_and(|b| {
                [1.0, 0.5, 2.0]
                    .iter()
                    .any(|m| ((b * m) - bpm).abs() / bpm <= 0.06)
            })
        };
        r.entries.retain(fits);
        r.total = r.entries.len();
        r.entries = r.entries.into_iter().skip(offset).take(limit).collect();
    }
    let status = index.status();
    let mut out = json!({
        "total": r.total,
        "samples": r.entries.iter().map(|e| entry_json(bpm, e)).collect::<Vec<_>>(),
        "project_bpm": bpm,
    });
    if status.library_total > 0 {
        out["status"] = json!(format!(
            "the built-in library is being generated ({} of {} samples); search again shortly for all of it",
            status.library_done, status.library_total
        ));
    }
    if r.total == 0 {
        let places: Vec<String> = index.places().into_iter().map(|p| p.name).collect();
        out["hint"] = json!(format!(
            "nothing matched; places: {}. Try fewer words or tags.",
            places.join(", ")
        ));
    }
    Ok(out)
}

/// An indexed file by path (as search_samples gives it).
fn entry_arg(ctx: &Ctx, a: &Value) -> Result<(std::sync::Arc<Index>, Entry), String> {
    let raw = args::str(a, "path")?.trim();
    let index = the_index(ctx);
    let p = PathBuf::from(raw);
    let found = index.get(&p).or_else(|| {
        // A name instead of a path: the one entry called that.
        let r = index.search(&index::Query {
            text: raw.to_string(),
            limit: Some(50),
            ..Default::default()
        });
        let mut exact = r
            .entries
            .into_iter()
            .filter(|e| e.name.eq_ignore_ascii_case(raw));
        match (exact.next(), exact.next()) {
            (Some(e), None) => Some(e),
            _ => None,
        }
    });
    let e = found.ok_or_else(|| {
        format!("{raw} is not in the sample browser (use a path from search_samples)")
    })?;
    Ok((index, e))
}

/// Level, envelope and brightness of decoded audio.
fn describe_sound(path: &Path) -> Result<Value, String> {
    let a = studio_engine::wav::read(path).map_err(|e| e.to_string())?;
    let n = a.len();
    if n == 0 {
        return Err("no audio".into());
    }
    let rate = a.sample_rate.max(1) as f64;
    let mono: Vec<f32> = (0..n).map(|i| 0.5 * (a.left[i] + a.right[i])).collect();
    let peak = a
        .left
        .iter()
        .chain(&a.right)
        .fold(0f32, |m, s| m.max(s.abs()));
    let rms = (mono.iter().map(|s| (*s as f64).powi(2)).sum::<f64>() / n as f64).sqrt();
    let db = |x: f64| {
        if x > 1e-9 {
            ((20.0 * x.log10()) * 10.0).round() / 10.0
        } else {
            -120.0
        }
    };
    let peak_at = mono
        .iter()
        .enumerate()
        .max_by(|x, y| x.1.abs().total_cmp(&y.1.abs()))
        .map_or(0, |(i, _)| i);
    // 16-step RMS envelope, normalised to its loudest step.
    let steps = 16;
    let env: Vec<f64> = (0..steps)
        .map(|k| {
            let (s, e) = (
                k * n / steps,
                ((k + 1) * n / steps).max(k * n / steps + 1).min(n),
            );
            (mono[s..e].iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / (e - s) as f64).sqrt()
        })
        .collect();
    let top = env.iter().cloned().fold(1e-12, f64::max);
    let env: Vec<f64> = env
        .iter()
        .map(|v| (v / top * 100.0).round() / 100.0)
        .collect();
    let decays = env[steps - 1] < 0.3 && env[..4].iter().cloned().fold(0.0, f64::max) > 0.7;
    // Brightness from the zero-crossing rate (a cheap centroid estimate).
    let crossings = mono
        .windows(2)
        .filter(|w| (w[0] >= 0.0) != (w[1] >= 0.0))
        .count();
    let centroid = (crossings as f64 / 2.0 / (n as f64 / rate)).round();
    Ok(json!({
        "peak_db": db(peak as f64),
        "rms_db": db(rms),
        "attack_ms": (peak_at as f64 / rate * 1000.0).round(),
        "envelope": env,
        "shape": if decays { "decays (one-shot)" } else { "sustains" },
        "brightness_hz": centroid,
    }))
}

fn preview_sample(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let (_, e) = entry_arg(ctx, a)?;
    let bpm = ctx.session.project().tempo_bpm;
    let mut out = entry_json(bpm, &e);
    out["sample_rate"] = json!(e.sample_rate);
    out["channels"] = json!(e.channels);
    if e.kind == FileKind::Audio {
        out["sound"] = describe_sound(&e.path)?;
    }
    let actor = ctx.actor.clone();
    ctx.session.note_event(
        &actor,
        Source::Mcp,
        "sample_preview",
        json!({ "sample": e.name, "path": e.path, "bpm": e.bpm, "key": e.key }),
    );
    Ok(out)
}

/// The drum sampler pad a sample's name suggests (the kit folder rules), 1-based.
fn pad_for(name: &str) -> u8 {
    let names = vec![name.to_string()];
    studio_synths::drumsampler::kit_layout(&names)
        .iter()
        .position(|p| p.is_some())
        .map_or(1, |i| i as u8 + 1)
}

fn place_sample(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let (index, e) = entry_arg(ctx, a)?;
    let target = args::opt_str(a, "target")?.unwrap_or("playlist");
    let start = args::f64_or(a, "start", 0.0)?.max(0.0);
    let out = match (target, e.kind) {
        ("playlist", FileKind::Midi) => {
            let bytes = std::fs::read(&e.path).map_err(|err| err.to_string())?;
            let opts = studio_files::midi::ImportOptions {
                at: start,
                ..Default::default()
            };
            let imp = studio_files::midi::import(ctx.session.project(), &bytes, &opts)
                .map_err(|err| err.to_string())?;
            let outcomes = crate::plan::run(ctx, imp.commands)?;
            let created: Vec<_> = outcomes.iter().flat_map(|o| o.created.clone()).collect();
            json!({ "midi": e.name, "tracks": imp.tracks, "notes": imp.notes, "at": start, "created": created })
        }
        (_, FileKind::Midi) => {
            return Err("a MIDI file goes on the playlist (target \"playlist\")".into())
        }
        ("playlist", FileKind::Audio) => {
            let info = studio_files::samples::import_file(&ctx.data_dir, &e.path)
                .map_err(|err| err.to_string())?;
            let p = ctx.session.project();
            let track = match a.get("track").filter(|v| !v.is_null()) {
                Some(_) => {
                    let t = resolve::track_arg(p, a, "track")?;
                    if p.track(t).is_some_and(|t| t.kind != TrackKind::Audio) {
                        return Err(format!("track {t} is not an audio track"));
                    }
                    Some(t)
                }
                None => None,
            };
            let length = (info.seconds * p.tempo_bpm / 60.0).max(1.0 / 64.0);
            let mut plan = Plan::new(ctx);
            let track = match track {
                Some(t) => t,
                None => plan.create(Command::AddTrack {
                    name: e.name.clone(),
                    kind: TrackKind::Audio,
                    color: None,
                    index: None,
                })?,
            };
            let clip = plan.create(Command::AddAudioClip {
                track,
                start,
                length,
                source: info.path.to_string_lossy().into_owned(),
                name: Some(e.name.clone()),
            })?;
            plan.commit(ctx)?;
            let mut v = json!({ "track": track, "clip": clip, "start": start, "length_beats": length, "source": info.path });
            if let Some(s) = stretch(ctx.session.project().tempo_bpm, &e) {
                if (s - 1.0).abs() > 0.01 {
                    v["note"] = json!(format!(
                        "the loop is {} BPM and the project {}: it plays at its own speed; set the project tempo to {} for it to sit on the grid",
                        e.bpm.unwrap_or(0.0),
                        ctx.session.project().tempo_bpm,
                        e.bpm.unwrap_or(0.0)
                    ));
                }
            }
            v
        }
        ("sampler" | "pad", FileKind::Audio) => {
            let p = ctx.session.project();
            let device = resolve::device_arg(p, a, "device")?;
            let kind = p.device(device).map(|d| d.kind.clone()).unwrap_or_default();
            let key = if target == "pad" {
                if !studio_library::KIT_KINDS.contains(&kind.as_str()) {
                    return Err(format!(
                        "device {device} is {kind}; pads are on synth.drumsampler"
                    ));
                }
                let pad = match args::opt_u64(a, "pad")? {
                    Some(n) if (1..=16).contains(&n) => n as u8,
                    Some(n) => return Err(format!("`pad` is 1..16, got {n}")),
                    None => pad_for(&e.name),
                };
                format!("pad.{pad}")
            } else {
                if kind != "synth.sampler" {
                    return Err(format!("device {device} is {kind}; target \"sampler\" takes synth.sampler (use \"pad\" for synth.drumsampler)"));
                }
                "sample".to_string()
            };
            let info = studio_files::samples::import_file(&ctx.data_dir, &e.path)
                .map_err(|err| err.to_string())?;
            let value = info.path.to_string_lossy().into_owned();
            let mut plan = Plan::new(ctx);
            plan.push(Command::SetDeviceData {
                device,
                key: key.clone(),
                value: value.clone(),
            })?;
            plan.commit(ctx)?;
            json!({ "device": device, "key": key, "value": value, "seconds": info.seconds })
        }
        (t, _) => return Err(format!("`target` is playlist, sampler or pad, got {t:?}")),
    };
    let _ = index.touch_recent(&e.path);
    let actor = ctx.actor.clone();
    ctx.session.note_event(
        &actor,
        Source::Mcp,
        "sample_place",
        json!({ "sample": e.name, "path": e.path, "target": target }),
    );
    Ok(reply(ctx, out))
}

#[cfg(test)]
mod tests {
    use crate::testing::Studio;
    use serde_json::json;

    /// A one-bar loop of clicks at 120 BPM and a hit, in a user place.
    fn studio_with_samples() -> (Studio, std::path::PathBuf) {
        let s = Studio::new();
        let music = s.data_dir.join("music");
        std::fs::create_dir_all(&music).unwrap();
        let audio = |frames: usize, every: usize| studio_engine::Stereo {
            sample_rate: 48_000,
            left: (0..frames)
                .map(|i| if i % every < 400 { 0.8 } else { 0.0 })
                .collect(),
            right: vec![0.0; frames],
        };
        studio_engine::flac::write(
            &music.join("Groove 120 BPM.flac"),
            &audio(96_000, 24_000),
            16,
        )
        .unwrap();
        studio_engine::flac::write(&music.join("Big Snare.flac"), &audio(9_600, 100_000), 16)
            .unwrap();
        let index = studio_library::index::shared(&s.data_dir);
        index.add_place(&music, Some("Music")).unwrap();
        index.scan();
        (s, music)
    }

    #[test]
    fn searches_previews_and_places_on_the_playlist() {
        let (mut s, music) = studio_with_samples();
        let r = s.ok(
            "search_samples",
            json!({ "text": "groove", "place": "Music" }),
        );
        assert_eq!(r["total"], 1, "{r}");
        let g = &r["samples"][0];
        assert_eq!(
            (g["bpm"].clone(), g["loop"].clone()),
            (json!(120.0), json!(true))
        );
        assert_eq!(g["stretch"], 1.0);
        let t = s.ok(
            "tag_sample",
            json!({ "path": g["path"], "add": ["Verse", "keeper"] }),
        );
        assert_eq!(t["user_tags"], json!(["verse", "keeper"]));
        let t = s.ok(
            "tag_sample",
            json!({ "path": g["path"], "remove": ["keeper"] }),
        );
        assert_eq!(t["user_tags"], json!(["verse"]));
        let v = s.ok("search_samples", json!({ "tags": ["verse"] }));
        assert_eq!(
            (v["total"].clone(), v["samples"][0]["user_tags"].clone()),
            (json!(1), json!(["verse"]))
        );
        assert!(s.call("tag_sample", json!({ "path": g["path"] })).is_err());
        let near = s.ok(
            "search_samples",
            json!({ "near_tempo": true, "place": "Music" }),
        );
        assert_eq!(near["total"], 1);
        assert!(s.call("search_samples", json!({ "key": "H#" })).is_err());

        let sim = s.ok("similar_samples", json!({ "path": g["path"] }));
        assert_eq!(
            sim["samples"][0]["name"], "Big Snare",
            "the only other sample"
        );
        let path = music.join("Big Snare.flac");
        let p = s.ok("preview_sample", json!({ "path": path }));
        assert_eq!(p["sound"]["shape"], "decays (one-shot)");
        assert!(p["sound"]["peak_db"].as_f64().unwrap() > -3.0);
        assert!(s
            .call("preview_sample", json!({ "path": "/nope.wav" }))
            .is_err());

        let placed = s.ok(
            "place_sample",
            json!({ "path": music.join("Groove 120 BPM.flac"), "start": 4 }),
        );
        let p = s.project();
        assert_eq!(p.tracks.len(), 1);
        assert_eq!(p.tracks[0].name, "Groove 120 BPM");
        assert_eq!((p.clips[0].start, p.clips[0].length), (4.0, 4.0));
        assert!(placed["source"].as_str().unwrap().contains("samples"));
        s.ok("undo", json!({}));
        assert!(s.project().tracks.is_empty(), "one undo step");
        let _ = std::fs::remove_dir_all(&s.data_dir);
    }

    #[test]
    fn loads_a_folder_as_a_kit_on_a_new_track() {
        let (mut s, music) = studio_with_samples();
        let listed = s.ok("load_kit", json!({}));
        assert!(listed["kits"].is_array());
        let r = s.ok("load_kit", json!({ "kit": music }));
        assert_eq!(r["hits"], 2);
        let p = s.project();
        assert_eq!(p.tracks[0].name, "music");
        let d = p.tracks[0].instrument.as_ref().unwrap();
        assert_eq!(d.kind, "synth.drumsampler");
        assert!(d.data["kit"].ends_with("music"));
        assert!(s.call("load_kit", json!({ "kit": "No Such Kit" })).is_err());
        s.ok("undo", json!({}));
        assert!(s.project().tracks.is_empty(), "one undo step");
        let _ = std::fs::remove_dir_all(&s.data_dir);
    }

    #[test]
    fn lists_adds_and_removes_places() {
        let s0 = Studio::new();
        let mut s = s0;
        let extra = s.data_dir.join("extra");
        std::fs::create_dir_all(&extra).unwrap();
        studio_engine::flac::write(
            &extra.join("Clap.flac"),
            &studio_engine::Stereo {
                sample_rate: 48_000,
                left: vec![0.5; 4800],
                right: vec![0.5; 4800],
            },
            16,
        )
        .unwrap();
        let r = s.ok("sample_places", json!({}));
        assert_eq!(r["places"][0]["name"], "Library");
        let r = s.ok("sample_places", json!({ "add": extra, "name": "Extra" }));
        assert_eq!(r["done"]["added"], "Extra");
        let extra_place = r["places"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["name"] == "Extra")
            .unwrap()
            .clone();
        assert_eq!(extra_place["files"], 1);
        assert!(
            s.call("sample_places", json!({ "add": extra })).is_err(),
            "already a place"
        );
        let r = s.ok("sample_places", json!({ "remove": "Extra" }));
        assert!(r["places"]
            .as_array()
            .unwrap()
            .iter()
            .all(|p| p["name"] != "Extra"));
        assert!(s
            .call("sample_places", json!({ "remove": "Library" }))
            .is_err());
        let _ = std::fs::remove_dir_all(&s.data_dir);
    }

    #[test]
    fn loads_samplers_and_pads() {
        let (mut s, music) = studio_with_samples();
        s.ok(
            "create_track",
            json!({ "name": "Drums", "instrument": "synth.drumsampler" }),
        );
        s.ok(
            "create_track",
            json!({ "name": "Keys", "instrument": "synth.sampler" }),
        );
        let snare = music.join("Big Snare.flac");
        let r = s.ok(
            "place_sample",
            json!({ "path": snare, "target": "pad", "device": "Drums" }),
        );
        assert_eq!(r["key"], "pad.3", "a snare goes on pad 3");
        let r = s.ok(
            "place_sample",
            json!({ "path": snare, "target": "sampler", "device": "Keys" }),
        );
        assert_eq!(r["key"], "sample");
        let data = &s.project().tracks[1].instrument.as_ref().unwrap().data;
        assert!(data["sample"].ends_with(".flac"));
        assert!(s
            .call(
                "place_sample",
                json!({ "path": snare, "target": "sampler", "device": "Drums" })
            )
            .is_err());
        let _ = std::fs::remove_dir_all(&s.data_dir);
    }
}
