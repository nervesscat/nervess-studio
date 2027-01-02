//! Files: save and open projects, list recent ones and autosaves, MIDI import/export, bouncing
//! the mix or stems to WAV, importing samples. Built on `studio-files`.
//!
//! Paths: absolute paths are used as given; relative ones resolve under the studio's data
//! directory (`ctx.data_dir`), and project tools put a bare file name in `<data>/projects`.
//! Every path in a reply is absolute.
//!
//! Opening and starting a project replace the session (`Session::load`, not an edit: it clears
//! undo history) and log `project_loaded`; imports run as commands, one undo step each.

use super::analysis::{db, lufs};
use crate::notation::{position_arg, Bars};
use crate::plan::{self, reply, Plan};
use crate::{args, catalog, resolve, Ctx, Tool};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use studio_core::{ClipContent, Command, Id, NoteSpec, Project, Source, TrackKind};
use studio_device::DeviceRole;
use studio_files::bounce::{BitDepth, BounceOptions};
use studio_files::midi::ImportOptions;
use studio_files::{midi, project as doc, samples};

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "save_project",
            description: "Save the current project as a .nervess file (JSON, atomic write) and put it at the top of the recent projects. `path` is optional: absolute, relative to the studio's data directory, or a bare file name (goes in <data>/projects); \".nervess\" is added when it has no extension. Default: the file the project was opened from or last saved to, when the studio knows one, else <data>/projects/<project name>.nervess (overwritten if it exists). The studio then counts the project as saved. Saving is not an edit and does not touch undo history. Returns the absolute path written, the project name and the revision saved.",
            input_schema: || json!({ "type": "object", "properties": {
                "path": { "type": "string", "description": "Where to save; default the open file, else <data>/projects/<project name>.nervess" },
            } }),
            call: save_project,
        },
        Tool {
            name: "open_project",
            description: "Open a saved project file and make it the current project. This replaces the whole session (a load, not an edit): undo history is cleared, so save first if needed. The project being replaced, if it has any tracks or clips, is autosaved first and that autosave's path returned as `previous_autosave`. `path` is absolute, relative to the data directory, or a bare name looked up in <data>/projects (\".nervess\" optional), as given by list_projects. Returns the absolute path, name, tempo, tracks (id, name) and the new revision.",
            input_schema: || json!({ "type": "object", "properties": {
                "path": { "type": "string", "description": "Project file: absolute, relative to the data directory, or a name in <data>/projects" },
            }, "required": ["path"] }),
            call: open_project,
        },
        Tool {
            name: "new_project",
            description: "Start a new, empty project (120 bpm, 4/4 unless given) and make it current. Like open_project this replaces the session and clears undo history; the replaced project, if not empty, is autosaved first (`previous_autosave`). The new project has no file until save_project. Returns its name, tempo and revision.",
            input_schema: || json!({ "type": "object", "properties": {
                "name": { "type": "string", "description": "Project name, default \"Untitled\"" },
                "tempo_bpm": { "type": "number", "description": "20..999, default 120" },
            } }),
            call: new_project,
        },
        Tool {
            name: "list_projects",
            description: "Project files the studio knows: `recent` (opened or saved, most recent first; missing files left out) and `autosaves` (newest first), each {path (absolute), name, at (unix seconds)}, recent ones also with `summary` {tempo_bpm, time_signature, tracks, clips, duration_secs}; plus `projects_dir`, where save_project puts new files, and `current`, the file the studio has open (null when unsaved or outside the studio). Pass a path from here to open_project.",
            input_schema: || json!({ "type": "object", "properties": {} }),
            call: list_projects,
        },
        Tool {
            name: "import_midi",
            description: "Import a standard MIDI file (.mid) as one undoable step. Without `track`, each MIDI track/channel becomes a new instrument track (with `instrument`, default synth.poly; drum channel 10 gets `drum_instrument`, default the drum synth) holding one clip. With `track` (an existing instrument track's id or name), all the file's notes go into one new clip on that track and no tracks are created. Clips start at `at` (beats or \"bar.beat\", default 0). The file's tempo and time signature are taken when `set_tempo` is true, or by default when importing at 0 into a project without clips. `path` is absolute or relative to the data directory. Returns the tracks created or used (id, name), clip ids, note count, tempo set, length in beats and the revision.",
            input_schema: || json!({ "type": "object", "properties": {
                "path": { "type": "string", "description": "MIDI file: absolute or relative to the data directory" },
                "track": { "type": ["integer", "string"], "description": "Existing instrument track (id or name) to put all notes on; default new tracks" },
                "at": { "type": ["number", "string"], "description": "Clip start: beats or \"bar.beat\"; default 0" },
                "instrument": { "type": "string", "description": "Instrument for new tracks: kind, short name or search words (see list_devices)" },
                "drum_instrument": { "type": "string", "description": "Instrument for drum-channel tracks" },
                "set_tempo": { "type": "boolean", "description": "Take the file's tempo and time signature" },
            }, "required": ["path"] }),
            call: import_midi,
        },
        Tool {
            name: "export_midi",
            description: "Write the project's MIDI clips as a standard MIDI file (format 1, 480 ticks per beat, tempo and time signature in a conductor track, one track per instrument track; notes past a clip's end are cut). `tracks` limits it to some tracks (ids or names; default every instrument track). `path` is absolute or relative to the data directory, \".mid\" added when it has no extension; default <data>/midi/<project name>.mid (overwritten). Not an edit. Returns the absolute path, the tracks written and the note count.",
            input_schema: || json!({ "type": "object", "properties": {
                "path": { "type": "string", "description": "Where to write; default <data>/midi/<project name>.mid" },
                "tracks": { "type": "array", "items": { "type": ["integer", "string"] }, "description": "Track ids or names; default all instrument tracks" },
            } }),
            call: export_midi,
        },
        Tool {
            name: "bounce",
            description: "Render the project offline to stereo WAV files: the mix, and with `stems: true` one file per track (that track alone through its effects and, unless `master_fx` is false, the master chain) in a \"<name> stems\" folder next to the mix. `path` is the mix file: absolute or relative to the data directory, \".wav\" added when it has no extension; default <data>/bounces/<project name>.wav. Range: `from_beats` (default 0) to `to_beats` (default the end of the last clip plus `tail_seconds`, default 2). Defaults: 48000 Hz, 32-bit float. Not an edit. Returns each file: absolute path, track id (null for the mix), name, seconds, peak_db, rms_db, loudness_lufs, clipped_samples, and `silent` when it peaks below -90 dB.",
            input_schema: || json!({ "type": "object", "properties": {
                "path": { "type": "string", "description": "The mix file; default <data>/bounces/<project name>.wav" },
                "mix": { "type": "boolean", "description": "Write the mix, default true" },
                "stems": { "type": "boolean", "description": "Write one file per track, default false" },
                "tracks": { "type": "array", "items": { "type": ["integer", "string"] }, "description": "Stems of these tracks (ids or names); default every unmuted track" },
                "master_fx": { "type": "boolean", "description": "Keep the master chain on stems, default true" },
                "from_beats": { "type": "number" },
                "to_beats": { "type": "number" },
                "tail_seconds": { "type": "number", "description": "Release tail after the last clip, 0..60, default 2" },
                "sample_rate": { "type": "integer", "description": "8000..192000, default 48000" },
                "bit_depth": { "type": "string", "enum": ["16", "24", "32f"], "description": "Default 32f; 16 is dithered" },
                "normalize_db": { "type": "number", "description": "Scale each file so its peak is at this dBFS" },
            } }),
            call: bounce,
        },
        Tool {
            name: "import_sample",
            description: "Import a WAV file into the studio's sample library (copied to <data>/samples, named by content so the same file is stored once). `path` is absolute or relative to the data directory. With `track` (an audio track's id or name) it also places the sample as an audio clip there, one undoable step: at `start` (beats or \"bar.beat\", default after the track's last clip), as long as the sample at the current tempo unless `length` (beats). Returns the stored sample {path, seconds, sample_rate, channels, bits_per_sample} and, when placed, the clip id. The stored path is what add_clip's `source` and synth.sampler's \"sample\" data take.",
            input_schema: || json!({ "type": "object", "properties": {
                "path": { "type": "string", "description": "WAV file: absolute or relative to the data directory" },
                "track": { "type": ["integer", "string"], "description": "Audio track (id or name) to place it on" },
                "start": { "type": ["number", "string"], "description": "Beats or \"bar.beat\"; default after the track's last clip" },
                "length": { "type": "number", "description": "Clip length in beats; default the sample's length" },
                "name": { "type": "string", "description": "Clip name; default the file name" },
            }, "required": ["path"] }),
            call: import_sample,
        },
    ]
}

/// The data directory, absolute.
/// Where audio clips' relative sample paths resolve: next to the open project's file, else in
/// `<data>/projects`, as the studio's engine resolves them.
pub(crate) fn sample_dir(ctx: &Ctx) -> PathBuf {
    ctx.host
        .as_ref()
        .and_then(|h| h.project_file())
        .and_then(|f| f.parent().map(Path::to_path_buf))
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or_else(|| data_dir(ctx).join("projects"))
}

pub(crate) fn data_dir(ctx: &Ctx) -> PathBuf {
    std::path::absolute(&ctx.data_dir).unwrap_or_else(|_| ctx.data_dir.clone())
}

/// A path argument: absolute as given, else under the data directory.
fn resolve_path(ctx: &Ctx, p: &str) -> Result<PathBuf, String> {
    let p = p.trim();
    if p.is_empty() {
        return Err("an empty path".into());
    }
    let p = Path::new(p);
    Ok(if p.is_absolute() {
        p.to_path_buf()
    } else {
        data_dir(ctx).join(p)
    })
}

/// A project path argument: like [`resolve_path`], but a bare file name goes in `projects/`.
pub(crate) fn project_path(ctx: &Ctx, p: &str) -> Result<PathBuf, String> {
    let bare = Path::new(p.trim()).components().count() == 1 && !Path::new(p.trim()).is_absolute();
    if bare {
        Ok(projects_dir(ctx).join(p.trim()))
    } else {
        resolve_path(ctx, p)
    }
}

fn projects_dir(ctx: &Ctx) -> PathBuf {
    data_dir(ctx).join("projects")
}

/// The optional path argument `key`, or `default` under the data directory.
fn path_or(ctx: &Ctx, args: &Value, key: &str, default: &str) -> Result<PathBuf, String> {
    match args::opt_str(args, key)?.filter(|p| !p.trim().is_empty()) {
        Some(p) => resolve_path(ctx, p),
        None => Ok(data_dir(ctx).join(default)),
    }
}

fn with_ext(mut path: PathBuf, ext: &str) -> PathBuf {
    if path.extension().is_none() {
        path.set_extension(ext);
    }
    path
}

/// Tracks named by the array argument `key` (ids or names), if given.
fn tracks_arg(p: &Project, args: &Value, key: &str) -> Result<Option<Vec<Id>>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Array(items)) => items
            .iter()
            .map(|v| resolve::track(p, v))
            .collect::<Result<Vec<_>, _>>()
            .map(Some),
        Some(v) => resolve::track(p, v).map(|id| Some(vec![id])),
    }
}

fn note_event(ctx: &mut Ctx, what: &str, detail: Value) {
    let actor = ctx.actor.clone();
    ctx.session.note_event(&actor, Source::Mcp, what, detail);
}

/// The file the studio has open (opened from or last saved to), when a host keeps one.
pub(crate) fn current_file(ctx: &Ctx) -> Option<PathBuf> {
    ctx.host.as_ref().and_then(|h| h.project_file())
}

/// Replaces the session's project, autosaving the old one first if it has anything in it, and
/// makes `path` the studio's open file. Returns the autosave's path. Every tool that replaces
/// the project goes through here, so the host stops the transport and the action log gets the
/// `project_loaded` snapshot it replays from.
pub(crate) fn load(
    ctx: &mut Ctx,
    project: Project,
    path: Option<&Path>,
) -> Result<Option<PathBuf>, String> {
    let data = data_dir(ctx);
    let old = ctx.session.project();
    let previous = if old.tracks.is_empty() && old.clips.is_empty() {
        None
    } else {
        let current = ctx.host.as_ref().and_then(|h| h.project_file());
        let to = match &current {
            Some(_) => doc::autosave_path(&data, current.as_deref(), old),
            // Two songs with no file may have one name: never over another's unsaved work.
            None => ctx
                .host
                .as_mut()
                .and_then(|h| h.autosave_target(old))
                .unwrap_or_else(|| doc::free_autosave_path(&data, old)),
        };
        Some(doc::autosave_at(&to, current.as_deref(), old).map_err(|e| e.to_string())?)
    };
    ctx.session.load(project);
    let revision = ctx.session.revision();
    if let Some(host) = ctx.host.as_mut() {
        host.set_project_file(path.map(Path::to_path_buf), revision);
    }
    if let Some(h) = ctx.host.as_deref_mut() {
        h.project_loaded();
    }
    let detail = json!({ "project": ctx.session.project(), "path": path });
    note_event(ctx, "project_loaded", detail);
    Ok(previous)
}

fn track_summary(p: &Project) -> Vec<Value> {
    p.tracks
        .iter()
        .map(|t| json!({ "id": t.id, "name": t.name }))
        .collect()
}

fn save_project(ctx: &mut Ctx, args: &Value) -> Result<Value, String> {
    // Without a path: the file the project came from (when the studio knows it), else
    // <data>/projects/<name>.
    let open_file = ctx.host.as_ref().and_then(|h| h.project_file());
    let path = match args::opt_str(args, "path")?.filter(|p| !p.trim().is_empty()) {
        Some(p) => project_path(ctx, p)?,
        None => match open_file {
            Some(f) => f,
            None => projects_dir(ctx).join(doc::file_stem(&ctx.session.project().name)),
        },
    };
    let project = ctx.session.project();
    let written = doc::save(&path, project).map_err(|e| e.to_string())?;
    let name = project.name.clone();
    let revision = ctx.session.revision();
    if let Some(host) = ctx.host.as_mut() {
        host.set_project_file(Some(written.clone()), revision);
    }
    // The save succeeded; a recent list that cannot be written is not worth failing over.
    let recent = doc::add_recent(&data_dir(ctx), &written, &name).err();
    note_event(ctx, "project_saved", json!({ "path": written }));
    let mut out = json!({ "path": written, "name": name, "revision": ctx.session.revision() });
    if let Some(e) = recent {
        out["warning"] = json!(format!("saved, but the recent list was not updated: {e}"));
    }
    Ok(out)
}

fn open_project(ctx: &mut Ctx, args: &Value) -> Result<Value, String> {
    let given = args::str(args, "path")?;
    let first = project_path(ctx, given)?;
    let candidates = [
        first.clone(),
        doc::with_extension(&first),
        resolve_path(ctx, given)?,
    ];
    let path = candidates
        .iter()
        .find(|p| p.is_file())
        .cloned()
        .ok_or_else(|| {
            format!(
                "no project file at {}; list_projects shows the known ones",
                first.display()
            )
        })?;
    let path = studio_files::paths::canonical(&path);
    let project = doc::open(&path).map_err(|e| e.to_string())?;
    let name = project.name.clone();
    let previous = load(ctx, project, Some(&path))?;
    let _ = doc::add_recent(&data_dir(ctx), &path, &name);
    // Soundbanks the project links that this machine lacks: said at once, with how to fetch them.
    let missing = super::soundbanks::missing(ctx);
    let p = ctx.session.project();
    let mut out = json!({
        "path": path,
        "name": name,
        "tempo_bpm": p.tempo_bpm,
        "time_signature": [p.time_signature.0, p.time_signature.1],
        "tracks": track_summary(p),
        "clips": p.clips.len(),
        "previous_autosave": previous,
        "revision": ctx.session.revision(),
    });
    if !missing.is_empty() {
        out["missing_soundbanks"] = json!(missing);
    }
    Ok(out)
}

fn new_project(ctx: &mut Ctx, args: &Value) -> Result<Value, String> {
    let mut project = Project::default();
    if let Some(name) = args::opt_str(args, "name")?.filter(|n| !n.trim().is_empty()) {
        project.name = name.trim().into();
    }
    if let Some(bpm) = args::opt_f64(args, "tempo_bpm")? {
        project.tempo_bpm = args::in_range("tempo_bpm", bpm, 20.0, 999.0)?;
    }
    let previous = load(ctx, project, None)?;
    let p = ctx.session.project();
    Ok(json!({
        "name": p.name,
        "tempo_bpm": p.tempo_bpm,
        "previous_autosave": previous,
        "revision": ctx.session.revision(),
    }))
}

fn list_projects(ctx: &mut Ctx, _: &Value) -> Result<Value, String> {
    let data = data_dir(ctx);
    Ok(json!({
        // What each recent project is, so one can be picked without opening them all.
        "recent": doc::recent(&data)
            .into_iter()
            .map(|f| {
                let mut v = json!(f);
                if let Some(s) = studio_files::summary::summarize_file(&f.path) {
                    v["summary"] = json!({
                        "tempo_bpm": s.tempo_bpm,
                        "time_signature": s.time_signature,
                        "tracks": s.tracks,
                        "clips": s.clips,
                        "duration_secs": s.duration_secs,
                    });
                }
                v
            })
            .collect::<Vec<_>>(),
        "autosaves": doc::autosaves(&data),
        "projects_dir": projects_dir(ctx),
        "current": current_file(ctx),
    }))
}

fn instrument_arg(args: &Value, key: &str) -> Result<Option<String>, String> {
    args::opt_str(args, key)?
        .map(|q| catalog::resolve_kind(Some(DeviceRole::Instrument), q).map(|i| i.kind.to_string()))
        .transpose()
}

fn import_midi(ctx: &mut Ctx, args: &Value) -> Result<Value, String> {
    let path = resolve_path(ctx, args::str(args, "path")?)?;
    let p = ctx.session.project();
    let at = position_arg(args, "at", &Bars::of(p))?
        .unwrap_or(0.0)
        .max(0.0);
    let target = match args.get("track") {
        None | Some(Value::Null) => None,
        Some(v) => {
            let id = resolve::track(p, v)?;
            let t = p.track(id).expect("resolved");
            if t.kind != TrackKind::Instrument {
                return Err(format!("track {:?} is not an instrument track", t.name));
            }
            Some(id)
        }
    };
    let opts = ImportOptions {
        at,
        instrument: instrument_arg(args, "instrument")?,
        drum_instrument: instrument_arg(args, "drum_instrument")?,
        set_tempo: args::opt_bool(args, "set_tempo")?,
    };
    let imported = midi::import_file(p, &path, &opts).map_err(|e| e.to_string())?;
    let before: Vec<Id> = p.tracks.iter().map(|t| t.id).collect();
    let summary = json!({
        "path": path,
        "notes": imported.notes,
        "tempo_bpm": imported.tempo_bpm,
        "length_beats": imported.length_beats,
    });

    let mut out = match target {
        None => {
            plan::run(ctx, imported.commands)?;
            let p = ctx.session.project();
            let tracks: Vec<Value> = p
                .tracks
                .iter()
                .filter(|t| !before.contains(&t.id))
                .map(|t| {
                    json!({
                        "id": t.id,
                        "name": t.name,
                        "instrument": t.instrument.as_ref().map(|d| &d.kind),
                        "clips": resolve::clips_of(p, t.id).iter().map(|c| c.id).collect::<Vec<_>>(),
                    })
                })
                .collect();
            json!({ "tracks": tracks })
        }
        Some(track) => {
            // Everything into one clip on the given track: the import's clips all start at `at`,
            // so their (clip-relative) notes merge as they are.
            let mut plan = Plan::new(ctx);
            let mut notes: Vec<NoteSpec> = Vec::new();
            let mut length: f64 = 0.0;
            for cmd in imported.commands {
                match cmd {
                    Command::SetTempo { .. } | Command::SetTimeSignature { .. } => {
                        plan.push(cmd)?;
                    }
                    Command::AddMidiClip { length: l, .. } => length = length.max(l),
                    Command::AddNotes { notes: n, .. } => notes.extend(n),
                    _ => {}
                }
            }
            notes.sort_by(|a, b| a.start.total_cmp(&b.start).then(a.pitch.cmp(&b.pitch)));
            let name = path.file_stem().map(|s| s.to_string_lossy().into_owned());
            let clip = plan.create(Command::AddMidiClip {
                track,
                start: at,
                length: length.max(1.0),
                name,
            })?;
            plan.push(Command::AddNotes { clip, notes })?;
            plan.commit(ctx)?;
            let t = ctx.session.project().track(track).expect("exists");
            json!({ "tracks": [{ "id": t.id, "name": t.name, "clips": [clip] }] })
        }
    };
    for (k, v) in summary.as_object().unwrap() {
        out[k] = v.clone();
    }
    Ok(reply(ctx, out))
}

fn export_midi(ctx: &mut Ctx, args: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let default = format!("midi/{}.mid", doc::file_stem(&p.name));
    let path = with_ext(path_or(ctx, args, "path", &default)?, "mid");
    let only = tracks_arg(p, args, "tracks")?;
    let chosen: Vec<&studio_core::Track> = p
        .tracks
        .iter()
        .filter(|t| t.kind == TrackKind::Instrument)
        .filter(|t| only.as_ref().is_none_or(|ids| ids.contains(&t.id)))
        .collect();
    if let Some(ids) = &only {
        if let Some(t) = ids
            .iter()
            .filter_map(|id| p.track(*id))
            .find(|t| t.kind != TrackKind::Instrument)
        {
            return Err(format!(
                "track {:?} is an audio track; only instrument tracks have MIDI",
                t.name
            ));
        }
    }
    let notes: usize = chosen
        .iter()
        .flat_map(|t| resolve::clips_of(p, t.id))
        .map(|c| match &c.content {
            ClipContent::Midi { notes } => notes.iter().filter(|n| n.start < c.length).count(),
            _ => 0,
        })
        .sum();
    let tracks: Vec<Value> = chosen
        .iter()
        .map(|t| json!({ "id": t.id, "name": t.name }))
        .collect();
    midi::export_file(p, only.as_deref(), &path).map_err(|e| e.to_string())?;
    note_event(ctx, "export_midi", json!({ "path": path, "tracks": only }));
    let mut out = json!({ "path": path, "tracks": tracks, "notes": notes });
    if notes == 0 {
        out["warning"] = json!("no notes were written: the chosen tracks have no MIDI notes");
    }
    Ok(out)
}

fn bounce(ctx: &mut Ctx, args: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let default = format!("bounces/{}.wav", doc::file_stem(&p.name));
    let path = with_ext(path_or(ctx, args, "path", &default)?, "wav");
    let d = BounceOptions::default();
    let bit_depth = match args::opt_str(args, "bit_depth")? {
        None => d.bit_depth,
        Some("16") => BitDepth::Int16,
        Some("24") => BitDepth::Int24,
        Some("32f") | Some("32") => BitDepth::Float32,
        Some(b) => {
            return Err(format!(
                "`bit_depth` is \"16\", \"24\" or \"32f\", got {b:?}"
            ))
        }
    };
    let opts = BounceOptions {
        sample_rate: args::opt_u64(args, "sample_rate")?.map_or(d.sample_rate, |r| r as u32),
        bit_depth,
        from_beats: args::f64_or(args, "from_beats", 0.0)?,
        to_beats: args::opt_f64(args, "to_beats")?,
        tail_seconds: args::f64_or(args, "tail_seconds", d.tail_seconds)?,
        mix: args::bool_or(args, "mix", true)?,
        stems: args::bool_or(args, "stems", false)?,
        tracks: tracks_arg(p, args, "tracks")?,
        master_fx: args::bool_or(args, "master_fx", true)?,
        normalize_db: args::opt_f64(args, "normalize_db")?.map(|x| x as f32),
        sample_dir: Some(sample_dir(ctx)),
    };
    if !opts.mix && !opts.stems {
        return Err("nothing to write: `mix` and `stems` are both false".into());
    }
    let files = studio_files::bounce::bounce(p, &path, &opts).map_err(|e| e.to_string())?;
    let files: Vec<Value> = files
        .into_iter()
        .map(|f| {
            let a = &f.analysis;
            json!({
                "path": f.path,
                "track": f.track,
                "name": f.name,
                "seconds": (a.seconds * 100.0).round() / 100.0,
                "peak_db": db(a.peak_db),
                "rms_db": db(a.rms_db),
                "loudness_lufs": lufs(a.loudness_lufs),
                "clipped_samples": a.clipped_samples,
                "silent": a.peak_db < -90.0,
            })
        })
        .collect();
    note_event(
        ctx,
        "render",
        json!({
            "kind": "bounce",
            "path": path,
            "stems": opts.stems,
            "from_beats": opts.from_beats,
            "to_beats": opts.to_beats,
            "sample_rate": opts.sample_rate,
        }),
    );
    Ok(json!({ "files": files }))
}

fn import_sample(ctx: &mut Ctx, args: &Value) -> Result<Value, String> {
    let path = resolve_path(ctx, args::str(args, "path")?)?;
    let p = ctx.session.project();
    let track = match args.get("track") {
        None | Some(Value::Null) => None,
        Some(v) => {
            let id = resolve::track(p, v)?;
            let t = p.track(id).expect("resolved");
            if t.kind != TrackKind::Audio {
                return Err(format!(
                    "track {:?} is not an audio track; samples go on audio tracks (create_track kind \"audio\")",
                    t.name
                ));
            }
            Some(id)
        }
    };
    let ruler = Bars::of(p);
    let start = position_arg(args, "start", &ruler)?;
    let length = args::opt_f64(args, "length")?;
    let info = samples::import_file(&data_dir(ctx), &path).map_err(|e| e.to_string())?;
    let mut out = json!({ "sample": info });
    if let Some(track) = track {
        let p = ctx.session.project();
        let start = start.unwrap_or_else(|| {
            resolve::clips_of(p, track)
                .iter()
                .map(|c| c.start + c.length)
                .fold(0.0, f64::max)
        });
        let length = match length {
            Some(l) if l > 0.0 => l,
            Some(l) => return Err(format!("`length` must be positive, got {l}")),
            None => p.beats_for(start, info.seconds).max(1.0 / 64.0),
        };
        let name = args::opt_str(args, "name")?
            .map(String::from)
            .or_else(|| path.file_stem().map(|s| s.to_string_lossy().into_owned()));
        let mut plan = Plan::new(ctx);
        let clip = plan.create(Command::AddAudioClip {
            track,
            start,
            length,
            source: info.path.to_string_lossy().into_owned(),
            name,
        })?;
        plan.commit(ctx)?;
        out["clip"] = json!(clip);
        out["start"] = json!(start);
        out["length_beats"] = json!(length);
    }
    Ok(reply(ctx, out))
}

#[cfg(test)]
mod tests {
    use crate::testing::Studio;
    use serde_json::json;
    use std::path::{Path, PathBuf};
    use studio_core::ClipContent;

    fn note_count(s: &Studio) -> usize {
        s.project()
            .clips
            .iter()
            .map(|c| match &c.content {
                ClipContent::Midi { notes } => notes.len(),
                _ => 0,
            })
            .sum()
    }

    #[test]
    fn save_new_open_round_trip() {
        let mut s = Studio::new();
        s.ok(
            "new_project",
            json!({ "name": "Round Trip", "tempo_bpm": 97 }),
        );
        s.ok(
            "create_track",
            json!({ "name": "Lead", "instrument": "basic", "notes": "C4 E4 G4 C5" }),
        );
        let saved = s.ok("save_project", json!({}));
        let path = PathBuf::from(saved["path"].as_str().unwrap());
        assert!(path.is_absolute() && path.is_file());
        assert_eq!(path, s.data_dir.join("projects/Round Trip.nervess"));
        let list = s.ok("list_projects", json!({}));
        assert_eq!(list["recent"][0]["name"], "Round Trip");
        assert_eq!(list["recent"][0]["summary"]["tempo_bpm"], 97.0);
        assert_eq!(list["recent"][0]["summary"]["tracks"], 1);

        let fresh = s.ok("new_project", json!({}));
        assert!(fresh["previous_autosave"].is_string());
        assert!(s.project().tracks.is_empty());

        let opened = s.ok("open_project", json!({ "path": "Round Trip" }));
        assert_eq!(opened["tracks"][0]["name"], "Lead");
        assert_eq!(s.project().tempo_bpm, 97.0);
        assert_eq!(note_count(&s), 4);
        assert!(s.call("open_project", json!({ "path": "nope" })).is_err());
    }

    #[test]
    fn the_studio_knows_the_open_file() {
        use crate::testing::FakeHost;
        let mut s = Studio::new();
        s.host = Some(FakeHost::default());
        s.ok("new_project", json!({ "name": "Elsewhere" }));
        assert_eq!(s.host.as_ref().unwrap().file.as_ref().unwrap().0, None);

        // Saved somewhere of its own, then saved again without a path: the same file.
        let custom = s.data_dir.join("mine/custom.nervess");
        s.ok("save_project", json!({ "path": custom }));
        let (file, rev) = s.host.as_ref().unwrap().file.clone().unwrap();
        assert_eq!(file.as_deref(), Some(custom.as_path()));
        assert_eq!(rev, s.session.revision());
        s.ok(
            "create_track",
            json!({ "name": "Pad", "instrument": "basic" }),
        );
        let again = s.ok("save_project", json!({}));
        assert_eq!(PathBuf::from(again["path"].as_str().unwrap()), custom);
        assert_eq!(
            s.host.as_ref().unwrap().file.as_ref().unwrap().1,
            s.session.revision()
        );

        // Opening a file makes it the open one, at the revision of the load.
        s.ok("new_project", json!({}));
        s.ok("open_project", json!({ "path": custom }));
        let (file, rev) = s.host.as_ref().unwrap().file.clone().unwrap();
        assert!(file.unwrap().ends_with("mine/custom.nervess"));
        assert_eq!(rev, s.session.revision());
        assert_eq!(s.host.as_ref().unwrap().loads, 3);
        let open = s.host.as_ref().unwrap().file.clone().unwrap().0;
        assert_eq!(s.ok("list_projects", json!({}))["current"], json!(open));
    }

    #[test]
    fn exported_midi_imports_with_the_same_notes() {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Lead", "instrument": "basic", "notes": "C4 E4 [G4 B4]:2" }),
        );
        s.ok(
            "create_track",
            json!({ "name": "Bass", "instrument": "basic", "notes": "C2:2 G2:2" }),
        );
        let out = s.ok("export_midi", json!({ "path": "out/song" }));
        assert_eq!(out["notes"], 6);
        let path = out["path"].as_str().unwrap().to_string();
        assert!(path.ends_with("out/song.mid"));

        s.ok("new_project", json!({}));
        let imported = s.ok("import_midi", json!({ "path": path }));
        assert_eq!(imported["notes"], 6);
        assert_eq!(imported["tracks"].as_array().unwrap().len(), 2);
        assert_eq!(note_count(&s), 6);

        // Into an existing track: one clip, no new tracks, one undo step.
        let only_lead = s.ok(
            "export_midi",
            json!({ "path": "lead.mid", "tracks": ["Lead"] }),
        );
        assert_eq!(only_lead["notes"], 4);
        s.ok(
            "import_midi",
            json!({ "path": "lead.mid", "track": "Bass", "at": "3.1" }),
        );
        assert_eq!(s.project().tracks.len(), 2);
        assert_eq!(note_count(&s), 10);
        s.ok("undo", json!({}));
        assert_eq!(note_count(&s), 6);
    }

    #[test]
    fn bounce_writes_non_silent_wavs() {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Lead", "instrument": "basic", "notes": "C4 E4 G4 C5" }),
        );
        let out = s.ok(
            "bounce",
            json!({ "stems": true, "tail_seconds": 0.2, "bit_depth": "16" }),
        );
        let files = out["files"].as_array().unwrap();
        assert_eq!(files.len(), 2, "the mix and one stem");
        for f in files {
            let path = PathBuf::from(f["path"].as_str().unwrap());
            assert!(path.is_absolute());
            let audio = studio_engine::wav::read(&path).unwrap();
            let peak = audio.left.iter().fold(0f32, |m, x| m.max(x.abs()));
            assert!(peak > 0.01, "{} is silent", path.display());
            assert!(f["peak_db"].as_f64().unwrap() > -40.0);
            assert_eq!(f["silent"], false);
        }
        assert!(files[0]["track"].is_null());
    }

    #[test]
    fn imports_a_sample_onto_an_audio_track() {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Lead", "instrument": "basic", "notes": "C4" }),
        );
        let out = s.ok("bounce", json!({ "path": "in.wav", "tail_seconds": 0.0 }));
        let wav = out["files"][0]["path"].as_str().unwrap().to_string();
        s.ok("create_track", json!({ "name": "Loops", "kind": "audio" }));
        let v = s.ok(
            "import_sample",
            json!({ "path": wav, "track": "Loops", "start": 4 }),
        );
        let stored = v["sample"]["path"].as_str().unwrap();
        let stored_path = Path::new(stored);
        assert!(
            stored_path.parent().unwrap().ends_with("samples"),
            "{stored}"
        );
        assert!(stored_path
            .file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .starts_with("in-"));
        let clip = s.project().clip(v["clip"].as_u64().unwrap()).unwrap();
        assert_eq!(clip.start, 4.0);
        // The bounce is the one-bar clip with no tail: 2 s, which is 4 beats at 120 bpm.
        assert!((clip.length - 4.0).abs() < 0.01, "{}", clip.length);
        assert!(s
            .call("import_sample", json!({ "path": wav, "track": "Lead" }))
            .is_err());
    }
}
