//! DAWproject (`.dawproject`), the open interchange format of Bitwig and PreSonus (also read by
//! Cubase and others): a zip holding `project.xml` (tracks, mixer, devices, arrangement),
//! `metadata.xml` (title, artist, ...) and the audio files and plugin states it refers to.
//!
//! Export writes the whole project: the track tree (groups nest their tracks, returns are
//! effect channels), each channel's devices, fader, pan, mute, solo and sends, the master,
//! MIDI and audio clips (audio with its offset as a warp and its fades), tempo, tempo changes,
//! time signature, markers, and automation lanes (track volume and pan, master volume, device
//! parameters) as `Points` on the parameters they move. Built-in devices are `BuiltinDevice`s with the device id
//! `nervess:<kind>`, their parameters listed for other hosts and their full settings in a JSON
//! state file, so nervess-studio reads them back exactly. CLAP and VST3 plugins are `ClapPlugin`
//! / `Vst3Plugin` with their saved state (`.clap-preset`, `.vstpreset`).
//!
//! Import never touches the project: like the MIDI import it returns the [`Command`]s that add
//! the file's contents, built against a scratch copy so their ids line up when the caller runs
//! them as one `Session::execute_batch` (one undo step). The embedded audio files are written
//! to [`ImportOptions::audio_dir`]. Nested clip timelines (Bitwig's clips of audio events),
//! clips in seconds, loops and warps are flattened onto the arrangement; automation of faders,
//! pans and device parameters becomes lanes (holds as steps); what the model cannot
//! hold (per-note expression, mute automation, time-stretching) is reported in
//! [`Import::warnings`].

use crate::{io_err, Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use studio_core::{
    apply, AutomationLane, AutomationPoint, AutomationTarget, Beats, ClipContent, Command,
    CurveShape, Device, Id, NoteSpec, Project, Track, TrackKind,
};
use studio_device::{DeviceRole, ParamInfo, Unit};
use studio_host::state::{self as plugin_state, CONTROLLER_STATE_KEY, STATE_KEY};

/// The file extension.
pub const EXTENSION: &str = "dawproject";
/// The format version written.
pub const FORMAT_VERSION: &str = "1.0";
/// Device id prefix of nervess-studio's own devices: `nervess:synth.fm4`.
pub const BUILTIN_PREFIX: &str = "nervess:";
const VENDOR: &str = "nervess-studio";

// ---------------------------------------------------------------------------------------------
// Export
// ---------------------------------------------------------------------------------------------

/// What an export wrote.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Export {
    pub tracks: usize,
    pub clips: usize,
    pub notes: usize,
    /// Audio files embedded in the archive.
    pub audio_files: usize,
    /// Audio sources that could not be read (their clips refer to a file the archive lacks).
    pub missing: Vec<String>,
    /// What the format cannot hold, e.g. an audio clip's gain.
    pub warnings: Vec<String>,
}

/// Small XML writer: elements with attributes, properly escaped.
struct Xml {
    out: String,
    depth: usize,
}

fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\'' => o.push_str("&apos;"),
            c if (c as u32) < 0x20 && !matches!(c, '\t' | '\n' | '\r') => {}
            c => o.push(c),
        }
    }
    o
}

/// A number as XML wants it: shortest round-trip form, never `NaN`/`inf`.
fn num(v: f64) -> String {
    if v.is_finite() {
        format!("{v:?}")
    } else {
        "0.0".into()
    }
}

impl Xml {
    fn new() -> Self {
        Self {
            out: String::from("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n"),
            depth: 0,
        }
    }

    fn open_tag(&mut self, name: &str, attrs: &[(&str, String)], close: bool) {
        for _ in 0..self.depth {
            self.out.push_str("  ");
        }
        self.out.push('<');
        self.out.push_str(name);
        for (k, v) in attrs {
            let _ = write!(self.out, " {k}=\"{}\"", esc(v));
        }
        self.out.push_str(if close { "/>\n" } else { ">\n" });
    }

    fn open(&mut self, name: &str, attrs: &[(&str, String)]) {
        self.open_tag(name, attrs, false);
        self.depth += 1;
    }

    fn empty(&mut self, name: &str, attrs: &[(&str, String)]) {
        self.open_tag(name, attrs, true);
    }

    fn text(&mut self, name: &str, text: &str) {
        for _ in 0..self.depth {
            self.out.push_str("  ");
        }
        let _ = writeln!(self.out, "<{name}>{}</{name}>", esc(text));
    }

    fn close(&mut self, name: &str) {
        self.depth -= 1;
        for _ in 0..self.depth {
            self.out.push_str("  ");
        }
        let _ = writeln!(self.out, "</{name}>");
    }
}

fn db_to_linear(db: f32) -> f64 {
    if db <= -144.0 {
        0.0
    } else {
        10f64.powf(db as f64 / 20.0)
    }
}

fn linear_to_db(v: f64) -> f32 {
    if v <= 0.0 {
        -144.0
    } else {
        (20.0 * v.log10()).clamp(-144.0, 24.0) as f32
    }
}

fn track_xml_id(id: Id) -> String {
    format!("track{id}")
}

fn channel_xml_id(id: Id) -> String {
    format!("channel{id}")
}

const MASTER_TRACK: &str = "master";
const MASTER_CHANNEL: &str = "master-channel";

struct Exporter<'a> {
    project: &'a Project,
    base_dir: Option<&'a Path>,
    xml: Xml,
    /// Files to put in the archive: (path inside it, bytes).
    files: Vec<(String, Vec<u8>)>,
    /// Audio source → its path in the archive and (channels, sample rate, seconds).
    audio: HashMap<String, Option<(String, u16, u32, f64)>>,
    report: Export,
    next_id: u64,
}

impl<'a> Exporter<'a> {
    fn fresh_id(&mut self, prefix: &str) -> String {
        self.next_id += 1;
        format!("{prefix}{}", self.next_id)
    }

    fn real_param(&mut self, element: &str, name: &str, unit: &str, value: f64, range: (f64, f64)) {
        let id = self.fresh_id("p");
        self.real_param_id(id, element, name, unit, value, range);
    }

    /// A parameter automation can point at, under a known id.
    fn real_param_id(
        &mut self,
        id: String,
        element: &str,
        name: &str,
        unit: &str,
        value: f64,
        range: (f64, f64),
    ) {
        self.xml.empty(
            element,
            &[
                ("id", id),
                ("name", name.into()),
                ("unit", unit.into()),
                ("min", num(range.0)),
                ("max", num(range.1)),
                ("value", num(value)),
            ],
        );
    }

    fn bool_param(&mut self, element: &str, name: &str, value: bool) {
        let id = self.fresh_id("p");
        self.xml.empty(
            element,
            &[
                ("id", id),
                ("name", name.into()),
                ("value", value.to_string()),
            ],
        );
    }

    fn tracks(&mut self) {
        let top: Vec<&Track> = self
            .project
            .tracks
            .iter()
            .filter(|t| t.group.is_none_or(|g| self.project.track(g).is_none()))
            .collect();
        for t in top {
            self.track(t, 0);
        }
        // The master.
        self.xml.open(
            "Track",
            &[
                ("id", MASTER_TRACK.into()),
                ("name", "Master".into()),
                ("contentType", "audio notes".into()),
                ("loaded", "true".into()),
            ],
        );
        self.xml.open(
            "Channel",
            &[
                ("id", MASTER_CHANNEL.into()),
                ("role", "master".into()),
                ("audioChannels", "2".into()),
                ("solo", "false".into()),
            ],
        );
        let master = &self.project.master;
        self.devices(None, &master.effects);
        self.bool_param("Mute", "Mute", false);
        self.real_param_id(
            "master-pan".into(),
            "Pan",
            "Pan",
            "normalized",
            (master.pan as f64 + 1.0) / 2.0,
            (0.0, 1.0),
        );
        self.real_param_id(
            "master-volume".into(),
            "Volume",
            "Volume",
            "linear",
            db_to_linear(master.volume_db),
            (0.0, 2.0),
        );
        self.xml.close("Channel");
        self.xml.close("Track");
    }

    fn track(&mut self, t: &Track, depth: usize) {
        self.report.tracks += 1;
        let content = match t.kind {
            TrackKind::Instrument => "notes",
            TrackKind::Audio | TrackKind::Return => "audio",
            TrackKind::Group => "tracks",
        };
        let mut attrs = vec![
            ("id", track_xml_id(t.id)),
            ("name", t.name.clone()),
            ("contentType", content.to_string()),
            ("loaded", "true".to_string()),
        ];
        if !t.color.is_empty() {
            attrs.push(("color", t.color.clone()));
        }
        self.xml.open("Track", &attrs);
        let role = match t.kind {
            TrackKind::Return => "effect",
            TrackKind::Group => "submix",
            _ => "regular",
        };
        let destination = t
            .group
            .filter(|g| self.project.track(*g).is_some())
            .map_or(MASTER_CHANNEL.to_string(), channel_xml_id);
        self.xml.open(
            "Channel",
            &[
                ("id", channel_xml_id(t.id)),
                ("role", role.into()),
                ("audioChannels", "2".into()),
                ("destination", destination),
                ("solo", t.solo.to_string()),
            ],
        );
        let mut devices: Vec<Device> = t.instrument.iter().cloned().collect();
        devices.extend(t.bus.effects.iter().cloned());
        self.devices(Some(t), &devices);
        self.bool_param("Mute", "Mute", t.mute);
        self.real_param_id(
            format!("pan-{}", t.id),
            "Pan",
            "Pan",
            "normalized",
            (t.bus.pan as f64 + 1.0) / 2.0,
            (0.0, 1.0),
        );
        self.real_param_id(
            format!("volume-{}", t.id),
            "Volume",
            "Volume",
            "linear",
            db_to_linear(t.bus.volume_db),
            (0.0, 2.0),
        );
        if !t.sends.is_empty() {
            self.xml.open("Sends", &[]);
            for s in &t.sends {
                if self.project.track(s.target).is_none() {
                    continue;
                }
                let id = self.fresh_id("send");
                self.xml.open(
                    "Send",
                    &[
                        ("id", id),
                        ("destination", channel_xml_id(s.target)),
                        ("type", if s.pre_fader { "pre" } else { "post" }.into()),
                    ],
                );
                self.real_param(
                    "Volume",
                    "Send",
                    "linear",
                    db_to_linear(s.level_db),
                    (0.0, 2.0),
                );
                self.xml.close("Send");
            }
            self.xml.close("Sends");
        }
        self.xml.close("Channel");
        if t.kind == TrackKind::Group && depth < 64 {
            let children: Vec<&Track> = self
                .project
                .tracks
                .iter()
                .filter(|c| c.group == Some(t.id) && c.id != t.id)
                .collect();
            for c in children {
                self.track(c, depth + 1);
            }
        }
        self.xml.close("Track");
    }

    fn devices(&mut self, track: Option<&Track>, devices: &[Device]) {
        if devices.is_empty() {
            return;
        }
        self.xml.open("Devices", &[]);
        for d in devices {
            let is_instrument = track
                .and_then(|t| t.instrument.as_ref())
                .is_some_and(|i| i.id == d.id);
            self.device(d, is_instrument);
        }
        self.xml.close("Devices");
    }

    fn device(&mut self, d: &Device, is_instrument: bool) {
        let role = if is_instrument {
            "instrument"
        } else {
            "audioFX"
        };
        let id = format!("device{}", d.id);
        if let Some((format, plugin_id)) = d.kind.split_once(':') {
            let (element, ext) = match format {
                "clap" => ("ClapPlugin", "clap-preset"),
                "vst3" => ("Vst3Plugin", "vstpreset"),
                _ => ("Device", "bin"),
            };
            self.xml.open(
                element,
                &[
                    ("id", id),
                    ("name", d.name.clone()),
                    ("deviceID", plugin_id.into()),
                    ("deviceName", d.name.clone()),
                    ("deviceRole", role.into()),
                    ("loaded", "true".into()),
                ],
            );
            self.xml.open("Parameters", &[]);
            // Automated parameters are listed too, so the lanes can point at them.
            let mut params = d.params.clone();
            for l in &self.project.automation {
                if let AutomationTarget::DeviceParam { device, param } = &l.target {
                    if *device == d.id && !params.contains_key(param) {
                        params.insert(param.clone(), l.points.first().map_or(0.0, |p| p.value));
                    }
                }
            }
            for (k, v) in &params {
                let pid = plugin_param_xml_id(d.id, k);
                let mut attrs = vec![
                    ("id", pid),
                    ("name", k.clone()),
                    ("unit", "linear".to_string()),
                    ("value", num(*v as f64)),
                ];
                if let Ok(n) = k.parse::<i64>() {
                    attrs.push(("parameterID", n.to_string()));
                }
                self.xml.empty("RealParameter", &attrs);
            }
            self.xml.close("Parameters");
            self.bool_param("Enabled", "On/Off", !d.bypass);
            let state = d.data.get(STATE_KEY).and_then(|s| plugin_state::decode(s));
            if let Some(state) = state {
                let bytes = if format == "vst3" {
                    let controller = d
                        .data
                        .get(CONTROLLER_STATE_KEY)
                        .and_then(|s| plugin_state::decode(s));
                    vstpreset::write(plugin_id, &state, controller.as_deref())
                } else {
                    state
                };
                let path = format!("plugins/{}.{ext}", d.id);
                self.files.push((path.clone(), bytes));
                self.xml.empty("State", &[("path", path)]);
            }
            self.xml.close(element);
            return;
        }

        let info = studio_engine::device_info(&d.kind);
        let generic = generic_element(&d.kind);
        let element = generic.map_or("BuiltinDevice", |g| g.element);
        self.xml.open(
            element,
            &[
                ("id", id),
                ("name", d.name.clone()),
                ("deviceID", format!("{BUILTIN_PREFIX}{}", d.kind)),
                (
                    "deviceName",
                    info.map_or(d.kind.clone(), |i| i.name.to_string()),
                ),
                ("deviceVendor", VENDOR.into()),
                ("deviceRole", role.into()),
                ("loaded", "true".into()),
            ],
        );
        let value = |p: &ParamInfo| d.params.get(p.id).copied().unwrap_or(p.default);
        if let Some(info) = info {
            self.xml.open("Parameters", &[]);
            for (i, p) in info.params.iter().enumerate() {
                let pid = builtin_param_xml_id(d.id, i);
                let common = vec![
                    ("id", pid),
                    ("name", p.name.to_string()),
                    ("parameterID", i.to_string()),
                ];
                match p.unit {
                    Unit::Toggle => {
                        let mut a = common;
                        a.push(("value", (value(p) >= 0.5).to_string()));
                        self.xml.empty("BoolParameter", &a);
                    }
                    Unit::Choice if !p.choices.is_empty() => {
                        let mut a = common;
                        a.push(("count", p.choices.len().to_string()));
                        a.push((
                            "labels",
                            p.choices
                                .iter()
                                .map(|c| c.replace(' ', "_"))
                                .collect::<Vec<_>>()
                                .join(" "),
                        ));
                        a.push(("value", (value(p).round() as i64).to_string()));
                        self.xml.empty("EnumParameter", &a);
                    }
                    _ => {
                        let mut a = common;
                        a.push(("unit", unit_name(p.unit).into()));
                        a.push(("min", num(p.min as f64)));
                        a.push(("max", num(p.max as f64)));
                        a.push(("value", num(value(p) as f64)));
                        self.xml.empty("RealParameter", &a);
                    }
                }
            }
            self.xml.close("Parameters");
        }
        self.bool_param("Enabled", "On/Off", !d.bypass);
        let state = DeviceState {
            kind: d.kind.clone(),
            params: d.params.clone(),
            data: d.data.clone(),
        };
        let path = format!("plugins/{}.nervess.json", d.id);
        self.files.push((
            path.clone(),
            serde_json::to_vec_pretty(&state).unwrap_or_default(),
        ));
        self.xml.empty("State", &[("path", path)]);
        // The format's own fields, for hosts that map them onto their own devices.
        if let (Some(g), Some(info)) = (generic, info) {
            for (field, param, unit) in g.fields {
                if let Some(p) = info.params.iter().find(|p| p.id == *param) {
                    let v = value(p) as f64;
                    match unit {
                        FieldUnit::Bool => self.bool_param(field, field, v >= 0.5),
                        FieldUnit::Db => self.real_param(
                            field,
                            field,
                            "decibel",
                            v,
                            (p.min as f64, p.max as f64),
                        ),
                        FieldUnit::Linear => {
                            self.real_param(field, field, "linear", v, (p.min as f64, p.max as f64))
                        }
                        FieldUnit::MsAsSeconds => self.real_param(
                            field,
                            field,
                            "seconds",
                            v / 1000.0,
                            (p.min as f64 / 1000.0, p.max as f64 / 1000.0),
                        ),
                    }
                }
            }
        }
        self.xml.close(element);
    }

    /// Reads (once) an audio source and adds it to the archive.
    fn audio_file(&mut self, source: &str) -> Option<(String, u16, u32, f64)> {
        if let Some(found) = self.audio.get(source) {
            return found.clone();
        }
        let path = Path::new(source);
        let full = match (path.is_absolute(), self.base_dir) {
            (false, Some(dir)) => dir.join(path),
            _ => path.to_path_buf(),
        };
        let found = std::fs::read(&full).ok().map(|bytes| {
            let (rate, channels, seconds) = match crate::samples::probe(&bytes) {
                Ok((rate, channels, _, seconds)) => (rate, channels, seconds),
                Err(_) => (48_000, 2, 0.0),
            };
            let stem = path
                .file_name()
                .map_or("audio".into(), |n| n.to_string_lossy().into_owned());
            let mut name = format!("audio/{stem}");
            let mut n = 2;
            while self.files.iter().any(|(p, _)| *p == name) {
                name = format!("audio/{n}-{stem}");
                n += 1;
            }
            self.files.push((name.clone(), bytes));
            self.report.audio_files += 1;
            (name, channels, rate, seconds)
        });
        if found.is_none() {
            self.report.missing.push(source.to_string());
        }
        self.audio.insert(source.to_string(), found.clone());
        found
    }

    /// The automation lanes of a track's mixer and devices (`None`: the master's).
    fn lanes_of(&self, track: Option<&Track>) -> Vec<&'a AutomationLane> {
        let p = self.project;
        let devices: Vec<Id> = match track {
            Some(t) => t
                .instrument
                .iter()
                .chain(&t.bus.effects)
                .map(|d| d.id)
                .collect(),
            None => p.master.effects.iter().map(|d| d.id).collect(),
        };
        p.automation
            .iter()
            .filter(|l| match &l.target {
                AutomationTarget::TrackVolume { track: id }
                | AutomationTarget::TrackPan { track: id } => track.is_some_and(|t| t.id == *id),
                AutomationTarget::MasterVolume => track.is_none(),
                // Send lanes are not exported (DAWproject sends are not written yet).
                AutomationTarget::SendLevel { .. } => false,
                AutomationTarget::DeviceParam { device, .. } => devices.contains(device),
            })
            .filter(|l| !l.points.is_empty())
            .collect()
    }

    /// One automation lane as `Points` on the parameter it moves.
    fn points(&mut self, lane: &AutomationLane) {
        let p = self.project;
        let (target, unit, convert): (String, &str, Box<dyn Fn(f32) -> f64>) = match &lane.target {
            AutomationTarget::TrackVolume { track } => {
                (format!("volume-{track}"), "linear", Box::new(db_to_linear))
            }
            AutomationTarget::TrackPan { track } => (
                format!("pan-{track}"),
                "normalized",
                Box::new(|v| (v as f64 + 1.0) / 2.0),
            ),
            AutomationTarget::MasterVolume => {
                ("master-volume".into(), "linear", Box::new(db_to_linear))
            }
            AutomationTarget::SendLevel { .. } => return,
            AutomationTarget::DeviceParam { device, param } => {
                let Some(d) = p.device(*device) else { return };
                if d.kind.contains(':') {
                    (
                        plugin_param_xml_id(d.id, param),
                        "linear",
                        Box::new(|v| v as f64),
                    )
                } else {
                    let found = studio_engine::device_info(&d.kind).and_then(|i| {
                        i.params
                            .iter()
                            .position(|q| q.id == param)
                            .map(|n| (n, unit_name(i.params[n].unit)))
                    });
                    let Some((n, unit)) = found else {
                        self.report.warnings.push(format!(
                            "automation of {:?} parameter {param:?}: no such parameter, left out",
                            d.name
                        ));
                        return;
                    };
                    (builtin_param_xml_id(d.id, n), unit, Box::new(|v| v as f64))
                }
            }
        };
        if lane.points.iter().any(|q| q.curve != 0.0) {
            self.report
                .warnings
                .push("automation curves are written as straight lines".into());
        }
        if !lane.enabled {
            self.report.warnings.push(
                "a disabled automation lane is written as an enabled one (the format has no switch)"
                    .into(),
            );
        }
        self.xml.open(
            "Points",
            &[
                ("id", format!("automation{}", lane.id)),
                ("unit", unit.into()),
            ],
        );
        self.xml.empty("Target", &[("parameter", target)]);
        for q in &lane.points {
            self.xml.empty(
                "RealPoint",
                &[
                    ("time", num(q.beat)),
                    ("value", num(convert(q.value))),
                    ("interpolation", "linear".into()),
                ],
            );
        }
        self.xml.close("Points");
    }

    fn arrangement(&mut self) {
        let p = self.project;
        self.xml
            .open("Arrangement", &[("id", "arrangement".into())]);
        self.xml.open(
            "Lanes",
            &[
                ("id", "arrangement-lanes".into()),
                ("timeUnit", "beats".into()),
            ],
        );
        for t in &p.tracks {
            let clips: Vec<_> = p.clips.iter().filter(|c| c.track == t.id).collect();
            let autos = self.lanes_of(Some(t));
            if clips.is_empty() && autos.is_empty() {
                continue;
            }
            let lanes = self.fresh_id("lanes");
            self.xml
                .open("Lanes", &[("id", lanes), ("track", track_xml_id(t.id))]);
            let id = self.fresh_id("clips");
            self.xml.open("Clips", &[("id", id)]);
            let mut clips = clips;
            clips.sort_by(|a, b| a.start.total_cmp(&b.start));
            for c in clips {
                self.report.clips += 1;
                match &c.content {
                    ClipContent::Midi { notes } => {
                        self.xml.open(
                            "Clip",
                            &[
                                ("time", num(c.start)),
                                ("duration", num(c.length)),
                                ("playStart", "0.0".into()),
                                ("name", c.name.clone()),
                            ],
                        );
                        let id = self.fresh_id("notes");
                        self.xml.open("Notes", &[("id", id)]);
                        let mut notes: Vec<_> =
                            notes.iter().filter(|n| n.start < c.length).collect();
                        notes.sort_by(|a, b| {
                            a.start.total_cmp(&b.start).then(a.pitch.cmp(&b.pitch))
                        });
                        for n in notes {
                            self.report.notes += 1;
                            self.xml.empty(
                                "Note",
                                &[
                                    ("time", num(n.start)),
                                    ("duration", num(n.length.min(c.length - n.start))),
                                    ("channel", "0".into()),
                                    ("key", n.pitch.to_string()),
                                    ("vel", num(n.velocity as f64)),
                                    ("rel", num(n.velocity as f64)),
                                ],
                            );
                        }
                        self.xml.close("Notes");
                        self.xml.close("Clip");
                    }
                    ClipContent::Audio {
                        source,
                        offset_seconds,
                        gain_db,
                        fade_in_beats,
                        fade_out_beats,
                        props,
                        warp,
                    } => {
                        if warp.pitch_semitones() != 0.0 {
                            self.report.warnings.push(format!(
                                "clip {:?}: DAWproject has no clip pitch, {:+} semitones not written",
                                c.name,
                                warp.pitch_semitones()
                            ));
                        }
                        if !props.is_default() {
                            self.report.warnings.push(format!(
                                "clip {:?}: its fade curves, reverse, normalize and gain envelope are not written (DAWproject has no place for them)",
                                c.name
                            ));
                        }
                        if *gain_db != 0.0 {
                            self.report.warnings.push(format!(
                                "clip {:?}: DAWproject has no clip gain, {gain_db} dB not written",
                                c.name
                            ));
                        }
                        let file = self.audio_file(source);
                        let embedded = file.is_some();
                        let (path, channels, rate, seconds) =
                            file.unwrap_or_else(|| (source.clone(), 2, 48_000, 0.0));
                        self.xml.open(
                            "Clip",
                            &[
                                ("time", num(c.start)),
                                ("duration", num(c.length)),
                                ("playStart", "0.0".into()),
                                ("fadeTimeUnit", "beats".into()),
                                ("fadeInTime", num(*fade_in_beats)),
                                ("fadeOutTime", num(*fade_out_beats)),
                                ("name", c.name.clone()),
                            ],
                        );
                        let id = self.fresh_id("warps");
                        self.xml.open(
                            "Warps",
                            &[
                                ("id", id),
                                ("timeUnit", "beats".into()),
                                ("contentTimeUnit", "seconds".into()),
                            ],
                        );
                        let id = self.fresh_id("audio");
                        self.xml.open(
                            "Audio",
                            &[
                                ("id", id),
                                ("algorithm", "raw".into()),
                                ("channels", channels.to_string()),
                                ("sampleRate", rate.to_string()),
                                ("duration", num(seconds)),
                            ],
                        );
                        let mut attrs = vec![("path", path)];
                        if !embedded {
                            attrs.push(("external", "true".into()));
                        }
                        self.xml.empty("File", &attrs);
                        self.xml.close("Audio");
                        for (time, content) in warp_points(p, c, *offset_seconds, warp) {
                            self.xml.empty(
                                "Warp",
                                &[("time", num(time)), ("contentTime", num(content))],
                            );
                        }
                        self.xml.close("Warps");
                        self.xml.close("Clip");
                    }
                }
            }
            self.xml.close("Clips");
            for l in autos {
                self.points(l);
            }
            self.xml.close("Lanes");
        }
        let lanes = self.lanes_of(None);
        if !lanes.is_empty() {
            let id = self.fresh_id("lanes");
            self.xml
                .open("Lanes", &[("id", id), ("track", MASTER_TRACK.into())]);
            for l in lanes {
                self.points(l);
            }
            self.xml.close("Lanes");
        }
        self.xml.close("Lanes");
        if !p.markers.is_empty() {
            self.xml.open("Markers", &[("id", "markers".into())]);
            for m in &p.markers {
                let mut attrs = vec![("time", num(m.beat)), ("name", m.name.clone())];
                if !m.color.is_empty() {
                    attrs.push(("color", m.color.clone()));
                }
                self.xml.empty("Marker", &attrs);
            }
            self.xml.close("Markers");
        }
        if !p.tempo_changes.is_empty() {
            self.xml.open(
                "TempoAutomation",
                &[("id", "tempo-automation".into()), ("unit", "bpm".into())],
            );
            self.xml.empty("Target", &[("parameter", "tempo".into())]);
            let mut point = |time: f64, bpm: f64| {
                self.xml.empty(
                    "RealPoint",
                    &[
                        ("time", num(time)),
                        ("value", num(bpm)),
                        ("interpolation", "hold".into()),
                    ],
                );
            };
            point(0.0, p.tempo_bpm);
            for c in &p.tempo_changes {
                point(c.beat, c.bpm);
            }
            self.xml.close("TempoAutomation");
        }
        if !p.meter_changes.is_empty() {
            self.xml.open(
                "TimeSignatureAutomation",
                &[("id", "time-signature-automation".into())],
            );
            self.xml
                .empty("Target", &[("parameter", "time-signature".into())]);
            let (n, d) = p.time_signature;
            let mut point = |time: f64, n: u8, d: u8| {
                self.xml.empty(
                    "TimeSignaturePoint",
                    &[
                        ("time", num(time)),
                        ("numerator", n.to_string()),
                        ("denominator", d.to_string()),
                    ],
                );
            };
            point(0.0, n, d);
            for c in &p.meter_changes {
                point(c.beat, c.numerator, c.denominator);
            }
            self.xml.close("TimeSignatureAutomation");
        }
        self.xml.close("Arrangement");
    }
}

fn builtin_param_xml_id(device: Id, index: usize) -> String {
    format!("device{device}-p{index}")
}

fn plugin_param_xml_id(device: Id, param: &str) -> String {
    let safe: String = param
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    format!("device{device}-param-{safe}")
}

fn unit_name(u: Unit) -> &'static str {
    match u {
        Unit::Normal => "normalized",
        Unit::Hz => "hertz",
        Unit::Db => "decibel",
        Unit::Seconds => "seconds",
        Unit::Semitones => "semitones",
        Unit::Bpm => "bpm",
        _ => "linear",
    }
}

/// A built-in device's settings, as the state file of its `BuiltinDevice`.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct DeviceState {
    kind: String,
    #[serde(default)]
    params: BTreeMap<String, f32>,
    #[serde(default)]
    data: BTreeMap<String, String>,
}

#[derive(Clone, Copy)]
enum FieldUnit {
    Bool,
    Db,
    Linear,
    MsAsSeconds,
}

/// One of the format's generic device types and how its fields map onto a nervess device.
struct Generic {
    element: &'static str,
    kind: &'static str,
    fields: &'static [(&'static str, &'static str, FieldUnit)],
}

const GENERICS: &[Generic] = &[
    Generic {
        element: "Compressor",
        kind: "fx.compressor",
        fields: &[
            ("Threshold", "threshold", FieldUnit::Db),
            ("Ratio", "ratio", FieldUnit::Linear),
            ("Attack", "attack", FieldUnit::MsAsSeconds),
            ("Release", "release", FieldUnit::MsAsSeconds),
            ("OutputGain", "makeup", FieldUnit::Db),
            ("AutoMakeup", "auto_makeup", FieldUnit::Bool),
        ],
    },
    Generic {
        element: "NoiseGate",
        kind: "fx.gate",
        fields: &[
            ("Threshold", "threshold", FieldUnit::Db),
            ("Range", "range", FieldUnit::Db),
            ("Attack", "attack", FieldUnit::MsAsSeconds),
            ("Release", "release", FieldUnit::MsAsSeconds),
        ],
    },
    Generic {
        element: "Limiter",
        kind: "fx.limiter",
        fields: &[
            ("InputGain", "input", FieldUnit::Db),
            ("Threshold", "ceiling", FieldUnit::Db),
            ("Release", "release", FieldUnit::MsAsSeconds),
        ],
    },
];

fn generic_element(kind: &str) -> Option<&'static Generic> {
    GENERICS.iter().find(|g| g.kind == kind)
}

/// An audio clip's warp points (clip beats, seconds into the sample): its start and end, and
/// for a clip that follows the tempo each warp marker in between. DAWproject's warps are
/// piecewise linear like the clip's warp map, so these are exactly how it plays.
fn warp_points(
    p: &Project,
    c: &studio_core::Clip,
    offset_seconds: f64,
    warp: &studio_core::Warp,
) -> Vec<(f64, f64)> {
    if !warp.enabled {
        let real = p.beats_to_seconds(c.start + c.length) - p.beats_to_seconds(c.start);
        return vec![(0.0, offset_seconds), (c.length, offset_seconds + real)];
    }
    let map = warp.map(offset_seconds, p.tempo_bpm);
    let mut points = vec![(0.0, map.seconds_at(0.0))];
    points.extend(
        warp.markers
            .iter()
            .filter(|m| m.beat > 1e-9 && m.beat < c.length - 1e-9)
            .map(|m| (m.beat, m.sample_seconds)),
    );
    points.push((c.length, map.seconds_at(c.length)));
    points
}

/// Writes `project` as a DAWproject archive. Audio sources relative to the project resolve
/// against `base_dir` (the project's folder).
pub fn export(project: &Project, base_dir: Option<&Path>) -> Result<(Vec<u8>, Export)> {
    let mut ex = Exporter {
        project,
        base_dir,
        xml: Xml::new(),
        files: Vec::new(),
        audio: HashMap::new(),
        report: Export::default(),
        next_id: 0,
    };
    ex.xml
        .open("Project", &[("version", FORMAT_VERSION.into())]);
    ex.xml.empty(
        "Application",
        &[
            ("name", VENDOR.into()),
            ("version", env!("CARGO_PKG_VERSION").into()),
        ],
    );
    ex.xml.open("Transport", &[]);
    ex.xml.empty(
        "Tempo",
        &[
            ("id", "tempo".into()),
            ("name", "Tempo".into()),
            ("unit", "bpm".into()),
            ("min", "20.0".into()),
            ("max", "999.0".into()),
            ("value", num(project.tempo_bpm)),
        ],
    );
    let (n, d) = project.time_signature;
    ex.xml.empty(
        "TimeSignature",
        &[
            ("id", "time-signature".into()),
            ("numerator", n.to_string()),
            ("denominator", d.to_string()),
        ],
    );
    ex.xml.close("Transport");
    ex.xml.open("Structure", &[]);
    ex.tracks();
    ex.xml.close("Structure");
    ex.arrangement();
    ex.xml.empty("Scenes", &[]);
    ex.xml.close("Project");
    let project_xml = std::mem::take(&mut ex.xml.out);

    let mut meta = Xml::new();
    meta.open("MetaData", &[]);
    meta.text("Title", &project.name);
    let info = &project.info;
    if !info.artist.is_empty() {
        meta.text("Artist", &info.artist);
    }
    if !info.genre.is_empty() {
        meta.text("Genre", &info.genre);
    }
    if info.notes.is_empty() {
        meta.text("Comment", &format!("Made with {VENDOR}"));
    } else {
        meta.text("Comment", &info.notes);
    }
    meta.close("MetaData");

    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let deflated = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    let stored =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let zerr = |e: zip::result::ZipError| Error::Invalid {
        path: "dawproject".into(),
        reason: e.to_string(),
    };
    let ioerr = |e: std::io::Error| Error::Invalid {
        path: "dawproject".into(),
        reason: e.to_string(),
    };
    zip.start_file("project.xml", deflated).map_err(zerr)?;
    zip.write_all(project_xml.as_bytes()).map_err(ioerr)?;
    zip.start_file("metadata.xml", deflated).map_err(zerr)?;
    zip.write_all(meta.out.as_bytes()).map_err(ioerr)?;
    for (path, bytes) in &ex.files {
        let opts = if path.starts_with("audio/") {
            stored
        } else {
            deflated
        };
        zip.start_file(path.as_str(), opts).map_err(zerr)?;
        zip.write_all(bytes).map_err(ioerr)?;
    }
    let bytes = zip.finish().map_err(zerr)?.into_inner();
    Ok((bytes, ex.report))
}

/// [`export`] to a file (written atomically). Relative audio sources resolve against
/// `base_dir`.
pub fn export_file(project: &Project, base_dir: Option<&Path>, path: &Path) -> Result<Export> {
    let (bytes, report) = export(project, base_dir)?;
    crate::write_atomic(path, &bytes)?;
    Ok(report)
}

// ---------------------------------------------------------------------------------------------
// Import
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct ImportOptions {
    /// Where the archive's audio files are written (a folder of their own; created if needed).
    pub audio_dir: PathBuf,
    /// Where external file references (`external="true"`, relative paths) resolve: the folder
    /// of the `.dawproject` file.
    pub base_dir: Option<PathBuf>,
    /// Where the clips start, in beats.
    pub at: Beats,
    /// Take the file's name, tempo, tempo changes, time signature, markers and master channel
    /// (default: when the project is empty and importing at beat 0).
    pub whole_project: Option<bool>,
}

/// What an import will do: the commands, and a summary for the caller to report.
#[derive(Debug, Clone, Serialize)]
pub struct Import {
    pub commands: Vec<Command>,
    /// The project's title from `metadata.xml`.
    pub name: Option<String>,
    pub application: Option<String>,
    pub tempo_bpm: Option<f64>,
    pub tracks: usize,
    pub clips: usize,
    pub notes: usize,
    /// Audio files written to the audio folder.
    pub audio_files: Vec<PathBuf>,
    /// Plugins the file uses (`clap:<id>`, `vst3:<id>`), whether or not they are installed.
    pub plugins: Vec<String>,
    /// What could not be brought over, one line each.
    pub warnings: Vec<String>,
    pub length_beats: Beats,
    /// Automation lanes brought in.
    pub automation: usize,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum TimeUnit {
    Beats,
    Seconds,
}

fn time_unit(s: Option<&str>) -> Option<TimeUnit> {
    match s? {
        "beats" => Some(TimeUnit::Beats),
        "seconds" => Some(TimeUnit::Seconds),
        _ => None,
    }
}

/// How a timeline's local time maps to arrangement beats.
#[derive(Clone, Copy, Debug)]
struct Map {
    unit: TimeUnit,
    /// Arrangement position (in `unit`: beats, or seconds from the start) of local time 0.
    offset: f64,
}

impl Map {
    fn to_abs(self, tm: &Project, t: f64) -> f64 {
        match self.unit {
            TimeUnit::Beats => self.offset + t,
            TimeUnit::Seconds => tm.seconds_to_beats(self.offset + t),
        }
    }

    fn to_local(self, tm: &Project, beats: f64) -> f64 {
        match self.unit {
            TimeUnit::Beats => beats - self.offset,
            TimeUnit::Seconds => tm.beats_to_seconds(beats) - self.offset,
        }
    }

    /// The map of a timeline in `unit` whose local `local` sits at arrangement beat `abs`.
    fn anchored(tm: &Project, unit: TimeUnit, abs: f64, local: f64) -> Map {
        let at = match unit {
            TimeUnit::Beats => abs,
            TimeUnit::Seconds => tm.beats_to_seconds(abs),
        };
        Map {
            unit,
            offset: at - local,
        }
    }
}

#[derive(Clone)]
struct Ctx {
    map: Map,
    /// The arrangement window (beats) this content plays in.
    lo: f64,
    hi: f64,
    track: Option<String>,
    fade_in: f64,
    fade_out: f64,
    /// The MIDI clip being filled (index into `midi`).
    midi: Option<usize>,
    name: Option<String>,
}

struct MidiOut {
    track: String,
    start: f64,
    end: f64,
    name: Option<String>,
    notes: Vec<NoteSpec>,
}

struct AudioOut {
    track: String,
    start: f64,
    end: f64,
    name: Option<String>,
    source: String,
    offset_seconds: f64,
    fade_in: f64,
    fade_out: f64,
    /// A stretched clip's warp points as (beats from the clip's start, seconds into the
    /// sample), rising in both; empty when it plays at its own speed.
    warp: Vec<(f64, f64)>,
}

struct TrackIn {
    xml_id: String,
    channel_id: Option<String>,
    name: String,
    color: Option<String>,
    kind: TrackKind,
    parent: Option<String>,
    destination: Option<String>,
    node: roxmltree::NodeId,
}

fn attr_f64(n: roxmltree::Node, name: &str) -> Option<f64> {
    n.attribute(name)
        .and_then(|v| v.trim().parse::<f64>().ok())
        .filter(|v| v.is_finite())
}

fn attr_bool(n: roxmltree::Node, name: &str) -> Option<bool> {
    n.attribute(name)
        .map(|v| v.trim() == "true" || v.trim() == "1")
}

fn child<'a, 'i>(n: roxmltree::Node<'a, 'i>, name: &str) -> Option<roxmltree::Node<'a, 'i>> {
    n.children().find(|c| c.has_tag_name(name))
}

fn children<'a, 'i>(
    n: roxmltree::Node<'a, 'i>,
    name: &'static str,
) -> impl Iterator<Item = roxmltree::Node<'a, 'i>> {
    n.children().filter(move |c| c.has_tag_name(name))
}

/// A parameter element's value converted to `want` ("linear" gain, "decibel", "pan" -1..1).
fn volume_db(p: roxmltree::Node) -> Option<f32> {
    let v = attr_f64(p, "value")?;
    Some(match p.attribute("unit") {
        Some("decibel") => (v as f32).clamp(-144.0, 24.0),
        Some("normalized") => {
            // A fader position: assume the range is linear gain.
            let max = attr_f64(p, "max").unwrap_or(1.0);
            linear_to_db(v * max.max(1.0))
        }
        _ => linear_to_db(v),
    })
}

fn pan_value(p: roxmltree::Node) -> Option<f32> {
    let v = attr_f64(p, "value")?;
    let min = attr_f64(p, "min");
    let max = attr_f64(p, "max");
    let pan = match (p.attribute("unit"), min, max) {
        (_, Some(lo), Some(hi)) if hi > lo => (v - lo) / (hi - lo) * 2.0 - 1.0,
        (Some("normalized"), _, _) => v * 2.0 - 1.0,
        (Some("percent"), _, _) => v / 100.0,
        _ => v,
    };
    Some(pan.clamp(-1.0, 1.0) as f32)
}

fn invalid(reason: impl Into<String>) -> Error {
    Error::Invalid {
        path: "dawproject".into(),
        reason: reason.into(),
    }
}

/// The files of a DAWproject archive, by path.
struct Archive {
    files: HashMap<String, Vec<u8>>,
}

impl Archive {
    fn read(bytes: &[u8]) -> Result<Self> {
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes))
            .map_err(|e| invalid(format!("not a zip archive: {e}")))?;
        let mut files = HashMap::new();
        for i in 0..zip.len() {
            let mut f = zip.by_index(i).map_err(|e| invalid(e.to_string()))?;
            if f.is_dir() {
                continue;
            }
            let name = f
                .name()
                .map_err(|e| invalid(e.to_string()))?
                .replace('\\', "/");
            let mut buf = Vec::with_capacity(f.size().min(1 << 30) as usize);
            f.read_to_end(&mut buf)
                .map_err(|e| invalid(format!("{name}: {e}")))?;
            files.insert(name, buf);
        }
        Ok(Self { files })
    }

    fn get(&self, path: &str) -> Option<&[u8]> {
        let path = path.trim_start_matches("./").replace('\\', "/");
        self.files.get(&path).map(|v| v.as_slice())
    }
}

/// How a parameter's values in the file become an automation target's.
#[derive(Clone, Copy, Debug)]
enum Conv {
    /// A fader: dB in the model.
    Gain,
    /// -1..1 in the model.
    Pan,
    /// A device parameter: times `scale`, within its range.
    Value { scale: f64, lo: f32, hi: f32 },
}

/// A parameter automation can point at: what it moves, how, and the parameter's own unit and
/// range in the file.
#[derive(Clone, Debug)]
struct TargetIn {
    target: AutomationTarget,
    conv: Conv,
    unit: Option<String>,
    min: Option<f64>,
    max: Option<f64>,
}

type Targets = HashMap<String, TargetIn>;

fn register(targets: &mut Targets, el: roxmltree::Node, target: AutomationTarget, conv: Conv) {
    if let Some(id) = el.attribute("id") {
        targets.insert(
            id.to_string(),
            TargetIn {
                target,
                conv,
                unit: el.attribute("unit").map(str::to_string),
                min: attr_f64(el, "min"),
                max: attr_f64(el, "max"),
            },
        );
    }
}

/// A value of the file (in `unit`, the points' or the parameter's) in the model's units.
fn convert_value(t: &TargetIn, unit: Option<&str>, v: f64) -> f32 {
    let unit = unit.or(t.unit.as_deref());
    match t.conv {
        Conv::Gain => match unit {
            Some("decibel") => (v as f32).clamp(-144.0, 24.0),
            _ => linear_to_db(v),
        },
        Conv::Pan => {
            let pan = match (unit, t.min, t.max) {
                (Some("percent"), _, _) => v / 100.0,
                (Some("linear"), Some(lo), _) if lo < 0.0 => v,
                (_, Some(lo), Some(hi)) if hi > lo => (v - lo) / (hi - lo) * 2.0 - 1.0,
                _ => v * 2.0 - 1.0,
            };
            pan.clamp(-1.0, 1.0) as f32
        }
        Conv::Value { scale, lo, hi } => ((v * scale) as f32).clamp(lo, hi),
    }
}

struct Importer<'a> {
    archive: &'a Archive,
    opts: &'a ImportOptions,
    /// The file's tempo map, for clips in seconds.
    tm: Project,
    midi: Vec<MidiOut>,
    audio: Vec<AudioOut>,
    markers: Vec<(f64, String, Option<String>)>,
    warnings: Vec<String>,
    expression_notes: usize,
    automation_lanes: usize,
    stretched: usize,
    loops: usize,
    /// Audio files already extracted: archive path → file written.
    extracted: HashMap<String, PathBuf>,
    targets: &'a Targets,
    /// Automation by target: (beat, value, holds until the next point).
    lanes: Vec<(AutomationTarget, Vec<(f64, f32, bool)>)>,
}

impl Importer<'_> {
    fn warn(&mut self, w: String) {
        if !self.warnings.contains(&w) {
            self.warnings.push(w);
        }
    }

    /// Walks a timeline element and everything in it.
    fn timeline(&mut self, node: roxmltree::Node, ctx: &Ctx, depth: usize) {
        if depth > 32 {
            return;
        }
        let mut ctx = ctx.clone();
        if let Some(t) = node.attribute("track") {
            ctx.track = Some(t.to_string());
        }
        if let Some(unit) = time_unit(node.attribute("timeUnit")) {
            if unit != ctx.map.unit {
                // Same origin, other unit.
                let origin = ctx.map.to_abs(&self.tm, 0.0);
                ctx.map = Map::anchored(&self.tm, unit, origin, 0.0);
            }
        }
        match node.tag_name().name() {
            "Lanes" | "Clips" => {
                for c in node.children().filter(|c| c.is_element()) {
                    self.timeline(c, &ctx, depth + 1);
                }
            }
            "Clip" => self.clip(node, &ctx, depth),
            "Notes" => self.notes(node, &ctx),
            "Audio" => self.audio(node, &ctx, None),
            "Warps" => self.warps(node, &ctx),
            "Markers" | "markers" => {
                for m in children(node, "Marker") {
                    if let Some(t) = attr_f64(m, "time") {
                        let beat = ctx.map.to_abs(&self.tm, t);
                        self.markers.push((
                            beat,
                            m.attribute("name").unwrap_or("Marker").to_string(),
                            m.attribute("color").map(str::to_string),
                        ));
                    }
                }
            }
            "Points" => self.points(node, &ctx),
            "ClipSlot" | "Video" => {}
            _ => {}
        }
    }

    /// An automation lane: kept when it moves a parameter the model can automate.
    fn points(&mut self, node: roxmltree::Node, ctx: &Ctx) {
        let target = child(node, "Target")
            .and_then(|t| t.attribute("parameter"))
            .and_then(|id| self.targets.get(id))
            .cloned();
        let Some(target) = target else {
            self.automation_lanes += 1;
            return;
        };
        let unit = node.attribute("unit");
        let mut points = Vec::new();
        for pt in node.children().filter(|c| c.is_element()) {
            let Some(t) = attr_f64(pt, "time") else {
                continue;
            };
            let v = match pt.attribute("value").map(str::trim) {
                Some("true") => 1.0,
                Some("false") => 0.0,
                Some(v) => match v.parse::<f64>() {
                    Ok(v) if v.is_finite() => v,
                    _ => continue,
                },
                None => continue,
            };
            let beat = ctx.map.to_abs(&self.tm, t);
            if beat < ctx.lo - 1e-9 || beat > ctx.hi + 1e-9 {
                continue;
            }
            let hold = pt.attribute("interpolation") == Some("hold")
                || matches!(
                    pt.tag_name().name(),
                    "BoolPoint" | "EnumPoint" | "IntegerPoint"
                );
            points.push((beat, convert_value(&target, unit, v), hold));
        }
        if points.is_empty() {
            return;
        }
        match self.lanes.iter_mut().find(|(t, _)| *t == target.target) {
            Some((_, pts)) => pts.extend(points),
            None => self.lanes.push((target.target, points)),
        }
    }

    fn clip(&mut self, node: roxmltree::Node, ctx: &Ctx, depth: usize) {
        if attr_bool(node, "enable") == Some(false) {
            return;
        }
        let Some(time) = attr_f64(node, "time") else {
            return;
        };
        let start = ctx.map.to_abs(&self.tm, time);
        let content_unit = time_unit(node.attribute("contentTimeUnit")).unwrap_or(ctx.map.unit);
        let play_start = attr_f64(node, "playStart").unwrap_or(0.0);
        let end = match attr_f64(node, "duration") {
            Some(d) => ctx.map.to_abs(&self.tm, time + d.max(0.0)),
            None => ctx.hi,
        };
        let lo = start.max(ctx.lo);
        let hi = end.min(ctx.hi);
        if hi <= lo + 1e-9 {
            return;
        }
        let fade_unit = time_unit(node.attribute("fadeTimeUnit")).unwrap_or(ctx.map.unit);
        let fade = |v: Option<f64>| -> f64 {
            let v = v.unwrap_or(0.0).max(0.0);
            match fade_unit {
                TimeUnit::Beats => v,
                TimeUnit::Seconds => {
                    let s = self.tm.beats_to_seconds(start);
                    self.tm.seconds_to_beats(s + v) - start
                }
            }
        };
        let mut inner = ctx.clone();
        inner.lo = lo;
        inner.hi = hi;
        let fi = fade(attr_f64(node, "fadeInTime"));
        let fo = fade(attr_f64(node, "fadeOutTime"));
        if fi > 0.0 {
            inner.fade_in = fi;
        }
        if fo > 0.0 {
            inner.fade_out = fo;
        }
        if let Some(n) = node.attribute("name").filter(|n| !n.is_empty()) {
            inner.name = Some(n.to_string());
        }
        if inner.midi.is_none() {
            if let Some(track) = &ctx.track {
                // An arrangement clip: one nervess MIDI clip for whatever notes it holds.
                self.midi.push(MidiOut {
                    track: track.clone(),
                    start: lo,
                    end: hi,
                    name: inner.name.clone(),
                    notes: Vec::new(),
                });
                inner.midi = Some(self.midi.len() - 1);
            }
        }
        // Loops: the content from playStart to loopEnd, then loopStart..loopEnd again and
        // again until the clip ends.
        let loop_range = match (attr_f64(node, "loopStart"), attr_f64(node, "loopEnd")) {
            (Some(a), Some(b)) if b > a => Some((a, b)),
            _ => None,
        };
        let mut passes = vec![Map::anchored(&self.tm, content_unit, start, play_start)];
        if let Some((ls, le)) = loop_range {
            let first_end = passes[0].to_abs(&self.tm, le);
            if first_end < hi - 1e-9 {
                self.loops += 1;
                let mut at = first_end;
                let mut guard = 0;
                while at < hi - 1e-9 && guard < 4096 {
                    let m = Map::anchored(&self.tm, content_unit, at, ls);
                    let next = m.to_abs(&self.tm, le);
                    passes.push(m);
                    if next <= at + 1e-9 {
                        break;
                    }
                    at = next;
                    guard += 1;
                }
            }
        }
        let n_passes = passes.len();
        for (i, map) in passes.into_iter().enumerate() {
            let mut c = inner.clone();
            c.map = map;
            if let Some((ls, le)) = loop_range.filter(|_| n_passes > 1) {
                // Each pass plays only its stretch of the content.
                let from = if i == 0 { play_start } else { ls };
                c.lo = map.to_abs(&self.tm, from).max(lo);
                c.hi = map.to_abs(&self.tm, le).min(hi);
            }
            if c.hi <= c.lo + 1e-9 {
                continue;
            }
            for content in node.children().filter(|c| c.is_element()) {
                self.timeline(content, &c, depth + 1);
            }
            // An alias clip plays a timeline defined elsewhere.
            if let Some(target) = node.attribute("reference").and_then(|r| {
                node.document()
                    .descendants()
                    .find(|n| n.is_element() && n.attribute("id") == Some(r))
            }) {
                self.timeline(target, &c, depth + 1);
            }
        }
    }

    fn notes(&mut self, node: roxmltree::Node, ctx: &Ctx) {
        let Some(track) = ctx.track.clone() else {
            return;
        };
        let idx = match ctx.midi {
            Some(i) => i,
            None => {
                // Notes right on a track lane: one clip around them.
                self.midi.push(MidiOut {
                    track,
                    start: f64::INFINITY,
                    end: f64::NEG_INFINITY,
                    name: ctx.name.clone(),
                    notes: Vec::new(),
                });
                self.midi.len() - 1
            }
        };
        let bounded = ctx.midi.is_some();
        for n in children(node, "Note") {
            let (Some(t), Some(d), Some(key)) = (
                attr_f64(n, "time"),
                attr_f64(n, "duration"),
                n.attribute("key")
                    .and_then(|k| k.trim().parse::<i64>().ok()),
            ) else {
                continue;
            };
            if !(0..=127).contains(&key) {
                continue;
            }
            if n.children().any(|c| c.is_element()) {
                self.expression_notes += 1;
            }
            let a = ctx.map.to_abs(&self.tm, t);
            let mut b = ctx.map.to_abs(&self.tm, t + d.max(0.0));
            if bounded {
                if a < ctx.lo - 1e-9 || a >= ctx.hi - 1e-9 {
                    continue;
                }
                b = b.min(ctx.hi);
            }
            let vel = attr_f64(n, "vel").unwrap_or(0.8).clamp(0.0, 1.0) as f32;
            let out = &mut self.midi[idx];
            if !bounded {
                out.start = out.start.min(a);
                out.end = out.end.max(b);
            }
            out.notes.push(NoteSpec {
                pitch: key as u8,
                start: a, // absolute for now; made clip-relative at the end
                length: (b - a).max(1.0 / 256.0),
                velocity: vel.max(1.0 / 127.0),
            });
        }
    }

    /// Extracts (once) an audio file and gives the path an audio clip plays.
    fn audio_source(&mut self, file: roxmltree::Node) -> Option<String> {
        let path = file.attribute("path")?;
        if attr_bool(file, "external") == Some(true) || self.archive.get(path).is_none() {
            let p = Path::new(path);
            let full = match (&self.opts.base_dir, p.is_absolute()) {
                (Some(dir), false) => dir.join(p),
                _ => p.to_path_buf(),
            };
            if !full.exists() {
                self.warn(format!(
                    "audio file {path:?} is not in the archive or on disk"
                ));
            }
            return Some(full.to_string_lossy().into_owned());
        }
        if let Some(done) = self.extracted.get(path) {
            return Some(done.to_string_lossy().into_owned());
        }
        let bytes = self.archive.get(path)?;
        let name = Path::new(path)
            .file_name()
            .map_or("audio.wav".into(), |n| n.to_string_lossy().into_owned());
        let mut dest = self.opts.audio_dir.join(&name);
        let mut n = 2;
        while self.extracted.values().any(|p| *p == dest) {
            dest = self.opts.audio_dir.join(format!("{n}-{name}"));
            n += 1;
        }
        if let Err(e) = crate::write_atomic(&dest, bytes) {
            self.warn(format!("could not write {}: {e}", dest.display()));
            return None;
        }
        self.extracted.insert(path.to_string(), dest.clone());
        Some(dest.to_string_lossy().into_owned())
    }

    /// An audio file in a timeline: `warp` gives (time, content seconds) pairs when it is
    /// warped (times in the map's unit).
    fn audio(&mut self, node: roxmltree::Node, ctx: &Ctx, warp: Option<&[(f64, f64)]>) {
        let Some(track) = ctx.track.clone() else {
            return;
        };
        let Some(file) = child(node, "File") else {
            return;
        };
        let Some(source) = self.audio_source(file) else {
            return;
        };
        let duration = attr_f64(node, "duration").unwrap_or(f64::INFINITY);
        let tm = &self.tm;
        // Where the file starts and ends on the arrangement, and its position at `lo`.
        let (file_lo, file_hi, offset) = match warp {
            Some(w) => {
                let local = ctx.map.to_local(tm, ctx.lo);
                let content = interpolate(w, local);
                let lo_t = inverse(w, 0.0);
                let hi_t = if duration.is_finite() {
                    inverse(w, duration)
                } else {
                    f64::INFINITY
                };
                let to_abs = |t: f64| {
                    if t.is_finite() {
                        ctx.map.to_abs(tm, t)
                    } else {
                        t
                    }
                };
                (to_abs(lo_t), to_abs(hi_t), content)
            }
            None => {
                let file_map = Map::anchored(tm, TimeUnit::Seconds, ctx.map.to_abs(tm, 0.0), 0.0);
                let hi = if duration.is_finite() {
                    file_map.to_abs(tm, duration)
                } else {
                    f64::INFINITY
                };
                (ctx.map.to_abs(tm, 0.0), hi, file_map.to_local(tm, ctx.lo))
            }
        };
        let lo = ctx.lo.max(file_lo);
        let hi = ctx.hi.min(file_hi);
        if hi <= lo + 1e-9 || !hi.is_finite() || hi.is_nan() {
            return;
        }
        let offset = offset + (tm.beats_to_seconds(lo) - tm.beats_to_seconds(ctx.lo));
        let mut warp_points = Vec::new();
        if let Some(w) = warp {
            // Rate of the content against real time over the clip: 1 means unstretched.
            let a = ctx.map.to_local(tm, lo);
            let b = ctx.map.to_local(tm, hi);
            let real = tm.beats_to_seconds(hi) - tm.beats_to_seconds(lo);
            let content = interpolate(w, b) - interpolate(w, a);
            // Stretched overall, or somewhere inside: a point off the line real time draws
            // (a clip can be slower in one part and faster in another, the same on average).
            let start = interpolate(w, a);
            let bent = w.iter().any(|&(t, c)| {
                let beat = ctx.map.to_abs(tm, t);
                beat > lo + 1e-6
                    && beat < hi - 1e-6
                    && (c - start - (tm.beats_to_seconds(beat) - tm.beats_to_seconds(lo))).abs()
                        > 1e-3
            });
            if real > 0.0 && (((content / real) - 1.0).abs() > 0.01 || bent) {
                self.stretched += 1;
                // The clip follows the tempo through the file's warp points: the clip's
                // start and end, and each point in between, as warp markers.
                let mut pts = vec![(0.0, interpolate(w, a))];
                for &(t, c) in w {
                    let beat = ctx.map.to_abs(tm, t) - lo;
                    if beat > 1e-6 && beat < hi - lo - 1e-6 {
                        pts.push((beat, c));
                    }
                }
                pts.push((hi - lo, interpolate(w, b)));
                for (beat, c) in pts {
                    let rises = warp_points
                        .last()
                        .is_none_or(|&(b0, c0): &(f64, f64)| beat > b0 + 1e-6 && c > c0 + 1e-6);
                    if c >= 0.0 && c.is_finite() && rises {
                        warp_points.push((beat, c));
                    }
                }
            }
        }
        self.audio.push(AudioOut {
            track,
            start: lo,
            end: hi,
            name: ctx.name.clone(),
            source,
            offset_seconds: offset.max(0.0),
            fade_in: ctx.fade_in,
            fade_out: ctx.fade_out,
            warp: warp_points,
        });
    }

    fn warps(&mut self, node: roxmltree::Node, ctx: &Ctx) {
        let content_unit =
            time_unit(node.attribute("contentTimeUnit")).unwrap_or(TimeUnit::Seconds);
        let mut points: Vec<(f64, f64)> = children(node, "Warp")
            .filter_map(|w| Some((attr_f64(w, "time")?, attr_f64(w, "contentTime")?)))
            .collect();
        points.sort_by(|a, b| a.0.total_cmp(&b.0));
        for c in node
            .children()
            .filter(|c| c.is_element() && !c.has_tag_name("Warp"))
        {
            if c.has_tag_name("Audio") {
                if content_unit == TimeUnit::Seconds && points.len() >= 2 {
                    self.audio(c, ctx, Some(&points));
                } else {
                    self.audio(c, ctx, None);
                }
            } else {
                self.timeline(c, ctx, 1);
            }
        }
    }
}

/// Piecewise-linear through the warp points, extended linearly past the ends.
fn interpolate(w: &[(f64, f64)], t: f64) -> f64 {
    let i = w.partition_point(|p| p.0 <= t).clamp(1, w.len() - 1);
    let (a, b) = (w[i - 1], w[i]);
    if (b.0 - a.0).abs() < 1e-12 {
        return a.1;
    }
    a.1 + (t - a.0) * (b.1 - a.1) / (b.0 - a.0)
}

/// The time at which the content reaches `c` (content must rise).
fn inverse(w: &[(f64, f64)], c: f64) -> f64 {
    let flipped: Vec<(f64, f64)> = w.iter().map(|&(t, c)| (c, t)).collect();
    interpolate(&flipped, c)
}

/// Reads a DAWproject archive into commands that add it to `project`.
pub fn import(project: &Project, bytes: &[u8], opts: &ImportOptions) -> Result<Import> {
    let archive = Archive::read(bytes)?;
    let xml = archive
        .get("project.xml")
        .ok_or_else(|| invalid("no project.xml in the archive"))?;
    let text = std::str::from_utf8(xml).map_err(|_| invalid("project.xml is not UTF-8"))?;
    let doc = roxmltree::Document::parse_with_options(
        text,
        roxmltree::ParsingOptions {
            allow_dtd: true,
            ..Default::default()
        },
    )
    .map_err(|e| invalid(format!("project.xml: {e}")))?;
    let root = doc.root_element();
    if !root.has_tag_name("Project") {
        return Err(invalid("project.xml has no <Project>"));
    }
    // metadata.xml: Title, Artist, Genre, Comment, ... as simple text elements.
    let meta: HashMap<String, String> = archive
        .get("metadata.xml")
        .and_then(|m| std::str::from_utf8(m).ok().map(str::to_string))
        .and_then(|m| {
            let d = roxmltree::Document::parse(&m).ok()?;
            Some(
                d.root_element()
                    .children()
                    .filter(|c| c.is_element())
                    .filter_map(|c| {
                        let t = c.text()?.trim().to_string();
                        (!t.is_empty()).then(|| (c.tag_name().name().to_string(), t))
                    })
                    .collect(),
            )
        })
        .unwrap_or_default();
    let title = meta.get("Title").cloned();
    let application = child(root, "Application").map(|a| {
        format!(
            "{} {}",
            a.attribute("name").unwrap_or("?"),
            a.attribute("version").unwrap_or("")
        )
        .trim()
        .to_string()
    });

    let whole = opts
        .whole_project
        .unwrap_or(opts.at == 0.0 && project.tracks.is_empty() && project.clips.is_empty());

    // The file's tempo map (for clips in seconds), whether or not it becomes the project's.
    let mut tm = Project {
        tempo_bpm: project.tempo_bpm,
        tempo_changes: project.tempo_changes.clone(),
        ..Project::default()
    };
    let mut file_tempo = None;
    let mut time_sig = None;
    if let Some(tr) = child(root, "Transport") {
        if let Some(t) = child(tr, "Tempo").and_then(|t| attr_f64(t, "value")) {
            if (10.0..=1000.0).contains(&t) {
                file_tempo = Some(t);
            }
        }
        if let Some(ts) = child(tr, "TimeSignature") {
            let n = ts.attribute("numerator").and_then(|v| v.parse::<u8>().ok());
            let d = ts
                .attribute("denominator")
                .and_then(|v| v.parse::<u8>().ok());
            if let (Some(n), Some(d)) = (n, d) {
                if n > 0 && d > 0 {
                    time_sig = Some((n, d));
                }
            }
        }
    }
    let arrangement = child(root, "Arrangement");
    let mut tempo_points: Vec<(f64, f64)> = Vec::new();
    if let Some(ta) = arrangement.and_then(|a| child(a, "TempoAutomation")) {
        let unit = time_unit(ta.attribute("timeUnit")).unwrap_or(TimeUnit::Beats);
        for p in children(ta, "RealPoint") {
            if let (Some(t), Some(v)) = (attr_f64(p, "time"), attr_f64(p, "value")) {
                if (10.0..=1000.0).contains(&v) {
                    tempo_points.push((t, v));
                }
            }
        }
        tempo_points.sort_by(|a, b| a.0.total_cmp(&b.0));
        if unit == TimeUnit::Seconds {
            // Turn seconds into beats walking the points themselves.
            let mut beats = Vec::new();
            let (mut at_s, mut at_b, mut bpm) = (0.0, 0.0, file_tempo.unwrap_or(120.0));
            for (s, v) in &tempo_points {
                at_b += (s - at_s) * bpm / 60.0;
                at_s = *s;
                bpm = *v;
                beats.push((at_b, *v));
            }
            tempo_points = beats;
        }
    }
    if let Some(t) = file_tempo {
        tm.tempo_bpm = t;
        tm.tempo_changes.clear();
    }
    if let Some(&(t0, v0)) = tempo_points.first() {
        if t0 <= 1e-9 {
            tm.tempo_bpm = v0;
            file_tempo = Some(v0);
        }
        tm.tempo_changes = tempo_points
            .iter()
            .filter(|(t, _)| *t > 1e-9)
            .map(|&(beat, bpm)| studio_core::TempoChange { beat, bpm })
            .collect();
        tm.tempo_changes.dedup_by(|b, a| a.bpm == b.bpm);
    }

    let mut scratch = project.clone();
    let mut commands = Vec::new();
    let mut run = |scratch: &mut Project, cmd: Command| -> Result<Vec<Id>> {
        let out = apply(scratch, &cmd).map_err(|e| invalid(e.to_string()))?;
        commands.push(cmd);
        Ok(out.created)
    };
    let mut warnings: Vec<String> = Vec::new();
    let mut plugins: Vec<String> = Vec::new();
    let mut targets: Targets = HashMap::new();

    if whole {
        if let Some(name) = &title {
            run(&mut scratch, Command::SetProjectName { name: name.clone() })?;
        }
        if file_tempo.is_some() {
            run(&mut scratch, Command::SetTempo { bpm: tm.tempo_bpm })?;
            for c in &tm.tempo_changes {
                run(
                    &mut scratch,
                    Command::AddTempoChange {
                        beat: c.beat + opts.at,
                        bpm: c.bpm,
                    },
                )?;
            }
        }
        // Meter changes: the arrangement's time signature points (in beats), the first at the
        // start being the project's own.
        let mut meters: Vec<(f64, u8, u8)> = arrangement
            .and_then(|a| child(a, "TimeSignatureAutomation"))
            .map(|ta| {
                children(ta, "TimeSignaturePoint")
                    .filter_map(|pt| {
                        let t = attr_f64(pt, "time")?;
                        let n = pt.attribute("numerator")?.trim().parse::<u8>().ok()?;
                        let d = pt.attribute("denominator")?.trim().parse::<u8>().ok()?;
                        (n > 0 && d > 0).then_some((t, n, d))
                    })
                    .collect()
            })
            .unwrap_or_default();
        meters.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut time_sig = time_sig;
        if let Some(&(_, n, d)) = meters.first().filter(|m| m.0 <= 1e-9) {
            time_sig = Some((n, d));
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
        let mut last = time_sig;
        for &(beat, numerator, denominator) in meters.iter().filter(|m| m.0 > 1e-9) {
            if last == Some((numerator, denominator)) {
                continue;
            }
            run(
                &mut scratch,
                Command::AddMeterChange {
                    beat: beat + opts.at,
                    numerator,
                    denominator,
                },
            )?;
            last = Some((numerator, denominator));
        }
        // The song's credits.
        let made_by_us = meta
            .get("Comment")
            .is_some_and(|c| c.starts_with("Made with "));
        let artist = meta.get("Artist").or(meta.get("OriginalArtist")).cloned();
        let genre = meta.get("Genre").cloned();
        let notes = meta.get("Comment").filter(|_| !made_by_us).cloned();
        if artist.is_some() || genre.is_some() || notes.is_some() {
            let field = |v: Option<String>| {
                v.map(|v| {
                    v.chars()
                        .take(studio_core::ProjectInfo::MAX_FIELD)
                        .collect()
                })
            };
            run(
                &mut scratch,
                Command::SetProjectInfo {
                    artist: field(artist),
                    genre: field(genre),
                    key: None,
                    notes: notes.map(|n| {
                        let mut n = n;
                        while n.len() > studio_core::ProjectInfo::MAX_NOTES {
                            n.pop();
                        }
                        n
                    }),
                    tags: None,
                },
            )?;
        }
    }

    // The track tree.
    let mut tracks: Vec<TrackIn> = Vec::new();
    let mut master: Option<roxmltree::NodeId> = None;
    fn walk(
        n: roxmltree::Node,
        parent: Option<&str>,
        tracks: &mut Vec<TrackIn>,
        master: &mut Option<roxmltree::NodeId>,
        depth: usize,
    ) {
        if depth > 64 {
            return;
        }
        for c in n.children().filter(|c| c.is_element()) {
            let is_track = c.has_tag_name("Track");
            // A lone channel (a bus without a lane) only at the top: inside a track, the
            // channel is that track's own.
            if !is_track && !(depth == 0 && c.has_tag_name("Channel")) {
                continue;
            }
            let channel = if is_track {
                child(c, "Channel")
            } else {
                Some(c)
            };
            let role = channel
                .and_then(|ch| ch.attribute("role"))
                .unwrap_or("regular");
            if role == "master" {
                *master = channel.map(|ch| ch.id());
                continue;
            }
            let content = c.attribute("contentType").unwrap_or("");
            let has_children = children(c, "Track").next().is_some();
            let kind = match role {
                "effect" => TrackKind::Return,
                "submix" | "vca" => TrackKind::Group,
                _ if has_children || content.split_whitespace().eq(["tracks"]) => TrackKind::Group,
                _ if content.split_whitespace().any(|w| w == "notes") => TrackKind::Instrument,
                _ if content.split_whitespace().any(|w| w == "audio") => TrackKind::Audio,
                _ => {
                    // Decide from the devices: an instrument means notes.
                    let instrument =
                        channel
                            .and_then(|ch| child(ch, "Devices"))
                            .is_some_and(|ds| {
                                ds.children()
                                    .any(|d| d.attribute("deviceRole") == Some("instrument"))
                            });
                    if instrument {
                        TrackKind::Instrument
                    } else {
                        TrackKind::Audio
                    }
                }
            };
            let xml_id = c
                .attribute("id")
                .map(str::to_string)
                .unwrap_or_else(|| format!("__track{}", tracks.len()));
            let name = c
                .attribute("name")
                .or_else(|| channel.and_then(|ch| ch.attribute("name")))
                .unwrap_or(match kind {
                    TrackKind::Instrument => "Instrument",
                    TrackKind::Audio => "Audio",
                    TrackKind::Return => "Return",
                    TrackKind::Group => "Group",
                })
                .to_string();
            tracks.push(TrackIn {
                xml_id: xml_id.clone(),
                channel_id: channel
                    .and_then(|ch| ch.attribute("id"))
                    .map(str::to_string),
                name,
                color: c.attribute("color").map(str::to_string),
                kind,
                parent: parent.map(str::to_string),
                destination: channel
                    .and_then(|ch| ch.attribute("destination"))
                    .map(str::to_string),
                node: c.id(),
            });
            if is_track {
                walk(c, Some(&xml_id), tracks, master, depth + 1);
            }
        }
    }
    if let Some(s) = child(root, "Structure") {
        walk(s, None, &mut tracks, &mut master, 0);
    }

    let mut ids: HashMap<String, Id> = HashMap::new(); // track or channel xml id → track
    for t in &tracks {
        let color = t
            .color
            .as_deref()
            .map(|c| c.trim().to_string())
            .filter(|c| c.starts_with('#') && (c.len() == 7 || c.len() == 9))
            .map(|c| c[..7].to_string());
        let id = run(
            &mut scratch,
            Command::AddTrack {
                name: t.name.clone(),
                kind: t.kind,
                color,
                index: None,
            },
        )?[0];
        ids.insert(t.xml_id.clone(), id);
        if let Some(ch) = &t.channel_id {
            ids.insert(ch.clone(), id);
        }
    }
    // Groups: nesting in the file, or a channel routed into a submix.
    for t in &tracks {
        let me = ids[&t.xml_id];
        let group = t
            .parent
            .as_ref()
            .and_then(|p| ids.get(p).copied())
            .or_else(|| t.destination.as_ref().and_then(|d| ids.get(d).copied()))
            .filter(|g| {
                scratch
                    .track(*g)
                    .is_some_and(|g| g.kind == TrackKind::Group)
            });
        if let Some(group) = group.filter(|g| *g != me) {
            if t.kind == TrackKind::Return {
                continue;
            }
            let cmd = Command::SetTrackGroup {
                track: me,
                group: Some(group),
            };
            // A group cannot go inside its own tracks: skip what the file gets wrong.
            if apply(&mut scratch.clone(), &cmd).is_ok() {
                run(&mut scratch, cmd)?;
            }
        }
    }

    // Mixer and devices.
    let state_of = |dev: roxmltree::Node| -> Option<&[u8]> {
        child(dev, "State")
            .and_then(|s| s.attribute("path"))
            .and_then(|p| archive.get(p))
    };
    let channel_setup = |scratch: &mut Project,
                         run: &mut dyn FnMut(&mut Project, Command) -> Result<Vec<Id>>,
                         track: Option<Id>,
                         ch: roxmltree::Node,
                         warnings: &mut Vec<String>,
                         plugins: &mut Vec<String>,
                         targets: &mut Targets|
     -> Result<()> {
        if let Some(v) = child(ch, "Volume") {
            let target = match track {
                Some(track) => AutomationTarget::TrackVolume { track },
                None => AutomationTarget::MasterVolume,
            };
            register(targets, v, target, Conv::Gain);
        }
        if let (Some(p), Some(track)) = (child(ch, "Pan"), track) {
            register(targets, p, AutomationTarget::TrackPan { track }, Conv::Pan);
        }
        if let Some(v) = child(ch, "Volume").and_then(volume_db) {
            match track {
                Some(track) => {
                    run(
                        scratch,
                        Command::SetTrackVolume {
                            track,
                            volume_db: v,
                        },
                    )?;
                }
                None => {
                    run(scratch, Command::SetMasterVolume { volume_db: v })?;
                }
            }
        }
        if let Some(track) = track {
            if let Some(pan) = child(ch, "Pan").and_then(pan_value) {
                if pan != 0.0 {
                    run(scratch, Command::SetTrackPan { track, pan })?;
                }
            }
            if child(ch, "Mute").and_then(|m| attr_bool(m, "value")) == Some(true) {
                run(scratch, Command::SetTrackMute { track, mute: true })?;
            }
            if attr_bool(ch, "solo") == Some(true) {
                run(scratch, Command::SetTrackSolo { track, solo: true })?;
            }
        }
        let Some(devices) = child(ch, "Devices") else {
            return Ok(());
        };
        for d in devices.children().filter(|d| d.is_element()) {
            let element = d.tag_name().name();
            let role = d.attribute("deviceRole").unwrap_or("audioFX");
            let device_id = d.attribute("deviceID").unwrap_or("").trim();
            let label = d
                .attribute("name")
                .or(d.attribute("deviceName"))
                .unwrap_or(element)
                .to_string();
            let mut params: BTreeMap<String, f32> = BTreeMap::new();
            let mut data: BTreeMap<String, String> = BTreeMap::new();
            let builtin_state = state_of(d)
                .filter(|_| device_id.starts_with(BUILTIN_PREFIX))
                .and_then(|s| serde_json::from_slice::<DeviceState>(s).ok());
            let kind: String = if let Some(st) = &builtin_state {
                params = st.params.clone();
                data = st.data.clone();
                st.kind.clone()
            } else if let Some(k) = device_id.strip_prefix(BUILTIN_PREFIX) {
                if let Some(info) = studio_engine::device_info(k) {
                    // Parameters by their index.
                    for p in d
                        .children()
                        .find(|c| c.has_tag_name("Parameters"))
                        .into_iter()
                        .flat_map(|ps| ps.children().filter(|c| c.is_element()))
                    {
                        let Some(i) = p
                            .attribute("parameterID")
                            .and_then(|i| i.parse::<usize>().ok())
                        else {
                            continue;
                        };
                        let Some(info_p) = info.params.get(i) else {
                            continue;
                        };
                        let v = match p.attribute("value") {
                            Some("true") => 1.0,
                            Some("false") => 0.0,
                            Some(v) => match v.trim().parse::<f32>() {
                                Ok(v) => v,
                                Err(_) => continue,
                            },
                            None => continue,
                        };
                        params.insert(info_p.id.into(), v.clamp(info_p.min, info_p.max));
                    }
                }
                k.to_string()
            } else {
                match element {
                    "ClapPlugin" | "Vst3Plugin" if !device_id.is_empty() => {
                        let format = if element == "ClapPlugin" {
                            "clap"
                        } else {
                            "vst3"
                        };
                        if let Some(state) = state_of(d) {
                            if format == "vst3" {
                                let (comp, cont) = vstpreset::read(state)
                                    .unwrap_or_else(|| (state.to_vec(), None));
                                data.insert(STATE_KEY.into(), plugin_state::encode(&comp));
                                if let Some(cont) = cont {
                                    data.insert(
                                        CONTROLLER_STATE_KEY.into(),
                                        plugin_state::encode(&cont),
                                    );
                                }
                            } else {
                                data.insert(STATE_KEY.into(), plugin_state::encode(state));
                            }
                        }
                        // Parameters by the plugin's own ids.
                        for p in child(d, "Parameters")
                            .into_iter()
                            .flat_map(|ps| ps.children().filter(|c| c.is_element()))
                        {
                            let (Some(id), Some(v)) =
                                (p.attribute("parameterID"), attr_f64(p, "value"))
                            else {
                                continue;
                            };
                            params.insert(id.trim().to_string(), v as f32);
                        }
                        let kind = format!("{format}:{device_id}");
                        if !plugins.contains(&kind) {
                            plugins.push(kind.clone());
                        }
                        kind
                    }
                    _ => match GENERICS.iter().find(|g| g.element == element) {
                        Some(g) if studio_engine::device_info(g.kind).is_some() => {
                            let info = studio_engine::device_info(g.kind).expect("checked");
                            for (field, param, unit) in g.fields {
                                let Some(f) = child(d, field) else { continue };
                                let Some(p) = info.params.iter().find(|p| p.id == *param) else {
                                    continue;
                                };
                                let v = match unit {
                                    FieldUnit::Bool => match attr_bool(f, "value") {
                                        Some(b) => b as u8 as f64,
                                        None => continue,
                                    },
                                    FieldUnit::Db => {
                                        match (f.attribute("unit"), attr_f64(f, "value")) {
                                            (Some("linear"), Some(v)) => linear_to_db(v) as f64,
                                            (_, Some(v)) => v,
                                            _ => continue,
                                        }
                                    }
                                    FieldUnit::Linear => match attr_f64(f, "value") {
                                        Some(v) => v,
                                        None => continue,
                                    },
                                    FieldUnit::MsAsSeconds => {
                                        match (f.attribute("unit"), attr_f64(f, "value")) {
                                            (Some("seconds") | None, Some(v)) => v * 1000.0,
                                            (_, Some(v)) => v,
                                            _ => continue,
                                        }
                                    }
                                };
                                params.insert(p.id.into(), (v as f32).clamp(p.min, p.max));
                            }
                            g.kind.to_string()
                        }
                        _ => {
                            warnings.push(format!(
                                "device {label:?} ({element}{}) has no nervess-studio equivalent; left out",
                                if device_id.is_empty() { String::new() } else { format!(" {device_id}") }
                            ));
                            continue;
                        }
                    },
                }
            };
            let created = match (role, track, kind_is_instrument(&kind)) {
                ("instrument", Some(track), _) | (_, Some(track), true) => {
                    if kind_of(scratch, track) != Some(TrackKind::Instrument) {
                        warnings.push(format!(
                            "instrument {label:?} sits on a track that plays audio; left out"
                        ));
                        continue;
                    }
                    let before = scratch
                        .track(track)
                        .and_then(|t| t.instrument.as_ref())
                        .map(|d| d.id);
                    if before.is_some() {
                        warnings.push(format!(
                            "a second instrument ({label:?}) on one track; only the first is kept"
                        ));
                        continue;
                    }
                    run(
                        scratch,
                        Command::SetInstrument {
                            track,
                            kind: kind.clone(),
                            name: Some(label.clone()),
                        },
                    )?;
                    scratch
                        .track(track)
                        .and_then(|t| t.instrument.as_ref())
                        .map(|d| d.id)
                }
                ("noteFX", _, _) => {
                    warnings.push(format!("note effect {label:?} is not supported; left out"));
                    continue;
                }
                ("instrument", None, _) => continue,
                _ => run(
                    scratch,
                    Command::AddEffect {
                        track,
                        kind: kind.clone(),
                        name: Some(label.clone()),
                        index: None,
                    },
                )?
                .first()
                .copied(),
            };
            let Some(device) = created else { continue };
            // What automation can point at on this device.
            let info = studio_engine::device_info(&kind);
            let value_of = |info_p: &ParamInfo, scale: f64| Conv::Value {
                scale,
                lo: info_p.min,
                hi: info_p.max,
            };
            for p in child(d, "Parameters")
                .into_iter()
                .flat_map(|ps| ps.children().filter(|c| c.is_element()))
            {
                let Some(pid) = p.attribute("parameterID").map(str::trim) else {
                    continue;
                };
                if kind.contains(':') {
                    let conv = Conv::Value {
                        scale: 1.0,
                        lo: f32::MIN,
                        hi: f32::MAX,
                    };
                    let target = AutomationTarget::DeviceParam {
                        device,
                        param: pid.to_string(),
                    };
                    register(targets, p, target, conv);
                } else if let Some(info_p) = pid
                    .parse::<usize>()
                    .ok()
                    .and_then(|i| info.and_then(|info| info.params.get(i)))
                    .filter(|_| device_id.starts_with(BUILTIN_PREFIX))
                {
                    let target = AutomationTarget::DeviceParam {
                        device,
                        param: info_p.id.to_string(),
                    };
                    register(targets, p, target, value_of(info_p, 1.0));
                }
            }
            if let (Some(g), Some(info)) = (GENERICS.iter().find(|g| g.element == element), info) {
                for (field, param, unit) in g.fields {
                    let (Some(f), Some(info_p)) =
                        (child(d, field), info.params.iter().find(|p| p.id == *param))
                    else {
                        continue;
                    };
                    let scale = match unit {
                        FieldUnit::MsAsSeconds => 1000.0,
                        _ => 1.0,
                    };
                    let target = AutomationTarget::DeviceParam {
                        device,
                        param: info_p.id.to_string(),
                    };
                    register(targets, f, target, value_of(info_p, scale));
                }
            }
            if !params.is_empty() {
                run(scratch, Command::SetParams { device, params })?;
            }
            for (key, value) in data {
                run(scratch, Command::SetDeviceData { device, key, value })?;
            }
            if child(d, "Enabled").and_then(|e| attr_bool(e, "value")) == Some(false) {
                run(
                    scratch,
                    Command::SetBypass {
                        device,
                        bypass: true,
                    },
                )?;
            }
        }
        Ok(())
    };
    for t in &tracks {
        let node = doc.get_node(t.node).expect("from this document");
        let ch = if node.has_tag_name("Channel") {
            Some(node)
        } else {
            child(node, "Channel")
        };
        if let Some(ch) = ch {
            channel_setup(
                &mut scratch,
                &mut run,
                Some(ids[&t.xml_id]),
                ch,
                &mut warnings,
                &mut plugins,
                &mut targets,
            )?;
        }
    }
    if whole {
        if let Some(m) = master.and_then(|m| doc.get_node(m)) {
            channel_setup(
                &mut scratch,
                &mut run,
                None,
                m,
                &mut warnings,
                &mut plugins,
                &mut targets,
            )?;
        }
    }
    // Sends, now that every return exists.
    for t in &tracks {
        let node = doc.get_node(t.node).expect("from this document");
        let ch = if node.has_tag_name("Channel") {
            Some(node)
        } else {
            child(node, "Channel")
        };
        let Some(sends) = ch.and_then(|c| child(c, "Sends")) else {
            continue;
        };
        let me = ids[&t.xml_id];
        for s in children(sends, "Send") {
            if child(s, "Enable").and_then(|e| attr_bool(e, "value")) == Some(false) {
                continue;
            }
            let Some(target) = s.attribute("destination").and_then(|d| ids.get(d).copied()) else {
                continue;
            };
            if scratch.track(target).map(|t| t.kind) != Some(TrackKind::Return) || target == me {
                continue;
            }
            let level_db = child(s, "Volume").and_then(volume_db).unwrap_or(0.0);
            if level_db <= -144.0 {
                continue;
            }
            run(
                &mut scratch,
                Command::SetSend {
                    track: me,
                    target,
                    level_db,
                    pre_fader: s.attribute("type") == Some("pre"),
                },
            )?;
        }
    }

    // The arrangement.
    let mut im = Importer {
        archive: &archive,
        opts,
        tm,
        midi: Vec::new(),
        audio: Vec::new(),
        markers: Vec::new(),
        warnings: Vec::new(),
        expression_notes: 0,
        automation_lanes: 0,
        targets: &targets,
        lanes: Vec::new(),
        stretched: 0,
        loops: 0,
        extracted: HashMap::new(),
    };
    if let Some(arr) = arrangement {
        let ctx = Ctx {
            map: Map {
                unit: TimeUnit::Beats,
                offset: 0.0,
            },
            lo: f64::NEG_INFINITY,
            hi: f64::INFINITY,
            track: None,
            fade_in: 0.0,
            fade_out: 0.0,
            midi: None,
            name: None,
        };
        for c in arr.children().filter(|c| c.is_element()) {
            match c.tag_name().name() {
                "Lanes" | "Markers" | "markers" => im.timeline(c, &ctx, 0),
                _ => {}
            }
        }
    }
    if child(root, "Scenes").is_some_and(|s| children(s, "Scene").next().is_some()) {
        im.warn("launcher scenes are not imported, only the arrangement".into());
    }

    let mut clips = 0;
    let mut notes_total = 0;
    let mut length_beats: Beats = 0.0;
    let at = opts.at;
    // Timeline lanes may name a track by its channel too.
    let track_of = |x: &str, want: TrackKind, scratch: &Project| -> Option<Id> {
        ids.get(x)
            .copied()
            .filter(|id| scratch.track(*id).is_some_and(|t| t.kind == want))
    };
    let midi = std::mem::take(&mut im.midi);
    let mut on_wrong_track = 0;
    for m in midi {
        let Some(track) = track_of(&m.track, TrackKind::Instrument, &scratch) else {
            if !m.notes.is_empty() {
                on_wrong_track += 1;
            }
            continue;
        };
        if m.end <= m.start || !m.start.is_finite() || m.end.is_nan() {
            continue;
        }
        let start = (m.start + at).max(0.0);
        let shift = start - m.start;
        let length = m.end - m.start;
        let clip = run(
            &mut scratch,
            Command::AddMidiClip {
                track,
                start,
                length,
                name: m.name.clone(),
            },
        )?[0];
        clips += 1;
        length_beats = length_beats.max(start + length);
        if !m.notes.is_empty() {
            let notes: Vec<NoteSpec> = m
                .notes
                .iter()
                .map(|n| NoteSpec {
                    start: (n.start + shift - start).max(0.0),
                    ..n.clone()
                })
                .collect();
            notes_total += notes.len();
            run(&mut scratch, Command::AddNotes { clip, notes })?;
        }
    }
    let audio = std::mem::take(&mut im.audio);
    for a in audio {
        let Some(track) = track_of(&a.track, TrackKind::Audio, &scratch) else {
            on_wrong_track += 1;
            continue;
        };
        let start = (a.start + at).max(0.0);
        let length = a.end - a.start;
        let clip = run(
            &mut scratch,
            Command::AddAudioClip {
                track,
                start,
                length,
                source: a.source.clone(),
                name: a.name.clone(),
            },
        )?[0];
        clips += 1;
        length_beats = length_beats.max(start + length);
        run(
            &mut scratch,
            Command::SetAudioClip {
                clip,
                offset_seconds: Some(a.offset_seconds),
                gain_db: None,
                fade_in_beats: (a.fade_in > 0.0).then_some(a.fade_in.min(length)),
                fade_out_beats: (a.fade_out > 0.0).then_some(a.fade_out.min(length)),
            },
        )?;
        if a.warp.len() >= 2 {
            run(
                &mut scratch,
                Command::SetAudioWarp {
                    clip,
                    enabled: Some(true),
                    original_bpm: None,
                    mode: None,
                },
            )?;
            for &(beat, sample_seconds) in &a.warp {
                run(
                    &mut scratch,
                    Command::AddWarpMarker {
                        clip,
                        sample_seconds,
                        beat: Some(beat),
                        snap: None,
                    },
                )?;
            }
        }
    }
    let lanes = std::mem::take(&mut im.lanes);
    let mut automation = 0;
    for (target, mut pts) in lanes {
        pts.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut points: Vec<AutomationPoint> = Vec::with_capacity(pts.len() * 2);
        for (i, &(beat, value, hold)) in pts.iter().enumerate() {
            let beat = (beat + at).max(0.0);
            points.push(AutomationPoint {
                beat,
                value,
                curve: 0.0,
                shape: CurveShape::Linear,
            });
            // A step: the value holds up to the next point, then jumps.
            if let Some(&(next, nv, _)) = pts.get(i + 1).filter(|_| hold) {
                if nv != value {
                    points.push(AutomationPoint {
                        beat: (next + at).max(0.0),
                        value,
                        curve: 0.0,
                        shape: CurveShape::Linear,
                    });
                }
            }
        }
        let cmd = Command::AddAutomationLane { target, points };
        if apply(&mut scratch.clone(), &cmd).is_ok() {
            run(&mut scratch, cmd)?;
            automation += 1;
        } else {
            im.automation_lanes += 1;
        }
    }
    if whole {
        let markers = std::mem::take(&mut im.markers);
        for (beat, name, color) in markers {
            let color = color
                .map(|c| c.trim().to_string())
                .filter(|c| c.starts_with('#') && c.len() >= 7)
                .map(|c| c[..7].to_string());
            run(
                &mut scratch,
                Command::AddMarker {
                    beat: (beat + at).max(0.0),
                    name: Some(name),
                    color,
                },
            )?;
        }
    }
    if on_wrong_track > 0 {
        im.warn(format!(
            "{on_wrong_track} clip(s) sit on a track of the other kind (notes on audio, audio on an instrument track); left out"
        ));
    }
    if im.expression_notes > 0 {
        im.warn(format!(
            "{} note(s) carry per-note expression (pitch bend, pressure, ...), which is not imported",
            im.expression_notes
        ));
    }
    if im.automation_lanes > 0 {
        im.warn(format!(
            "{} automation lane(s) are not imported",
            im.automation_lanes
        ));
    }
    if im.stretched > 0 {
        im.warn(format!(
            "{} time-stretched audio clip(s) follow the tempo through warp markers from the file's warp points",
            im.stretched
        ));
    }
    warnings.extend(im.warnings);
    let mut audio_files: Vec<PathBuf> = im.extracted.into_values().collect();
    audio_files.sort();

    Ok(Import {
        commands,
        name: title,
        application,
        tempo_bpm: file_tempo,
        tracks: tracks.len(),
        clips,
        notes: notes_total,
        audio_files,
        plugins,
        warnings,
        length_beats,
        automation,
    })
}

fn kind_of(p: &Project, track: Id) -> Option<TrackKind> {
    p.track(track).map(|t| t.kind)
}

fn kind_is_instrument(kind: &str) -> bool {
    studio_engine::device_info(kind).is_some_and(|i| i.role == DeviceRole::Instrument)
}

/// [`import`] from a file; external references resolve against its folder unless
/// `opts.base_dir` says otherwise.
pub fn import_file(project: &Project, path: &Path, opts: &ImportOptions) -> Result<Import> {
    let bytes = std::fs::read(path).map_err(io_err(path))?;
    let mut opts = opts.clone();
    if opts.base_dir.is_none() {
        opts.base_dir = path.parent().map(Path::to_path_buf);
    }
    import(project, &bytes, &opts).map_err(|e| match e {
        Error::Invalid { reason, .. } => Error::Invalid {
            path: path.to_path_buf(),
            reason,
        },
        e => e,
    })
}

/// A fresh folder for the audio of one import: `<data>/imports/<name> <unix seconds>`, so two
/// imports of files with the same name never overwrite each other's audio.
pub fn import_dir(data_dir: &Path, name: &str) -> PathBuf {
    let stem = crate::project::file_stem(name);
    let base = data_dir.join("imports");
    let secs = crate::now_secs();
    let mut dir = base.join(format!("{stem} {secs}"));
    let mut n = 2;
    while dir.exists() {
        dir = base.join(format!("{stem} {secs}-{n}"));
        n += 1;
    }
    dir
}

/// Opens a `.dawproject` as a new project: the import run on an empty project. Audio goes
/// to `audio_dir`.
pub fn open(path: &Path, audio_dir: &Path) -> Result<(Project, Import)> {
    let mut project = Project::default();
    let opts = ImportOptions {
        audio_dir: audio_dir.to_path_buf(),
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

/// The `.vstpreset` container: a header with the class id, the component state, the
/// controller state, and a chunk list saying where each is.
mod vstpreset {
    const HEADER: usize = 4 + 4 + 32 + 8;

    pub fn write(class_id: &str, component: &[u8], controller: Option<&[u8]>) -> Vec<u8> {
        let mut out = Vec::with_capacity(HEADER + component.len() + 64);
        out.extend_from_slice(b"VST3");
        out.extend_from_slice(&1i32.to_le_bytes());
        let mut cid = [b'0'; 32];
        for (i, b) in class_id.bytes().take(32).enumerate() {
            cid[i] = b;
        }
        out.extend_from_slice(&cid);
        let list_offset_at = out.len();
        out.extend_from_slice(&0i64.to_le_bytes());
        let comp_at = out.len() as i64;
        out.extend_from_slice(component);
        let mut chunks = vec![(*b"Comp", comp_at, component.len() as i64)];
        if let Some(c) = controller {
            chunks.push((*b"Cont", out.len() as i64, c.len() as i64));
            out.extend_from_slice(c);
        }
        let list_at = out.len() as i64;
        out[list_offset_at..list_offset_at + 8].copy_from_slice(&list_at.to_le_bytes());
        out.extend_from_slice(b"List");
        out.extend_from_slice(&(chunks.len() as i32).to_le_bytes());
        for (id, at, len) in chunks {
            out.extend_from_slice(&id);
            out.extend_from_slice(&at.to_le_bytes());
            out.extend_from_slice(&len.to_le_bytes());
        }
        out
    }

    /// The component and controller states of a `.vstpreset`; `None` if it is not one.
    pub fn read(bytes: &[u8]) -> Option<(Vec<u8>, Option<Vec<u8>>)> {
        if bytes.len() < HEADER || &bytes[..4] != b"VST3" {
            return None;
        }
        let i64_at = |at: usize| -> Option<i64> {
            Some(i64::from_le_bytes(bytes.get(at..at + 8)?.try_into().ok()?))
        };
        let list = usize::try_from(i64_at(40)?).ok()?;
        if bytes.get(list..list + 4)? != b"List" {
            return None;
        }
        let count = i32::from_le_bytes(bytes.get(list + 4..list + 8)?.try_into().ok()?);
        let mut comp = None;
        let mut cont = None;
        for i in 0..count.clamp(0, 64) as usize {
            let e = list + 8 + i * 20;
            let id = bytes.get(e..e + 4)?;
            let at = usize::try_from(i64_at(e + 4)?).ok()?;
            let len = usize::try_from(i64_at(e + 12)?).ok()?;
            let chunk = bytes.get(at..at.checked_add(len)?)?.to_vec();
            match id {
                b"Comp" => comp = Some(chunk),
                b"Cont" => cont = Some(chunk),
                _ => {}
            }
        }
        Some((comp?, cont))
    }
}

#[cfg(test)]
mod tests;
