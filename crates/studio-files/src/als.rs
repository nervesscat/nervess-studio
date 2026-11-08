//! Ableton Live sets (`.als`): gzipped XML, read only.
//!
//! Brought over: the track list (MIDI, audio, group and return tracks with their names,
//! colours, volume, pan, mute, solo, sends and group nesting), the arrangement's MIDI clips
//! with their notes and its audio clips (the sample by absolute path, start, length, offset,
//! fades and gain), the tempo with its automation (as steps), the time signature, the loop
//! and the locators as markers. Looped clips are flattened: a MIDI clip gets its loop's notes
//! repeated, an audio clip becomes one clip per pass. Live 9 to 12 are read (`MainSequencer`
//! or the older `Sequencer`, `MasterTrack` or Live 12's `MainTrack`, file references as a
//! path string or as path elements).
//!
//! Not brought over, each reported in [`Import::warnings`]: Live's devices (the plugins and
//! built-in devices found are named), session (clip launcher) clips, automation, deactivated
//! clips, warping that stretches a sample (it plays at its original speed) and transposed
//! samples. MIDI tracks get [`ImportOptions::instrument`] instead of their devices.
//!
//! Like the MIDI import this never touches the project: it returns the [`Command`]s that add
//! the set, built against a scratch copy so their ids line up when the caller runs them as one
//! `Session::execute_batch` (one undo step).

use crate::{io_err, Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use studio_core::{apply, Beats, Command, Id, NoteSpec, Project, TempoChange, TrackKind};

/// The file extension.
pub const EXTENSION: &str = "als";

/// At most this many pieces per looped clip (a loop of a few beats over a long clip).
const MAX_PASSES: usize = 4096;
/// Live's fader floor (-70 dB): a send at or below it is off.
const SEND_OFF: f64 = 0.000_317;

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct ImportOptions {
    /// Where relative sample paths resolve: the folder of the `.als` file.
    pub base_dir: Option<PathBuf>,
    /// Where the clips start, in beats.
    pub at: Beats,
    /// Take the set's name, tempo, tempo changes, time signature, loop, locators and master
    /// volume (default: when the project is empty and importing at beat 0).
    pub whole_project: Option<bool>,
    /// Instrument for the MIDI tracks, whose Live devices are not brought over (default
    /// `synth.poly`, else the first registered synth; an empty string for none).
    pub instrument: Option<String>,
}

/// What an import will do: the commands, and a summary for the caller to report.
#[derive(Debug, Clone, Serialize)]
pub struct Import {
    pub commands: Vec<Command>,
    /// The set's name: its file name without the extension (none from bytes alone).
    pub name: Option<String>,
    /// The Live version that saved it, e.g. "Ableton Live 11.3.13".
    pub application: Option<String>,
    pub tempo_bpm: Option<f64>,
    pub tracks: usize,
    pub clips: usize,
    pub notes: usize,
    /// The sample files the audio clips play, as absolute paths where the folder is known.
    pub audio_files: Vec<PathBuf>,
    /// Plugins the set uses, with their format: "Serum (VST3)", "Pro-Q 3 (AU)".
    pub plugins: Vec<String>,
    /// What could not be brought over, one line each.
    pub warnings: Vec<String>,
    pub length_beats: Beats,
}

type Node<'a, 'i> = roxmltree::Node<'a, 'i>;

fn invalid(reason: impl Into<String>) -> Error {
    Error::Invalid {
        path: "ableton live set".into(),
        reason: reason.into(),
    }
}

fn child<'a, 'i>(n: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    n.children().find(|c| c.has_tag_name(name))
}

fn children<'a, 'i>(n: Node<'a, 'i>, name: &'static str) -> impl Iterator<Item = Node<'a, 'i>> {
    n.children().filter(move |c| c.has_tag_name(name))
}

fn path<'a, 'i>(n: Node<'a, 'i>, names: &[&str]) -> Option<Node<'a, 'i>> {
    names.iter().try_fold(n, |n, name| child(n, name))
}

/// The `Value` attribute of child `tag`: Live's `<Tag Value="..."/>`.
fn value<'a>(n: Node<'a, '_>, tag: &str) -> Option<&'a str> {
    child(n, tag)?.attribute("Value")
}

fn value_f64(n: Node, tag: &str) -> Option<f64> {
    value(n, tag)?
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
}

fn value_bool(n: Node, tag: &str) -> Option<bool> {
    match value(n, tag)?.trim() {
        "true" | "1" => Some(true),
        "false" | "0" => Some(false),
        _ => None,
    }
}

/// A parameter's set value: `<Tag><Manual Value="..."/></Tag>`.
fn manual(n: Node, tag: &str) -> Option<f64> {
    value_f64(child(n, tag)?, "Manual")
}

fn attr_f64(n: Node, name: &str) -> Option<f64> {
    n.attribute(name)?
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
}

fn linear_to_db(v: f64) -> f32 {
    if v <= 0.0 {
        -144.0
    } else {
        (20.0 * v.log10()).clamp(-144.0, 24.0) as f32
    }
}

/// Live's colour palette, by the index a track or clip stores.
const COLORS: [&str; 70] = [
    "#ff94a6", "#ffa529", "#cc9927", "#f7f47c", "#bffb00", "#1aff2f", "#25ffa8", "#5cffe8",
    "#8bc5ff", "#5480e4", "#92a7ff", "#d86ce4", "#e553a0", "#ffffff", "#ff3636", "#f66c03",
    "#99724b", "#fff034", "#87ff67", "#3dc300", "#00bfaf", "#19e9ff", "#10a4ee", "#007dc0",
    "#886ce4", "#b677c6", "#ff39d4", "#d0d0d0", "#e2675a", "#ffa374", "#d3ad71", "#edffae",
    "#d2e498", "#bad074", "#9bc48d", "#d4fde1", "#cdf1f8", "#b9c1e3", "#cdbbe4", "#ae98e5",
    "#e5dce1", "#a9a9a9", "#c6928b", "#b78256", "#99836a", "#bfba69", "#a6be00", "#7db04d",
    "#88c2ba", "#9bb3c4", "#85a5c2", "#8393cc", "#a595b5", "#bf9fbe", "#bc7196", "#7b7b7b",
    "#af3333", "#a95131", "#724f41", "#dbc300", "#85961f", "#539f31", "#0a9c8e", "#236384",
    "#1a2f96", "#2f52a2", "#624bad", "#a34bad", "#cc2e6e", "#3c3c3c",
];

fn color_of(n: Node) -> Option<String> {
    let i = value(n, "Color")
        .or_else(|| value(n, "ColorIndex"))?
        .trim()
        .parse::<usize>()
        .ok()?;
    COLORS.get(i).map(|c| c.to_string())
}

/// Live's time signature parameter: `(numerator - 1) + 99 * log2(denominator)`.
fn time_signature(v: f64) -> Option<(u8, u8)> {
    if !(0.0..=494.0).contains(&v) {
        return None;
    }
    let v = v.round() as u32;
    let numerator = (v % 99 + 1) as u8;
    let denominator = 1u8 << (v / 99);
    Some((numerator, denominator))
}

/// The pieces a clip `len` long plays, when its content starts at `start` and, when it loops,
/// repeats `lo..hi` after the first pass: (clip-local start, clip-local end, content position
/// at that start), all in the content's unit.
fn passes(len: f64, start: f64, looped: Option<(f64, f64)>) -> Vec<(f64, f64, f64)> {
    let Some((lo, hi)) = looped.filter(|(lo, hi)| hi - lo > 1e-6) else {
        return vec![(0.0, len, start)];
    };
    let mut out = Vec::new();
    let (mut t, mut c) = (0.0, if start >= hi - 1e-9 { lo } else { start });
    while t < len - 1e-9 && out.len() < MAX_PASSES {
        let span = (hi - c).min(len - t);
        out.push((t, t + span, c));
        t += span;
        c = lo;
    }
    out
}

/// A warped clip's warp markers: (beat, seconds into the sample), in beat order.
struct Warp(Vec<(f64, f64)>);

impl Warp {
    /// Seconds into the sample at content beat `b`; past the markers, the nearest segment's
    /// rate goes on (`spb` seconds per beat with fewer than two markers).
    fn seconds(&self, b: f64, spb: f64) -> f64 {
        let w = &self.0;
        match w.len() {
            0 => b * spb,
            1 => w[0].1 + (b - w[0].0) * spb,
            n => {
                let i = w.partition_point(|(wb, _)| *wb <= b).clamp(1, n - 1);
                let ((b0, s0), (b1, s1)) = (w[i - 1], w[i]);
                if b1 - b0 <= 1e-12 {
                    s0
                } else {
                    s0 + (b - b0) * (s1 - s0) / (b1 - b0)
                }
            }
        }
    }
}

/// Where a sample is: the first candidate that exists, else the likeliest one.
fn sample_path(file_ref: Node, base_dir: Option<&Path>) -> Option<(PathBuf, bool)> {
    let absolute = value(file_ref, "Path")
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(PathBuf::from);
    // Live 11+: a string; Live 9/10: path elements and the file's name.
    let relative: Option<PathBuf> = match child(file_ref, "RelativePath") {
        Some(r) if r.attribute("Value").is_some() => r
            .attribute("Value")
            .map(|v| v.trim().replace('\\', "/"))
            .filter(|v| !v.is_empty())
            .map(PathBuf::from),
        Some(r) => {
            let mut p = PathBuf::new();
            for e in children(r, "RelativePathElement") {
                if let Some(d) = e.attribute("Dir").filter(|d| !d.is_empty()) {
                    p.push(d);
                }
            }
            value(file_ref, "Name")
                .filter(|n| !n.is_empty())
                .map(|n| p.join(n))
        }
        None => None,
    };
    let relative = relative.filter(|r| !r.as_os_str().is_empty());
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(r) = &relative {
        match base_dir {
            Some(dir) if r.is_relative() => candidates.push(dir.join(r)),
            _ => candidates.push(r.clone()),
        }
    }
    if let Some(a) = &absolute {
        candidates.push(a.clone());
    }
    if let Some(found) = candidates.iter().find(|p| p.exists()) {
        return Some((found.clone(), true));
    }
    // Neither is there: the set's own folder is likelier to be right once the files are
    // collected, unless the path in the set is all there is.
    let pick = match (&relative, base_dir) {
        (Some(_), Some(_)) => candidates.first(),
        _ => absolute.as_ref().or(candidates.first()),
    };
    pick.map(|p| (p.clone(), false))
}

/// The devices on a track's chain, by name ("Serum (VST3)", "Eq8"); plugins also go to
/// `plugins`.
fn devices(track: Node, plugins: &mut Vec<String>) -> Vec<String> {
    let mut out = Vec::new();
    let Some(chain) = child(track, "DeviceChain") else {
        return out;
    };
    for d in chain.descendants().filter(|d| {
        d.is_element()
            && d.parent_element()
                .is_some_and(|p| p.has_tag_name("Devices"))
    }) {
        let tag = d.tag_name().name();
        let desc = child(d, "PluginDesc");
        let plugin = match tag {
            "PluginDevice" => desc.and_then(|p| {
                if let Some(i) = child(p, "Vst3PluginInfo") {
                    value(i, "Name").map(|n| format!("{} (VST3)", n.trim()))
                } else {
                    child(p, "VstPluginInfo")
                        .and_then(|i| value(i, "PlugName").or_else(|| value(i, "Name")))
                        .map(|n| format!("{} (VST)", n.trim()))
                }
            }),
            "AuPluginDevice" => desc
                .and_then(|p| child(p, "AuPluginInfo"))
                .and_then(|i| value(i, "Name"))
                .map(|n| format!("{} (AU)", n.trim())),
            _ => None,
        };
        let label = match plugin {
            Some(p) => {
                if !plugins.contains(&p) {
                    plugins.push(p.clone());
                }
                p
            }
            None => tag.to_string(),
        };
        if !out.contains(&label) {
            out.push(label);
        }
    }
    out
}

struct TrackIn<'a, 'i> {
    node: Node<'a, 'i>,
    als_id: Option<String>,
    group: Option<String>,
    kind: TrackKind,
    name: String,
}

/// The tempo map and its points from the master track, or nothing when it has no tempo.
fn tempo_of(master: Node, warnings: &mut Vec<String>) -> Option<(f64, Vec<TempoChange>)> {
    let tempo = path(master, &["DeviceChain", "Mixer", "Tempo"])?;
    let bpm = value_f64(tempo, "Manual").filter(|b| (10.0..=1000.0).contains(b))?;
    let target = child(tempo, "AutomationTarget").and_then(|t| t.attribute("Id"));
    let mut points: Vec<(f64, f64)> = Vec::new();
    if let (Some(target), Some(envs)) =
        (target, path(master, &["AutomationEnvelopes", "Envelopes"]))
    {
        for env in children(envs, "AutomationEnvelope") {
            let pointee = child(env, "EnvelopeTarget").and_then(|t| value(t, "PointeeId"));
            if pointee != Some(target) {
                continue;
            }
            if let Some(events) = path(env, &["Automation", "Events"]) {
                for e in children(events, "FloatEvent") {
                    if let (Some(t), Some(v)) = (attr_f64(e, "Time"), attr_f64(e, "Value")) {
                        if (10.0..=1000.0).contains(&v) {
                            points.push((t, v));
                        }
                    }
                }
            }
        }
    }
    points.sort_by(|a, b| a.0.total_cmp(&b.0));
    // The point before the arrangement (Live's -63072000) holds the starting tempo.
    let start = points
        .iter()
        .rev()
        .find(|(t, _)| *t <= 1e-9)
        .map_or(bpm, |p| p.1);
    let later: Vec<(f64, f64)> = points.iter().copied().filter(|(t, _)| *t > 1e-9).collect();
    // Live ramps between points; a step is two points at one time.
    let mut prev = points.iter().rev().find(|(t, _)| *t <= 1e-9).copied();
    let mut ramps = false;
    let mut changes: Vec<TempoChange> = Vec::new();
    let mut last = start;
    for &(t, v) in &later {
        if let Some((pt, pv)) = prev {
            if t - pt > 1e-6 && (v - pv).abs() > 1e-6 {
                ramps = true;
            }
        }
        prev = Some((t, v));
        if (v - last).abs() > 1e-9 {
            changes.retain(|c| (c.beat - t).abs() > 1e-9);
            changes.push(TempoChange { beat: t, bpm: v });
            last = v;
        }
    }
    if ramps {
        warnings.push("tempo ramps are imported as steps at their points".into());
    }
    Some((start, changes))
}

/// Reads a Live set (gzipped, or its plain XML) into commands that add it to `project`.
pub fn import(project: &Project, bytes: &[u8], opts: &ImportOptions) -> Result<Import> {
    import_named(project, bytes, opts, None)
}

fn import_named(
    project: &Project,
    bytes: &[u8],
    opts: &ImportOptions,
    name: Option<String>,
) -> Result<Import> {
    let raw = if bytes.starts_with(&[0x1f, 0x8b]) {
        let mut out = Vec::new();
        flate2::read::MultiGzDecoder::new(bytes)
            .take(1 << 31)
            .read_to_end(&mut out)
            .map_err(|e| invalid(format!("not a readable gzip file: {e}")))?;
        out
    } else {
        bytes.to_vec()
    };
    let text = std::str::from_utf8(&raw).map_err(|_| invalid("not a Live set (not UTF-8)"))?;
    let doc =
        roxmltree::Document::parse(text).map_err(|e| invalid(format!("not a Live set: {e}")))?;
    let root = doc.root_element();
    if !root.has_tag_name("Ableton") {
        return Err(invalid("not a Live set (no <Ableton>)"));
    }
    let set = child(root, "LiveSet").ok_or_else(|| invalid("no <LiveSet>"))?;
    let application = root
        .attribute("Creator")
        .map(|c| c.trim().to_string())
        .filter(|c| !c.is_empty());

    let whole = opts
        .whole_project
        .unwrap_or(opts.at == 0.0 && project.tracks.is_empty() && project.clips.is_empty());
    let mut warnings: Vec<String> = Vec::new();
    let mut plugins: Vec<String> = Vec::new();

    let master = child(set, "MasterTrack").or_else(|| child(set, "MainTrack"));
    let tempo = master.and_then(|m| tempo_of(m, &mut warnings));
    let time_sig = master
        .and_then(|m| path(m, &["DeviceChain", "Mixer"]))
        .and_then(|m| manual(m, "TimeSignature"))
        .and_then(time_signature);
    // The set's tempo map, for unwarped audio (its content runs in seconds).
    let mut tm = Project {
        tempo_bpm: project.tempo_bpm,
        tempo_changes: project.tempo_changes.clone(),
        ..Project::default()
    };
    if let Some((bpm, changes)) = &tempo {
        tm.tempo_bpm = *bpm;
        tm.tempo_changes = changes.clone();
    }

    let mut scratch = project.clone();
    let mut commands = Vec::new();
    let mut run = |scratch: &mut Project, cmd: Command| -> Result<Vec<Id>> {
        let out = apply(scratch, &cmd).map_err(|e| invalid(e.to_string()))?;
        commands.push(cmd);
        Ok(out.created)
    };
    let at = opts.at.max(0.0);

    if whole {
        if let Some(name) = &name {
            run(&mut scratch, Command::SetProjectName { name: name.clone() })?;
        }
        if let Some((bpm, changes)) = &tempo {
            run(&mut scratch, Command::SetTempo { bpm: *bpm })?;
            for c in changes {
                run(
                    &mut scratch,
                    Command::AddTempoChange {
                        beat: c.beat + at,
                        bpm: c.bpm,
                    },
                )?;
            }
        }
        if let Some((numerator, denominator)) = time_sig {
            run(
                &mut scratch,
                Command::SetTimeSignature {
                    numerator,
                    denominator,
                },
            )?;
        }
        if let Some(v) = master
            .and_then(|m| path(m, &["DeviceChain", "Mixer"]))
            .and_then(|m| manual(m, "Volume"))
        {
            let volume_db = linear_to_db(v);
            if volume_db.abs() > 0.01 {
                run(&mut scratch, Command::SetMasterVolume { volume_db })?;
            }
        }
    }

    // Tracks.
    let mut tracks: Vec<TrackIn> = Vec::new();
    if let Some(ts) = child(set, "Tracks") {
        for t in ts.children().filter(|c| c.is_element()) {
            let kind = match t.tag_name().name() {
                "MidiTrack" => TrackKind::Instrument,
                "AudioTrack" => TrackKind::Audio,
                "GroupTrack" => TrackKind::Group,
                "ReturnTrack" => TrackKind::Return,
                _ => continue,
            };
            let n = child(t, "Name");
            let name = n
                .and_then(|n| value(n, "EffectiveName"))
                .or_else(|| n.and_then(|n| value(n, "UserName")))
                .map(str::trim)
                .filter(|n| !n.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| {
                    match kind {
                        TrackKind::Instrument => "MIDI",
                        TrackKind::Audio => "Audio",
                        TrackKind::Group => "Group",
                        TrackKind::Return => "Return",
                    }
                    .to_string()
                });
            tracks.push(TrackIn {
                node: t,
                als_id: t.attribute("Id").map(str::to_string),
                group: value(t, "TrackGroupId")
                    .map(str::trim)
                    .filter(|g| *g != "-1" && !g.is_empty())
                    .map(str::to_string),
                kind,
                name,
            });
        }
    }

    let instrument = match &opts.instrument {
        Some(k) if k.is_empty() => None,
        Some(k) => Some(k.clone()),
        None => crate::midi::default_instrument(&["synth.poly"]),
    };
    let mut ids: Vec<Id> = Vec::new();
    let mut by_als: HashMap<String, Id> = HashMap::new();
    for t in &tracks {
        let id = run(
            &mut scratch,
            Command::AddTrack {
                name: t.name.clone(),
                kind: t.kind,
                color: color_of(t.node),
                index: None,
            },
        )?[0];
        ids.push(id);
        if let Some(a) = &t.als_id {
            by_als.insert(a.clone(), id);
        }
        if t.kind == TrackKind::Instrument {
            if let Some(kind) = &instrument {
                run(
                    &mut scratch,
                    Command::SetInstrument {
                        track: id,
                        kind: kind.clone(),
                        name: None,
                    },
                )?;
            }
        }
    }
    // Group nesting.
    for (t, &me) in tracks.iter().zip(&ids) {
        let Some(group) = t.group.as_ref().and_then(|g| by_als.get(g).copied()) else {
            continue;
        };
        if t.kind == TrackKind::Return || group == me {
            continue;
        }
        let cmd = Command::SetTrackGroup {
            track: me,
            group: Some(group),
        };
        if scratch.track(group).map(|g| g.kind) == Some(TrackKind::Group)
            && apply(&mut scratch.clone(), &cmd).is_ok()
        {
            run(&mut scratch, cmd)?;
        }
    }
    // Mixer and sends (send `i` of a track goes to the `i`th return track).
    let returns: Vec<Id> = tracks
        .iter()
        .zip(&ids)
        .filter(|(t, _)| t.kind == TrackKind::Return)
        .map(|(_, id)| *id)
        .collect();
    for (t, &track) in tracks.iter().zip(&ids) {
        let Some(mixer) = path(t.node, &["DeviceChain", "Mixer"]) else {
            continue;
        };
        if let Some(v) = manual(mixer, "Volume") {
            let volume_db = linear_to_db(v);
            if volume_db.abs() > 0.01 {
                run(&mut scratch, Command::SetTrackVolume { track, volume_db })?;
            }
        }
        if let Some(pan) = manual(mixer, "Pan") {
            let pan = pan.clamp(-1.0, 1.0) as f32;
            if pan.abs() > 1e-4 {
                run(&mut scratch, Command::SetTrackPan { track, pan })?;
            }
        }
        if child(mixer, "Speaker").and_then(|s| value_bool(s, "Manual")) == Some(false) {
            run(&mut scratch, Command::SetTrackMute { track, mute: true })?;
        }
        if value_bool(mixer, "SoloSink") == Some(true) {
            run(&mut scratch, Command::SetTrackSolo { track, solo: true })?;
        }
        if let Some(sends) = child(mixer, "Sends") {
            for (i, holder) in children(sends, "TrackSendHolder").enumerate() {
                let Some(&target) = returns.get(i) else { break };
                if target == track || value_bool(holder, "Active") == Some(false) {
                    continue;
                }
                let Some(v) = manual(holder, "Send").filter(|v| *v > SEND_OFF) else {
                    continue;
                };
                run(
                    &mut scratch,
                    Command::SetSend {
                        track,
                        target,
                        level_db: linear_to_db(v),
                        pre_fader: false,
                    },
                )?;
            }
        }
    }

    // Devices are not mapped: say which.
    let mut chains: Vec<(String, Vec<String>)> = Vec::new();
    for t in &tracks {
        let d = devices(t.node, &mut plugins);
        if !d.is_empty() {
            chains.push((t.name.clone(), d));
        }
    }
    if let Some(m) = master {
        let d = devices(m, &mut plugins);
        if !d.is_empty() {
            chains.push(("Master".into(), d));
        }
    }

    // The arrangement.
    let mut clips = 0;
    let mut notes_total = 0;
    let mut length_beats: Beats = 0.0;
    let mut audio_files: Vec<PathBuf> = Vec::new();
    let mut missing: Vec<String> = Vec::new();
    let (mut session, mut disabled, mut stretched, mut transposed, mut lanes) = (0, 0, 0, 0, 0);
    for (t, &track) in tracks.iter().zip(&ids) {
        lanes += path(t.node, &["AutomationEnvelopes", "Envelopes"])
            .map_or(0, |e| children(e, "AutomationEnvelope").count());
        let Some(chain) = child(t.node, "DeviceChain") else {
            continue;
        };
        let Some(seq) = child(chain, "MainSequencer").or_else(|| child(chain, "Sequencer")) else {
            continue;
        };
        if let Some(slots) = child(seq, "ClipSlotList") {
            session += slots
                .descendants()
                .filter(|d| d.has_tag_name("MidiClip") || d.has_tag_name("AudioClip"))
                .count();
        }
        let events = ["ClipTimeable", "Sample"]
            .iter()
            .filter_map(|holder| path(seq, &[holder, "ArrangerAutomation", "Events"]));
        for events in events {
            for clip in events.children().filter(|c| c.is_element()) {
                let is_midi = clip.has_tag_name("MidiClip");
                if !is_midi && !clip.has_tag_name("AudioClip") {
                    continue;
                }
                let want = if is_midi {
                    TrackKind::Instrument
                } else {
                    TrackKind::Audio
                };
                if t.kind != want {
                    continue;
                }
                if value_bool(clip, "Disabled") == Some(true) {
                    disabled += 1;
                    continue;
                }
                let Some(start) =
                    value_f64(clip, "CurrentStart").or_else(|| attr_f64(clip, "Time"))
                else {
                    continue;
                };
                let Some(end) = value_f64(clip, "CurrentEnd").filter(|e| *e > start + 1e-9) else {
                    continue;
                };
                let name = value(clip, "Name")
                    .map(str::trim)
                    .filter(|n| !n.is_empty())
                    .map(str::to_string);
                let lp = child(clip, "Loop");
                let loop_start = lp.and_then(|l| value_f64(l, "LoopStart")).unwrap_or(0.0);
                let loop_end = lp.and_then(|l| value_f64(l, "LoopEnd"));
                let loop_on = lp.and_then(|l| value_bool(l, "LoopOn")) == Some(true);
                let rel = lp
                    .and_then(|l| value_f64(l, "StartRelative"))
                    .unwrap_or(0.0);
                let (content_start, looped) = if loop_on {
                    (loop_start + rel, loop_end.map(|e| (loop_start, e)))
                } else {
                    (loop_start, None)
                };
                // Clips before the arrangement's start are cut to it.
                let start_at = start + at;
                if is_midi {
                    let len = end - start;
                    let mut content: Vec<(u8, f64, f64, f32)> = Vec::new();
                    for kt in path(clip, &["Notes", "KeyTracks"])
                        .into_iter()
                        .flat_map(|k| children(k, "KeyTrack"))
                    {
                        let Some(pitch) = value_f64(kt, "MidiKey")
                            .filter(|k| (0.0..=127.0).contains(k))
                            .map(|k| k as u8)
                        else {
                            continue;
                        };
                        for n in child(kt, "Notes")
                            .into_iter()
                            .flat_map(|n| children(n, "MidiNoteEvent"))
                        {
                            if n.attribute("IsEnabled") == Some("false") {
                                continue;
                            }
                            let (Some(time), Some(dur)) =
                                (attr_f64(n, "Time"), attr_f64(n, "Duration"))
                            else {
                                continue;
                            };
                            let vel = attr_f64(n, "Velocity").unwrap_or(100.0);
                            content.push((pitch, time, dur, (vel / 127.0).clamp(0.0, 1.0) as f32));
                        }
                    }
                    let mut notes: Vec<NoteSpec> = Vec::new();
                    for (t0, t1, c0) in passes(len, content_start, looped) {
                        let c1 = c0 + (t1 - t0);
                        for &(pitch, time, dur, velocity) in &content {
                            if time < c0 - 1e-9 || time >= c1 - 1e-9 {
                                continue;
                            }
                            let s = t0 + (time - c0);
                            let length = dur.min(t1 - s);
                            if length <= 1e-9 {
                                continue;
                            }
                            notes.push(NoteSpec {
                                pitch,
                                start: s,
                                length,
                                velocity,
                            });
                        }
                    }
                    // Cut to the arrangement's start.
                    let shift = (-start_at).max(0.0);
                    let notes: Vec<NoteSpec> = notes
                        .into_iter()
                        .filter(|n| n.start >= shift - 1e-9)
                        .map(|n| NoteSpec {
                            start: (n.start - shift).max(0.0),
                            ..n
                        })
                        .collect();
                    let length = len - shift;
                    if length <= 1e-9 {
                        continue;
                    }
                    let clip_id = run(
                        &mut scratch,
                        Command::AddMidiClip {
                            track,
                            start: start_at.max(0.0),
                            length,
                            name,
                        },
                    )?[0];
                    clips += 1;
                    length_beats = length_beats.max(start_at.max(0.0) + length);
                    if !notes.is_empty() {
                        notes_total += notes.len();
                        run(
                            &mut scratch,
                            Command::AddNotes {
                                clip: clip_id,
                                notes,
                            },
                        )?;
                    }
                    continue;
                }

                // Audio.
                let Some(file_ref) = path(clip, &["SampleRef", "FileRef"]) else {
                    continue;
                };
                let Some((file, exists)) = sample_path(file_ref, opts.base_dir.as_deref()) else {
                    continue;
                };
                let source = file.to_string_lossy().into_owned();
                if !exists && !missing.contains(&source) {
                    missing.push(source.clone());
                }
                if !audio_files.contains(&file) {
                    audio_files.push(file);
                }
                let warped = value_bool(clip, "IsWarped") == Some(true);
                let pitch = value_f64(clip, "PitchCoarse").unwrap_or(0.0)
                    + value_f64(clip, "PitchFine").unwrap_or(0.0) / 100.0;
                if pitch.abs() > 1e-6 {
                    transposed += 1;
                }
                let spb = 60.0 / tm.tempo_bpm.max(1.0);
                let warp = Warp({
                    let mut w: Vec<(f64, f64)> = child(clip, "WarpMarkers")
                        .into_iter()
                        .flat_map(|w| children(w, "WarpMarker"))
                        .filter_map(|m| Some((attr_f64(m, "BeatTime")?, attr_f64(m, "SecTime")?)))
                        .collect();
                    w.sort_by(|a, b| a.0.total_cmp(&b.0));
                    w
                });
                // Clip-local time and content run in beats when warped, in seconds when not.
                let clip_s = tm.beats_to_seconds(start);
                let len = if warped {
                    end - start
                } else {
                    tm.beats_to_seconds(end) - clip_s
                };
                let to_beats = |local: f64| {
                    if warped {
                        start + local
                    } else {
                        tm.seconds_to_beats(clip_s + local)
                    }
                };
                let pieces = passes(len, content_start, looped);
                if warped {
                    let real = tm.beats_to_seconds(end) - clip_s;
                    let content: f64 = pieces
                        .iter()
                        .map(|(t0, t1, c0)| {
                            warp.seconds(c0 + (t1 - t0), spb) - warp.seconds(*c0, spb)
                        })
                        .sum();
                    if real > 0.0 && (content / real - 1.0).abs() > 0.01 {
                        stretched += 1;
                    }
                }
                let fades = child(clip, "Fades");
                let fade = |tag: &str| {
                    fades
                        .and_then(|f| value_f64(f, tag))
                        .filter(|v| *v > 1e-6)
                        .unwrap_or(0.0)
                };
                let (fade_in, fade_out) = if warped {
                    (fade("FadeInLength"), fade("FadeOutLength"))
                } else {
                    (
                        to_beats(fade("FadeInLength").min(len)) - start,
                        end - to_beats((len - fade("FadeOutLength")).max(0.0)),
                    )
                };
                let gain_db = value_f64(clip, "SampleVolume")
                    .map(linear_to_db)
                    .filter(|g| g.abs() > 0.01);
                let count = pieces.len();
                for (i, (t0, t1, c0)) in pieces.into_iter().enumerate() {
                    let (b0, b1) = (to_beats(t0) + at, to_beats(t1) + at);
                    let offset = if warped { warp.seconds(c0, spb) } else { c0 };
                    // Cut to the arrangement's start.
                    let lo = b0.max(0.0);
                    if b1 <= lo + 1e-9 {
                        continue;
                    }
                    let offset =
                        offset + (tm.beats_to_seconds(lo - at) - tm.beats_to_seconds(b0 - at));
                    let length = b1 - lo;
                    let clip_id = run(
                        &mut scratch,
                        Command::AddAudioClip {
                            track,
                            start: lo,
                            length,
                            source: source.clone(),
                            name: name.clone(),
                        },
                    )?[0];
                    clips += 1;
                    length_beats = length_beats.max(b1);
                    let fade_in_beats = (i == 0 && fade_in > 0.0).then_some(fade_in.min(length));
                    let fade_out_beats =
                        (i + 1 == count && fade_out > 1e-9).then_some(fade_out.min(length));
                    run(
                        &mut scratch,
                        Command::SetAudioClip {
                            clip: clip_id,
                            offset_seconds: Some(offset.max(0.0)),
                            gain_db,
                            fade_in_beats,
                            fade_out_beats,
                        },
                    )?;
                }
            }
        }
    }

    if whole {
        if let Some(locs) = path(set, &["Locators", "Locators"]) {
            for l in children(locs, "Locator") {
                let Some(beat) = value_f64(l, "Time") else {
                    continue;
                };
                let name = value(l, "Name")
                    .map(str::trim)
                    .filter(|n| !n.is_empty())
                    .map(str::to_string);
                run(
                    &mut scratch,
                    Command::AddMarker {
                        beat: (beat + at).max(0.0),
                        name,
                        color: None,
                    },
                )?;
            }
        }
        if let Some(tr) = child(set, "Transport") {
            let on = value_bool(tr, "LoopOn") == Some(true);
            let a = value_f64(tr, "LoopStart");
            let len = value_f64(tr, "LoopLength");
            if let (true, Some(a), Some(len)) = (on, a, len) {
                let a = (a + at).max(0.0);
                if len > 0.0 {
                    run(
                        &mut scratch,
                        Command::SetLoopRegion {
                            region: Some((a, a + len)),
                        },
                    )?;
                }
            }
        }
    }

    for (track, list) in &chains {
        warnings.push(format!(
            "devices on {track:?} are not imported: {}",
            list.join(", ")
        ));
    }
    if session > 0 {
        warnings.push(format!(
            "{session} session (clip launcher) clip(s) are not imported, only the arrangement"
        ));
    }
    if disabled > 0 {
        warnings.push(format!("{disabled} deactivated clip(s) are left out"));
    }
    if stretched > 0 {
        warnings.push(format!(
            "{stretched} audio clip(s) are warped to another tempo in the set; they play at their original speed"
        ));
    }
    if transposed > 0 {
        warnings.push(format!(
            "{transposed} audio clip(s) are transposed in the set; they play untransposed"
        ));
    }
    if lanes > 0 {
        warnings.push(format!("{lanes} automation lane(s) are not imported"));
    }
    for m in &missing {
        warnings.push(format!("sample {m:?} is not on disk"));
    }
    if instrument.is_some() && tracks.iter().any(|t| t.kind == TrackKind::Instrument) {
        // Said once, so a caller can tell the MIDI tracks do not sound like the set.
        warnings.push(format!(
            "MIDI tracks play {} instead of their Live instruments",
            instrument.as_deref().unwrap_or_default()
        ));
    }

    Ok(Import {
        commands,
        name,
        application,
        tempo_bpm: tempo.map(|t| t.0),
        tracks: tracks.len(),
        clips,
        notes: notes_total,
        audio_files,
        plugins,
        warnings,
        length_beats,
    })
}

/// [`import`] from a file; relative sample paths resolve against its folder unless
/// `opts.base_dir` says otherwise, and the set's name is the file's.
pub fn import_file(project: &Project, path: &Path, opts: &ImportOptions) -> Result<Import> {
    let bytes = std::fs::read(path).map_err(io_err(path))?;
    let mut opts = opts.clone();
    if opts.base_dir.is_none() {
        opts.base_dir = path.parent().map(Path::to_path_buf);
    }
    let name = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty());
    import_named(project, &bytes, &opts, name).map_err(|e| match e {
        Error::Invalid { reason, .. } => Error::Invalid {
            path: path.to_path_buf(),
            reason,
        },
        e => e,
    })
}

/// Opens a Live set as a new project: the import run on an empty project.
pub fn open(path: &Path) -> Result<(Project, Import)> {
    let mut project = Project::default();
    let opts = ImportOptions {
        whole_project: Some(true),
        ..Default::default()
    };
    let import = import_file(&project, path, &opts)?;
    for cmd in &import.commands {
        apply(&mut project, cmd).map_err(|e| Error::Invalid {
            path: path.to_path_buf(),
            reason: e.to_string(),
        })?;
    }
    Ok((project, import))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use studio_core::ClipContent;

    const SONG: &str = include_str!("../fixtures/als/song.xml");
    const LIVE9: &str = include_str!("../fixtures/als/live9.xml");

    fn gz(xml: &str) -> Vec<u8> {
        let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        e.write_all(xml.as_bytes()).unwrap();
        e.finish().unwrap()
    }

    fn opts() -> ImportOptions {
        ImportOptions {
            instrument: Some(String::new()),
            ..Default::default()
        }
    }

    fn run(import: &Import) -> Project {
        let mut p = Project::default();
        for c in &import.commands {
            apply(&mut p, c).unwrap();
        }
        p
    }

    fn track<'a>(p: &'a Project, name: &str) -> &'a studio_core::Track {
        p.tracks.iter().find(|t| t.name == name).unwrap()
    }

    fn clips_of<'a>(p: &'a Project, name: &str) -> Vec<&'a studio_core::Clip> {
        let id = track(p, name).id;
        let mut c: Vec<_> = p.clips.iter().filter(|c| c.track == id).collect();
        c.sort_by(|a, b| a.start.total_cmp(&b.start));
        c
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6
    }

    #[test]
    fn tempo_time_signature_markers_and_loop() {
        let im = import(&Project::default(), &gz(SONG), &opts()).unwrap();
        assert_eq!(im.application.as_deref(), Some("Ableton Live 11.3.13"));
        assert_eq!(im.tempo_bpm, Some(128.0));
        let p = run(&im);
        assert_eq!(p.tempo_bpm, 128.0);
        assert_eq!(p.tempo_changes.len(), 1);
        assert!(close(p.tempo_changes[0].beat, 32.0) && p.tempo_changes[0].bpm == 140.0);
        assert_eq!(p.time_signature, (3, 4));
        let m: Vec<_> = p
            .markers
            .iter()
            .map(|m| (m.beat, m.name.as_str()))
            .collect();
        assert_eq!(m, [(0.0, "Intro"), (16.0, "Drop")]);
        assert_eq!(p.loop_region, Some((8.0, 24.0)));
        assert!((p.master.volume_db + 3.0).abs() < 0.01);
        assert!(!im.warnings.iter().any(|w| w.contains("ramps")));
    }

    #[test]
    fn tracks_kinds_names_colours_groups_and_mixer() {
        let im = import(&Project::default(), &gz(SONG), &opts()).unwrap();
        assert_eq!(im.tracks, 5);
        let p = run(&im);
        let kinds: Vec<_> = p.tracks.iter().map(|t| (t.name.as_str(), t.kind)).collect();
        assert_eq!(
            kinds,
            [
                ("Drums", TrackKind::Group),
                ("Kick", TrackKind::Audio),
                ("Vocal", TrackKind::Audio),
                ("Bass", TrackKind::Instrument),
                ("A-Reverb", TrackKind::Return),
            ]
        );
        let drums = track(&p, "Drums");
        assert_eq!(drums.color, "#ff3636");
        let kick = track(&p, "Kick");
        assert_eq!(kick.group, Some(drums.id));
        assert_eq!(kick.color, "#007dc0");
        assert!((kick.bus.volume_db + 6.0).abs() < 0.01);
        assert!(kick.sends.is_empty(), "a send at -70 dB is off");
        assert_eq!(track(&p, "Vocal").group, None);
        let vocal = track(&p, "Vocal");
        assert!((vocal.bus.pan - 0.25).abs() < 1e-6);
        let ret = track(&p, "A-Reverb").id;
        assert_eq!(vocal.sends.len(), 1);
        assert_eq!(vocal.sends[0].target, ret);
        assert!((vocal.sends[0].level_db + 6.0).abs() < 0.01);
        let bass = track(&p, "Bass");
        assert!(bass.mute && bass.solo);
        assert!((bass.bus.pan + 0.5).abs() < 1e-6);
        assert!(bass.sends.is_empty(), "an inactive send is left out");
        assert!(bass.instrument.is_none(), "no instrument was asked for");
    }

    #[test]
    fn midi_clips_flatten_loops_and_keep_velocity() {
        let im = import(&Project::default(), &gz(SONG), &opts()).unwrap();
        let p = run(&im);
        let bass = clips_of(&p, "Bass");
        assert_eq!(bass.len(), 2, "the deactivated clip is left out");
        assert_eq!((bass[0].start, bass[0].length), (0.0, 8.0));
        assert_eq!(bass[0].name, "bass riff");
        let ClipContent::Midi { notes } = &bass[0].content else {
            panic!("not midi")
        };
        let mut n: Vec<_> = notes.iter().map(|n| (n.start, n.length, n.pitch)).collect();
        n.sort_by(|a, b| a.0.total_cmp(&b.0));
        // The loop plays twice; the long note stops at the loop's end; the disabled one is out.
        assert_eq!(
            n,
            [
                (0.0, 1.0, 36),
                (2.0, 2.0, 36),
                (4.0, 1.0, 36),
                (6.0, 2.0, 36)
            ]
        );
        assert!(notes.iter().any(|n| (n.velocity - 1.0).abs() < 1e-6));
        assert!(notes
            .iter()
            .any(|n| (n.velocity - 100.0 / 127.0).abs() < 1e-4));
        // The second clip starts one beat into its content: the note before that is out.
        assert_eq!((bass[1].start, bass[1].length), (8.0, 4.0));
        let ClipContent::Midi { notes } = &bass[1].content else {
            panic!("not midi")
        };
        assert_eq!(notes.len(), 1);
        assert_eq!((notes[0].start, notes[0].pitch), (0.0, 60));
        assert!((notes[0].velocity - 0.5).abs() < 1e-6);
        assert_eq!(im.notes, 5);
        assert_eq!(im.clips, 7);
        assert!(close(im.length_beats, 24.0));
    }

    #[test]
    fn audio_clips_offsets_fades_loops_and_seconds() {
        let im = import(&Project::default(), &gz(SONG), &opts()).unwrap();
        let p = run(&im);
        let audio = |c: &studio_core::Clip| match &c.content {
            ClipContent::Audio {
                source,
                offset_seconds,
                gain_db,
                fade_in_beats,
                fade_out_beats,
                ..
            } => (
                source.clone(),
                *offset_seconds,
                *gain_db,
                *fade_in_beats,
                *fade_out_beats,
            ),
            _ => panic!("not audio"),
        };
        let kick = clips_of(&p, "Kick");
        assert_eq!(kick.len(), 4);
        // Warped: one beat into the sample is 1.875 s / 4 beats.
        let (src, off, _, fi, fo) = audio(kick[0]);
        assert_eq!(
            src,
            "/Users/someone/Music/Song Project/Samples/Imported/kick loop.wav"
        );
        assert_eq!((kick[0].start, kick[0].length), (0.0, 3.0));
        assert!(close(off, 0.46875));
        assert!(close(fi, 0.5) && close(fo, 0.25));
        // A looped clip becomes its passes: from two beats in, then the loop from its start.
        let spans: Vec<_> = kick[1..]
            .iter()
            .map(|c| (c.start, c.length, audio(c).1))
            .collect();
        assert_eq!(
            spans,
            [(16.0, 2.0, 1.0), (18.0, 4.0, 0.0), (22.0, 2.0, 0.0)]
        );
        // Unwarped: its start is in seconds, its fade too (0.5 s at 128 BPM).
        let vocal = clips_of(&p, "Vocal");
        let (src, off, gain, fi, fo) = audio(vocal[0]);
        assert_eq!(src, "/nowhere/vocals/lead take 3.wav");
        assert_eq!(vocal[0].name, "lead take 3");
        assert!(close(off, 2.0));
        assert!((gain + 6.0).abs() < 0.01);
        assert_eq!(fi, 0.0);
        assert!(close(fo, 0.5 * 128.0 / 60.0));
        assert_eq!(im.audio_files.len(), 2);
    }

    #[test]
    fn warnings_name_what_is_left_out() {
        let im = import(&Project::default(), &gz(SONG), &opts()).unwrap();
        let all = im.warnings.join("\n");
        for want in [
            "Serum (VST3)",
            "Pro-Q 3 (AU)",
            "Eq8",
            "Compressor2",
            "Reverb",
            "Limiter",
            "1 session (clip launcher) clip(s)",
            "1 deactivated clip(s)",
            "1 audio clip(s) are warped to another tempo",
            "1 audio clip(s) are transposed",
            "1 automation lane(s)",
            "lead take 3.wav",
        ] {
            assert!(all.contains(want), "no warning about {want:?} in\n{all}");
        }
        assert_eq!(im.plugins, ["Serum (VST3)", "Pro-Q 3 (AU)"]);
    }

    #[test]
    fn relative_samples_resolve_against_the_set_folder() {
        let dir = std::env::temp_dir().join(format!("studio-als-{}", std::process::id()));
        let samples = dir.join("Samples/Imported");
        std::fs::create_dir_all(&samples).unwrap();
        std::fs::write(samples.join("kick loop.wav"), b"RIFF").unwrap();
        let file = dir.join("My Song.als");
        std::fs::write(&file, gz(SONG)).unwrap();
        let (p, im) = open(&file).unwrap();
        assert_eq!(p.name, "My Song");
        assert_eq!(im.name.as_deref(), Some("My Song"));
        let kick = clips_of(&p, "Kick");
        let ClipContent::Audio { source, .. } = &kick[0].content else {
            panic!("not audio")
        };
        assert_eq!(Path::new(source), samples.join("kick loop.wav"));
        assert!(!im.warnings.iter().any(|w| w.contains("kick loop.wav")));
        // MIDI tracks get the default instrument when opened.
        assert!(track(&p, "Bass").instrument.is_some());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn live9_sequencer_and_path_elements() {
        let opts = ImportOptions {
            base_dir: Some(PathBuf::from("/music/set")),
            ..opts()
        };
        // Plain XML reads too.
        let im = import(&Project::default(), LIVE9.as_bytes(), &opts).unwrap();
        let p = run(&im);
        assert_eq!(p.tempo_bpm, 100.0);
        assert_eq!(p.time_signature, (4, 4));
        let keys = track(&p, "Keys");
        assert_eq!(keys.color, "#f7f47c");
        let c = clips_of(&p, "Keys");
        assert_eq!(
            (c[0].start, c[0].length, c[0].name.as_str()),
            (4.0, 2.0, "chords")
        );
        let ClipContent::Midi { notes } = &c[0].content else {
            panic!("not midi")
        };
        assert_eq!((notes[0].pitch, notes[0].length), (64, 2.0));
        let l = clips_of(&p, "Loop");
        let ClipContent::Audio {
            source,
            offset_seconds,
            ..
        } = &l[0].content
        else {
            panic!("not audio")
        };
        assert_eq!(
            Path::new(source),
            Path::new("/music/set/Samples/Recorded/drum loop.aif")
        );
        assert!(close(*offset_seconds, 0.5));
    }

    #[test]
    fn imports_at_a_position_into_a_project_with_tracks() {
        let mut base = Project::default();
        apply(
            &mut base,
            &Command::AddTrack {
                name: "Mine".into(),
                kind: TrackKind::Audio,
                color: None,
                index: None,
            },
        )
        .unwrap();
        let o = ImportOptions { at: 32.0, ..opts() };
        let im = import(&base, &gz(SONG), &o).unwrap();
        let mut p = base.clone();
        for c in &im.commands {
            apply(&mut p, c).unwrap();
        }
        // Not the whole project: the tempo and markers stay.
        assert_eq!(p.tempo_bpm, base.tempo_bpm);
        assert!(p.markers.is_empty());
        assert_eq!(clips_of(&p, "Bass")[0].start, 32.0);
        assert_eq!(p.tracks.len(), 6);
    }

    #[test]
    fn bad_input_is_an_error() {
        let p = Project::default();
        assert!(import(&p, b"", &opts()).is_err());
        assert!(import(&p, b"\x1f\x8b\x08garbage", &opts()).is_err());
        assert!(import(&p, &gz("<Project/>"), &opts()).is_err());
        assert!(import(&p, &gz("<Ableton><LiveSet>"), &opts()).is_err());
        assert!(import(&p, &gz("<Ableton/>"), &opts()).is_err());
    }

    #[test]
    fn time_signature_encoding() {
        assert_eq!(time_signature(201.0), Some((4, 4)));
        assert_eq!(time_signature(303.0), Some((7, 8)));
        assert_eq!(time_signature(98.0), Some((99, 1)));
    }
}
