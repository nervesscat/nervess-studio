//! User presets, kept under the data dir so they outlive any one project:
//!
//! - **device presets** (`<data>/presets/devices/<kind>/<name>.json`): one device's parameters
//!   and data, with tags and a category, like the presets devices ship with;
//! - **chain presets** (`<data>/presets/chains/<name>.json`): a whole track's instrument and
//!   effects, mixer settings left out;
//! - **project templates** (`<data>/templates/<name>.json`): a project to start from, plus the
//!   genre starters built in here;
//! - **favourites** (`<data>/presets/favourites.json`): keys of any of the above, factory
//!   presets included (see [`FavKey`]).
//!
//! Saving, renaming and deleting touch files only. Applying a preset to the project goes through
//! `studio_core::Command`s that [`device_commands`] and [`chain_commands`] build, so it is
//! undoable and logged like any other edit.

use crate::{io_err, now_secs, write_atomic, Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use studio_core::{apply, Command, Device, Id, Project, Track, TrackKind};

/// The longest preset, chain or template name kept.
pub const MAX_NAME: usize = 80;
/// The most tags one preset keeps.
pub const MAX_TAGS: usize = 16;

/// A device preset the user saved.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UserPreset {
    pub name: String,
    /// The device kind it is for, e.g. "synth.fm4".
    pub kind: String,
    #[serde(default)]
    pub tags: Vec<String>,
    /// The user's own category ("Bass", "Pad", "Lead", ...); empty when unsorted.
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub params: BTreeMap<String, f32>,
    #[serde(default)]
    pub data: BTreeMap<String, String>,
    /// Seconds since the Unix epoch.
    #[serde(default)]
    pub created: u64,
    #[serde(default)]
    pub modified: u64,
}

/// One device of a chain preset, without its project id.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DeviceSnapshot {
    pub kind: String,
    pub name: String,
    #[serde(default)]
    pub params: BTreeMap<String, f32>,
    #[serde(default)]
    pub data: BTreeMap<String, String>,
    #[serde(default)]
    pub bypass: bool,
}

impl DeviceSnapshot {
    pub fn of(d: &Device) -> Self {
        Self {
            kind: d.kind.clone(),
            name: d.name.clone(),
            params: d.params.clone(),
            data: d.data.clone(),
            bypass: d.bypass,
        }
    }
}

/// A track's instrument and effect chain the user saved.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChainPreset {
    pub name: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub instrument: Option<DeviceSnapshot>,
    #[serde(default)]
    pub effects: Vec<DeviceSnapshot>,
    #[serde(default)]
    pub created: u64,
    #[serde(default)]
    pub modified: u64,
}

/// A project to start a new one from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Template {
    pub name: String,
    /// "House", "Hip Hop", ...; empty for the user's own unsorted templates.
    #[serde(default)]
    pub genre: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub tags: Vec<String>,
    /// Built in (not a file: cannot be renamed or deleted).
    #[serde(default)]
    pub builtin: bool,
    pub project: Project,
    #[serde(default)]
    pub created: u64,
    #[serde(default)]
    pub modified: u64,
}

/// What a favourite points at. Its string form (`"device:synth.fm4:Glass Bell"`,
/// `"chain:Dub Bass"`, `"template:House"`) is how it is stored and sent.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum FavKey {
    /// A device preset, factory or user.
    Device {
        kind: String,
        name: String,
    },
    Chain(String),
    Template(String),
}

impl FavKey {
    pub fn parse(s: &str) -> Option<Self> {
        let (scope, rest) = s.split_once(':')?;
        match scope {
            "device" => {
                let (kind, name) = rest.split_once(':')?;
                (!kind.is_empty() && !name.is_empty()).then(|| FavKey::Device {
                    kind: kind.into(),
                    name: name.into(),
                })
            }
            "chain" if !rest.is_empty() => Some(FavKey::Chain(rest.into())),
            "template" if !rest.is_empty() => Some(FavKey::Template(rest.into())),
            _ => None,
        }
    }
}

impl std::fmt::Display for FavKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FavKey::Device { kind, name } => write!(f, "device:{kind}:{name}"),
            FavKey::Chain(n) => write!(f, "chain:{n}"),
            FavKey::Template(n) => write!(f, "template:{n}"),
        }
    }
}

/// Something stored one per JSON file in a directory, found by its name.
pub(crate) trait Entry: Serialize + for<'de> Deserialize<'de> {
    fn name(&self) -> &str;
    fn set_name(&mut self, name: String);
    fn stamp(&mut self, created: u64, modified: u64);
    fn created(&self) -> u64;
}

macro_rules! entry {
    ($t:ty) => {
        impl Entry for $t {
            fn name(&self) -> &str {
                &self.name
            }
            fn set_name(&mut self, name: String) {
                self.name = name;
            }
            fn stamp(&mut self, created: u64, modified: u64) {
                self.created = created;
                self.modified = modified;
            }
            fn created(&self) -> u64 {
                self.created
            }
        }
    };
}
entry!(UserPreset);
entry!(ChainPreset);
entry!(Template);

/// Trims a name and checks it can be stored.
pub fn clean_name(name: &str) -> std::result::Result<String, String> {
    let n = name.trim();
    if n.is_empty() {
        return Err("a name cannot be empty".into());
    }
    if n.chars().count() > MAX_NAME {
        return Err(format!("a name is at most {MAX_NAME} characters"));
    }
    if n.chars().any(char::is_control) {
        return Err("a name cannot hold control characters".into());
    }
    Ok(n.to_string())
}

/// Trims, lower-cases and dedups tags, dropping empty ones.
pub fn clean_tags(tags: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for t in tags {
        let t = t.trim().to_lowercase();
        if !t.is_empty() && !out.contains(&t) && out.len() < MAX_TAGS {
            out.push(t.chars().take(MAX_NAME).collect());
        }
    }
    out
}

fn same(a: &str, b: &str) -> bool {
    a.trim().eq_ignore_ascii_case(b.trim())
}

fn invalid(path: &Path, reason: impl Into<String>) -> Error {
    Error::Invalid {
        path: path.to_path_buf(),
        reason: reason.into(),
    }
}

/// The user's presets, chains, templates and favourites under one data dir.
#[derive(Debug, Clone)]
pub struct PresetStore {
    root: PathBuf,
}

impl PresetStore {
    pub fn new(data_dir: &Path) -> Self {
        Self {
            root: data_dir.to_path_buf(),
        }
    }

    fn devices_dir(&self) -> PathBuf {
        self.root.join("presets").join("devices")
    }
    fn kind_dir(&self, kind: &str) -> PathBuf {
        self.devices_dir().join(crate::project::file_stem(kind))
    }
    fn chains_dir(&self) -> PathBuf {
        self.root.join("presets").join("chains")
    }
    fn templates_dir(&self) -> PathBuf {
        self.root.join("templates")
    }
    fn favourites_path(&self) -> PathBuf {
        self.root.join("presets").join("favourites.json")
    }

    // Device presets

    /// The user's device presets, of one kind or all, sorted by kind then name.
    pub fn list_devices(&self, kind: Option<&str>) -> Vec<UserPreset> {
        let mut out: Vec<UserPreset> = match kind {
            Some(k) => read_all(&self.kind_dir(k))
                .into_iter()
                .map(|(_, p)| p)
                .filter(|p: &UserPreset| p.kind == k)
                .collect(),
            None => subdirs(&self.devices_dir())
                .iter()
                .flat_map(|d| read_all::<UserPreset>(d).into_iter().map(|(_, p)| p))
                .collect(),
        };
        out.sort_by(|a, b| (&a.kind, a.name.to_lowercase()).cmp(&(&b.kind, b.name.to_lowercase())));
        out
    }

    pub fn get_device(&self, kind: &str, name: &str) -> Option<UserPreset> {
        find::<UserPreset>(&self.kind_dir(kind), name).map(|(_, p)| p)
    }

    /// Saves a device preset. A preset of that kind with the same name (any case) is replaced
    /// when `overwrite`, else refused.
    pub fn save_device(&self, mut preset: UserPreset, overwrite: bool) -> Result<UserPreset> {
        preset.tags = clean_tags(&preset.tags);
        preset.category = preset.category.trim().to_string();
        if preset.kind.trim().is_empty() {
            return Err(invalid(&self.devices_dir(), "a preset needs a device kind"));
        }
        if preset.params.values().any(|v| !v.is_finite()) {
            return Err(invalid(
                &self.devices_dir(),
                "parameter values must be finite",
            ));
        }
        save(&self.kind_dir(&preset.kind), preset, overwrite)
    }

    pub fn rename_device(&self, kind: &str, from: &str, to: &str) -> Result<UserPreset> {
        let (old, p): (String, UserPreset) = rename(&self.kind_dir(kind), from, to)?;
        self.move_favourite(
            &FavKey::Device {
                kind: kind.into(),
                name: old,
            },
            FavKey::Device {
                kind: kind.into(),
                name: p.name.clone(),
            },
        )?;
        Ok(p)
    }

    pub fn delete_device(&self, kind: &str, name: &str) -> Result<()> {
        let p: UserPreset = delete(&self.kind_dir(kind), name)?;
        self.set_favourite(
            &FavKey::Device {
                kind: kind.into(),
                name: p.name,
            },
            false,
        )
    }

    // Chain presets

    pub fn list_chains(&self) -> Vec<ChainPreset> {
        let mut out: Vec<ChainPreset> = read_all(&self.chains_dir())
            .into_iter()
            .map(|(_, c)| c)
            .collect();
        out.sort_by_key(|c| c.name.to_lowercase());
        out
    }

    pub fn get_chain(&self, name: &str) -> Option<ChainPreset> {
        find::<ChainPreset>(&self.chains_dir(), name).map(|(_, c)| c)
    }

    pub fn save_chain(&self, mut chain: ChainPreset, overwrite: bool) -> Result<ChainPreset> {
        chain.tags = clean_tags(&chain.tags);
        chain.category = chain.category.trim().to_string();
        if chain.instrument.is_none() && chain.effects.is_empty() {
            return Err(invalid(
                &self.chains_dir(),
                "a chain preset holds no devices",
            ));
        }
        save(&self.chains_dir(), chain, overwrite)
    }

    pub fn rename_chain(&self, from: &str, to: &str) -> Result<ChainPreset> {
        let (old, c): (String, ChainPreset) = rename(&self.chains_dir(), from, to)?;
        self.move_favourite(&FavKey::Chain(old), FavKey::Chain(c.name.clone()))?;
        Ok(c)
    }

    pub fn delete_chain(&self, name: &str) -> Result<()> {
        let c: ChainPreset = delete(&self.chains_dir(), name)?;
        self.set_favourite(&FavKey::Chain(c.name), false)
    }

    // Templates

    /// The built-in genre starters first, then the user's templates by name.
    pub fn list_templates(&self) -> Vec<Template> {
        let mut user: Vec<Template> = read_all(&self.templates_dir())
            .into_iter()
            .map(|(_, t)| t)
            .map(|mut t: Template| {
                t.builtin = false;
                t
            })
            .collect();
        user.sort_by_key(|t| t.name.to_lowercase());
        let mut out = builtin_templates();
        out.extend(user);
        out
    }

    /// A user template by name, else a built-in one.
    pub fn get_template(&self, name: &str) -> Option<Template> {
        find::<Template>(&self.templates_dir(), name)
            .map(|(_, mut t)| {
                t.builtin = false;
                t
            })
            .or_else(|| {
                builtin_templates()
                    .into_iter()
                    .find(|t| same(&t.name, name))
            })
    }

    /// Saves a user template. Built-in names are taken.
    pub fn save_template(&self, mut t: Template, overwrite: bool) -> Result<Template> {
        if builtin_templates().iter().any(|b| same(&b.name, &t.name)) {
            return Err(invalid(
                &self.templates_dir(),
                format!("{:?} is a built-in template", t.name.trim()),
            ));
        }
        t.tags = clean_tags(&t.tags);
        t.builtin = false;
        save(&self.templates_dir(), t, overwrite)
    }

    pub fn rename_template(&self, from: &str, to: &str) -> Result<Template> {
        if builtin_templates().iter().any(|b| same(&b.name, to)) {
            return Err(invalid(
                &self.templates_dir(),
                format!("{:?} is a built-in template", to.trim()),
            ));
        }
        let (old, t): (String, Template) = rename(&self.templates_dir(), from, to)?;
        self.move_favourite(&FavKey::Template(old), FavKey::Template(t.name.clone()))?;
        Ok(t)
    }

    pub fn delete_template(&self, name: &str) -> Result<()> {
        let t: Template = delete(&self.templates_dir(), name)?;
        self.set_favourite(&FavKey::Template(t.name), false)
    }

    // Favourites

    pub fn favourites(&self) -> BTreeSet<String> {
        std::fs::read(self.favourites_path())
            .ok()
            .and_then(|b| serde_json::from_slice::<Vec<String>>(&b).ok())
            .map(|v| {
                v.into_iter()
                    .filter(|k| FavKey::parse(k).is_some())
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn is_favourite(&self, key: &FavKey) -> bool {
        self.favourites().contains(&key.to_string())
    }

    pub fn set_favourite(&self, key: &FavKey, on: bool) -> Result<()> {
        let mut favs = self.favourites();
        let k = key.to_string();
        let changed = if on { favs.insert(k) } else { favs.remove(&k) };
        if changed {
            self.write_favourites(&favs)?;
        }
        Ok(())
    }

    fn move_favourite(&self, from: &FavKey, to: FavKey) -> Result<()> {
        let mut favs = self.favourites();
        if favs.remove(&from.to_string()) {
            favs.insert(to.to_string());
            self.write_favourites(&favs)?;
        }
        Ok(())
    }

    fn write_favourites(&self, favs: &BTreeSet<String>) -> Result<()> {
        let v: Vec<&String> = favs.iter().collect();
        let bytes = serde_json::to_vec_pretty(&v).expect("strings serialize");
        write_atomic(&self.favourites_path(), &bytes)
    }
}

fn subdirs(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    v.sort();
    v
}

/// Every entry in `dir` that parses; files that do not are skipped (never lost: left as they are).
pub(crate) fn read_all<T: Entry>(dir: &Path) -> Vec<(PathBuf, T)> {
    let mut v: Vec<(PathBuf, T)> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .filter_map(|p| {
            let t = serde_json::from_slice(&std::fs::read(&p).ok()?).ok()?;
            Some((p, t))
        })
        .collect();
    v.sort_by(|a, b| a.0.cmp(&b.0));
    v
}

pub(crate) fn find<T: Entry>(dir: &Path, name: &str) -> Option<(PathBuf, T)> {
    read_all::<T>(dir)
        .into_iter()
        .find(|(_, t)| same(t.name(), name))
}

/// A file name for `name` in `dir` that no other entry uses.
fn free_path(dir: &Path, name: &str) -> PathBuf {
    let stem = crate::project::file_stem(name);
    let mut path = dir.join(format!("{stem}.json"));
    let mut n = 2;
    while path.exists() {
        path = dir.join(format!("{stem} {n}.json"));
        n += 1;
    }
    path
}

fn write_entry<T: Entry>(path: &Path, t: &T) -> Result<()> {
    let bytes = serde_json::to_vec_pretty(t).map_err(|e| invalid(path, e.to_string()))?;
    write_atomic(path, &bytes)
}

pub(crate) fn save<T: Entry>(dir: &Path, mut t: T, overwrite: bool) -> Result<T> {
    let name = clean_name(t.name()).map_err(|e| invalid(dir, e))?;
    t.set_name(name.clone());
    let now = now_secs();
    let path = match find::<T>(dir, &name) {
        Some((_, _)) if !overwrite => {
            return Err(invalid(dir, format!("{name:?} already exists")));
        }
        Some((path, old)) => {
            t.stamp(old.created(), now);
            path
        }
        None => {
            t.stamp(now, now);
            free_path(dir, &name)
        }
    };
    write_entry(&path, &t)?;
    Ok(t)
}

/// Renames an entry; returns its old name (as stored) and the renamed entry.
fn rename<T: Entry>(dir: &Path, from: &str, to: &str) -> Result<(String, T)> {
    let to = clean_name(to).map_err(|e| invalid(dir, e))?;
    let (old_path, mut t) =
        find::<T>(dir, from).ok_or_else(|| invalid(dir, format!("no {:?}", from.trim())))?;
    if !same(t.name(), &to) && find::<T>(dir, &to).is_some() {
        return Err(invalid(dir, format!("{to:?} already exists")));
    }
    let old = t.name().to_string();
    t.set_name(to.clone());
    let created = t.created();
    t.stamp(created, now_secs());
    // If writing the renamed file fails, the old one is put back.
    std::fs::remove_file(&old_path).map_err(io_err(&old_path))?;
    let path = free_path(dir, &to);
    if let Err(e) = write_entry(&path, &t) {
        let _ = write_entry(&old_path, &t);
        return Err(e);
    }
    Ok((old, t))
}

pub(crate) fn delete<T: Entry>(dir: &Path, name: &str) -> Result<T> {
    let (path, t) =
        find::<T>(dir, name).ok_or_else(|| invalid(dir, format!("no {:?}", name.trim())))?;
    std::fs::remove_file(&path).map_err(io_err(&path))?;
    Ok(t)
}

// Presets from the project

/// A device preset of `device` as it is now.
pub fn preset_of(device: &Device, name: &str, tags: &[String], category: &str) -> UserPreset {
    UserPreset {
        name: name.into(),
        kind: device.kind.clone(),
        tags: clean_tags(tags),
        category: category.trim().into(),
        params: device.params.clone(),
        data: device.data.clone(),
        created: 0,
        modified: 0,
    }
}

/// A chain preset of `track`'s instrument and effects as they are now.
pub fn chain_of(track: &Track, name: &str, tags: &[String], category: &str) -> ChainPreset {
    ChainPreset {
        name: name.into(),
        tags: clean_tags(tags),
        category: category.trim().into(),
        instrument: track.instrument.as_ref().map(DeviceSnapshot::of),
        effects: track.bus.effects.iter().map(DeviceSnapshot::of).collect(),
        created: 0,
        modified: 0,
    }
}

/// A template of `project`: its tracks, devices, mixer, tempo and markers; its clips only when
/// `keep_clips`.
pub fn template_of(
    project: &Project,
    name: &str,
    genre: &str,
    description: &str,
    tags: &[String],
    keep_clips: bool,
) -> Template {
    let mut p = project.clone();
    p.name = name.trim().into();
    if !keep_clips {
        p.clips.clear();
    }
    Template {
        name: name.into(),
        genre: genre.trim().into(),
        description: description.trim().into(),
        tags: clean_tags(tags),
        builtin: false,
        project: p,
        created: 0,
        modified: 0,
    }
}

/// A new project from a template, named after it.
pub fn project_from(t: &Template) -> Project {
    let mut p = t.project.clone();
    p.name = t.name.clone();
    p
}

/// Every parameter of `kind` at its default, overlaid with `params` (unknown ids dropped), so a
/// preset sounds the same whatever the device was set to before. Unknown kinds (a plugin) keep
/// `params` as they are.
pub fn full_params(kind: &str, params: &BTreeMap<String, f32>) -> BTreeMap<String, f32> {
    match studio_engine::device_info(kind) {
        Some(info) => info
            .params
            .iter()
            .map(|pi| {
                let v = params.get(pi.id).copied().unwrap_or(pi.default);
                (pi.id.to_string(), v.clamp(pi.min, pi.max))
            })
            .collect(),
        None => params.clone(),
    }
}

/// The commands that load `preset` into `device`: every parameter (reset to defaults first),
/// then each data value. Refused when the preset is for another kind.
pub fn device_commands(
    device: &Device,
    preset: &UserPreset,
) -> std::result::Result<Vec<Command>, String> {
    if device.kind != preset.kind {
        return Err(format!(
            "preset {:?} is for {}, not {}",
            preset.name, preset.kind, device.kind
        ));
    }
    // Parameters already at the preset's values need no command: applying the same preset again
    // adds no empty undo step.
    let mut out = Vec::new();
    let params = full_params(&device.kind, &preset.params);
    if params != device.params {
        out.push(Command::SetParams {
            device: device.id,
            params,
        });
    }
    for (key, value) in &preset.data {
        if device.data.get(key) != Some(value) {
            out.push(Command::SetDeviceData {
                device: device.id,
                key: key.clone(),
                value: value.clone(),
            });
        }
    }
    // Data the device holds that the preset does not is cleared.
    for key in device.data.keys() {
        if !preset.data.contains_key(key) {
            out.push(Command::SetDeviceData {
                device: device.id,
                key: key.clone(),
                value: String::new(),
            });
        }
    }
    Ok(out)
}

/// The commands that put `chain` on `track`, replacing its effects and (on an instrument track,
/// when the chain has one) its instrument. Run them with `Session::execute_batch` for one undo
/// step. The ids of new devices are found by applying the commands to a copy of `project`.
pub fn chain_commands(
    project: &Project,
    track: Id,
    chain: &ChainPreset,
) -> std::result::Result<Vec<Command>, String> {
    let t = project
        .tracks
        .iter()
        .find(|t| t.id == track)
        .ok_or_else(|| format!("no track {track}"))?;
    if chain.instrument.is_some() && t.kind != TrackKind::Instrument && chain.effects.is_empty() {
        return Err(format!("{:?} is not an instrument track", t.name));
    }
    let mut b = Builder {
        scratch: project.clone(),
        out: Vec::new(),
    };
    for e in &t.bus.effects {
        b.run(Command::RemoveDevice { device: e.id })?;
    }
    if let (Some(inst), TrackKind::Instrument) = (&chain.instrument, t.kind) {
        let id = b.create(Command::SetInstrument {
            track,
            kind: inst.kind.clone(),
            name: Some(inst.name.clone()),
        })?;
        b.fill(id, inst)?;
    }
    for fx in &chain.effects {
        let id = b.create(Command::AddEffect {
            track: Some(track),
            kind: fx.kind.clone(),
            name: Some(fx.name.clone()),
            index: None,
        })?;
        b.fill(id, fx)?;
    }
    Ok(b.out)
}

/// Commands applied to a scratch copy as they are planned, to learn the ids they create.
struct Builder {
    scratch: Project,
    out: Vec<Command>,
}

impl Builder {
    fn run(&mut self, c: Command) -> std::result::Result<Vec<Id>, String> {
        let o = apply(&mut self.scratch, &c).map_err(|e| e.to_string())?;
        self.out.push(c);
        Ok(o.created)
    }

    fn create(&mut self, c: Command) -> std::result::Result<Id, String> {
        self.run(c)?
            .first()
            .copied()
            .ok_or_else(|| "the command created no device".to_string())
    }

    fn fill(&mut self, device: Id, snap: &DeviceSnapshot) -> std::result::Result<(), String> {
        self.run(Command::SetParams {
            device,
            params: full_params(&snap.kind, &snap.params),
        })?;
        for (key, value) in &snap.data {
            self.run(Command::SetDeviceData {
                device,
                key: key.clone(),
                value: value.clone(),
            })?;
        }
        if snap.bypass {
            self.run(Command::SetBypass {
                device,
                bypass: true,
            })?;
        }
        Ok(())
    }
}

// Built-in templates

struct Starter {
    name: &'static str,
    genre: &'static str,
    description: &'static str,
    tags: &'static [&'static str],
    tempo: f64,
    /// (track name, colour, instrument kind or "" for a return, effects)
    tracks: &'static [(
        &'static str,
        &'static str,
        &'static str,
        &'static [&'static str],
    )],
    master: &'static [&'static str],
}

const STARTERS: &[Starter] = &[
    Starter {
        name: "House",
        genre: "House",
        description: "Four on the floor at 124: drums, a mono bass, a chord stab and a pad, with a plate return.",
        tags: &["house", "dance", "four on the floor"],
        tempo: 124.0,
        tracks: &[
            ("Drums", "#e06c5a", "synth.drums", &["fx.compressor"]),
            ("Bass", "#e0a030", "synth.mono", &["fx.eq"]),
            ("Chords", "#5ab0e0", "synth.poly", &["fx.chorus", "fx.delay"]),
            ("Pad", "#9a7ae0", "synth.strings", &["fx.filter"]),
            ("Plate", "#7a8a9a", "", &["fx.plate"]),
        ],
        master: &["fx.compressor", "fx.limiter"],
    },
    Starter {
        name: "Techno",
        genre: "Techno",
        description: "Driving 132: drums through drive, an acid mono line, an FM stab and a hall return.",
        tags: &["techno", "dance", "dark"],
        tempo: 132.0,
        tracks: &[
            ("Drums", "#e06c5a", "synth.drums", &["fx.drive", "fx.compressor"]),
            ("Acid", "#e0a030", "synth.mono", &["fx.drive", "fx.delay"]),
            ("Stab", "#5ab0e0", "synth.fm4", &["fx.filter"]),
            ("Hall", "#7a8a9a", "", &["fx.hall"]),
        ],
        master: &["fx.multiband", "fx.limiter"],
    },
    Starter {
        name: "Hip Hop",
        genre: "Hip Hop",
        description: "Laid back at 90: lo-fi drums, a sub bass, electric keys on tape and a spring return.",
        tags: &["hip hop", "boom bap", "lofi"],
        tempo: 90.0,
        tracks: &[
            ("Drums", "#e06c5a", "synth.drums", &["fx.lofi", "fx.compressor"]),
            ("Bass", "#e0a030", "synth.mono", &["fx.eq"]),
            ("Keys", "#5ab0e0", "synth.dx", &["fx.tape", "fx.chorus"]),
            ("Spring", "#7a8a9a", "", &["fx.spring"]),
        ],
        master: &["fx.tape", "fx.limiter"],
    },
    Starter {
        name: "Synthwave",
        genre: "Synthwave",
        description: "80s at 100: gated drums, a Prophet bass, a Juno-style poly lead with chorus and a big hall.",
        tags: &["synthwave", "80s", "retro"],
        tempo: 100.0,
        tracks: &[
            ("Drums", "#e06c5a", "synth.drums", &["fx.gate", "fx.compressor"]),
            ("Bass", "#e0a030", "synth.prophet", &["fx.eq"]),
            ("Lead", "#e05ab0", "synth.poly", &["fx.ensemble", "fx.delay"]),
            ("Pad", "#9a7ae0", "synth.strings", &["fx.chorus"]),
            ("Hall", "#7a8a9a", "", &["fx.hall"]),
        ],
        master: &["fx.vintage_eq", "fx.limiter"],
    },
    Starter {
        name: "Ambient",
        genre: "Ambient",
        description: "Slow 70: wavetable pad, FM bells and strings into long delays and a hall.",
        tags: &["ambient", "drone", "pad"],
        tempo: 70.0,
        tracks: &[
            ("Pad", "#9a7ae0", "synth.wave", &["fx.chorus"]),
            ("Bells", "#5ab0e0", "synth.fm4", &["fx.delay"]),
            ("Strings", "#5ae0a0", "synth.strings", &["fx.phaser"]),
            ("Hall", "#7a8a9a", "", &["fx.hall"]),
        ],
        master: &["fx.eq", "fx.limiter"],
    },
    Starter {
        name: "Chiptune",
        genre: "Chiptune",
        description: "8-bit at 150: SID lead, Game Boy bass, NES-style chip arps and drums, bitcrushed glue.",
        tags: &["chiptune", "8-bit", "game"],
        tempo: 150.0,
        tracks: &[
            ("Lead", "#e05ab0", "synth.sid", &["fx.delay"]),
            ("Bass", "#e0a030", "synth.gameboy", &[]),
            ("Arp", "#5ab0e0", "synth.chip", &[]),
            ("Drums", "#e06c5a", "synth.drums", &["fx.bitcrush"]),
        ],
        master: &["fx.compressor", "fx.limiter"],
    },
];

/// Builds a starter through commands, so it is a project the studio itself could have made.
fn build(s: &Starter) -> Project {
    let mut p = Project {
        name: s.name.into(),
        tempo_bpm: s.tempo,
        ..Project::default()
    };
    let run = |p: &mut Project, c: Command| apply(p, &c).map(|o| o.created).ok();
    for (name, color, instrument, fx) in s.tracks {
        let kind = if instrument.is_empty() {
            TrackKind::Return
        } else {
            TrackKind::Instrument
        };
        let Some(track) = run(
            &mut p,
            Command::AddTrack {
                name: (*name).into(),
                kind,
                color: Some((*color).into()),
                index: None,
            },
        )
        .and_then(|c| c.first().copied()) else {
            continue;
        };
        if !instrument.is_empty() && studio_engine::device_info(instrument).is_some() {
            run(
                &mut p,
                Command::SetInstrument {
                    track,
                    kind: (*instrument).into(),
                    name: None,
                },
            );
        }
        for f in fx
            .iter()
            .filter(|f| studio_engine::device_info(f).is_some())
        {
            run(
                &mut p,
                Command::AddEffect {
                    track: Some(track),
                    kind: (*f).into(),
                    name: None,
                    index: None,
                },
            );
        }
    }
    for f in s
        .master
        .iter()
        .filter(|f| studio_engine::device_info(f).is_some())
    {
        run(
            &mut p,
            Command::AddEffect {
                track: None,
                kind: (*f).into(),
                name: None,
                index: None,
            },
        );
    }
    p
}

/// The genre starters that ship with the studio.
pub fn builtin_templates() -> Vec<Template> {
    STARTERS
        .iter()
        .map(|s| Template {
            name: s.name.into(),
            genre: s.genre.into(),
            description: s.description.into(),
            tags: s.tags.iter().map(|t| t.to_string()).collect(),
            builtin: true,
            project: build(s),
            created: 0,
            modified: 0,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "studio-presets-{name}-{}-{:?}",
            std::process::id(),
            std::time::Instant::now()
        ));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    fn preset(name: &str) -> UserPreset {
        UserPreset {
            name: name.into(),
            kind: "synth.fm4".into(),
            tags: vec![" Bass ".into(), "bass".into(), "".into(), "Dark".into()],
            category: "Bass".into(),
            params: BTreeMap::from([("cutoff".to_string(), 0.5)]),
            data: BTreeMap::new(),
            created: 0,
            modified: 0,
        }
    }

    #[test]
    fn device_presets_save_list_rename_delete() {
        let dir = tmp("dev");
        let s = PresetStore::new(&dir);
        let saved = s.save_device(preset("Deep / Bass"), false).unwrap();
        assert_eq!(saved.tags, ["bass", "dark"]);
        assert!(saved.created > 0);
        assert!(s.save_device(preset("deep / bass"), false).is_err());
        let again = s.save_device(preset("deep / bass"), true).unwrap();
        assert_eq!(again.created, saved.created);
        assert_eq!(s.list_devices(Some("synth.fm4")).len(), 1);
        assert_eq!(s.list_devices(None).len(), 1);
        assert!(s.list_devices(Some("synth.dx")).is_empty());

        s.set_favourite(
            &FavKey::Device {
                kind: "synth.fm4".into(),
                name: "deep / bass".into(),
            },
            true,
        )
        .unwrap();
        let r = s.rename_device("synth.fm4", "deep / bass", "Sub").unwrap();
        assert_eq!(r.name, "Sub");
        assert!(s.get_device("synth.fm4", "sub").is_some());
        assert!(s.get_device("synth.fm4", "deep / bass").is_none());
        assert!(s.favourites().contains("device:synth.fm4:Sub"));
        assert_eq!(s.favourites().len(), 1);

        s.save_device(preset("Other"), false).unwrap();
        assert!(s.rename_device("synth.fm4", "Other", "SUB").is_err());
        s.delete_device("synth.fm4", "sub").unwrap();
        assert!(s.favourites().is_empty());
        assert!(s.delete_device("synth.fm4", "sub").is_err());
        assert_eq!(s.list_devices(None).len(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn names_and_values_are_checked() {
        let s = PresetStore::new(&tmp("names"));
        assert!(s.save_device(preset("   "), false).is_err());
        assert!(s.save_device(preset(&"x".repeat(81)), false).is_err());
        let mut p = preset("NaN");
        p.params.insert("x".into(), f32::NAN);
        assert!(s.save_device(p, false).is_err());
        assert!(FavKey::parse("device:synth.fm4:A:B").is_some());
        assert_eq!(FavKey::parse("chain:Dub").unwrap().to_string(), "chain:Dub");
        assert!(FavKey::parse("nope:x").is_none());
        assert!(FavKey::parse("device:onlykind").is_none());
    }

    fn project_with_track() -> (Project, Id) {
        let mut p = Project::default();
        let t = apply(
            &mut p,
            &Command::AddTrack {
                name: "Lead".into(),
                kind: TrackKind::Instrument,
                color: None,
                index: None,
            },
        )
        .unwrap()
        .created[0];
        apply(
            &mut p,
            &Command::SetInstrument {
                track: t,
                kind: "synth.poly".into(),
                name: None,
            },
        )
        .unwrap();
        for k in ["fx.chorus", "fx.delay"] {
            apply(
                &mut p,
                &Command::AddEffect {
                    track: Some(t),
                    kind: k.into(),
                    name: None,
                    index: None,
                },
            )
            .unwrap();
        }
        (p, t)
    }

    #[test]
    fn chain_round_trips_through_commands() {
        let (mut p, t) = project_with_track();
        let track = p.tracks[0].clone();
        let fx = track.bus.effects[1].id;
        apply(
            &mut p,
            &Command::SetBypass {
                device: fx,
                bypass: true,
            },
        )
        .unwrap();
        let chain = chain_of(&p.tracks[0], "Lead chain", &[], "");
        assert_eq!(chain.effects.len(), 2);

        let (mut q, t2) = {
            let mut q = Project::default();
            let t2 = apply(
                &mut q,
                &Command::AddTrack {
                    name: "Other".into(),
                    kind: TrackKind::Instrument,
                    color: None,
                    index: None,
                },
            )
            .unwrap()
            .created[0];
            apply(
                &mut q,
                &Command::AddEffect {
                    track: Some(t2),
                    kind: "fx.drive".into(),
                    name: None,
                    index: None,
                },
            )
            .unwrap();
            (q, t2)
        };
        for c in chain_commands(&q, t2, &chain).unwrap() {
            apply(&mut q, &c).unwrap();
        }
        let got = chain_of(&q.tracks[0], "Lead chain", &[], "");
        assert_eq!(got.instrument.as_ref().unwrap().kind, "synth.poly");
        let kinds: Vec<&str> = got.effects.iter().map(|e| e.kind.as_str()).collect();
        assert_eq!(kinds, ["fx.chorus", "fx.delay"]);
        assert!(got.effects[1].bypass);
        assert!(chain_commands(&q, 999, &chain).is_err());
        let _ = t;
    }

    #[test]
    fn device_preset_resets_unlisted_params_and_refuses_other_kinds() {
        let (mut p, _) = project_with_track();
        let dev = p.tracks[0].instrument.clone().unwrap();
        let info = studio_engine::device_info("synth.poly").unwrap();
        let first = &info.params[0];
        let second = &info.params[1];
        apply(
            &mut p,
            &Command::SetParam {
                device: dev.id,
                param: second.id.into(),
                value: second.max,
            },
        )
        .unwrap();
        let mut up = preset_of(&dev, "P", &[], "");
        up.params = BTreeMap::from([(first.id.to_string(), first.max)]);
        let dev = p.tracks[0].instrument.clone().unwrap();
        for c in device_commands(&dev, &up).unwrap() {
            apply(&mut p, &c).unwrap();
        }
        let d = p.tracks[0].instrument.as_ref().unwrap();
        assert_eq!(d.params[first.id], first.max);
        assert_eq!(d.params[second.id], second.default);
        up.kind = "synth.fm4".into();
        assert!(device_commands(d, &up).is_err());
    }

    #[test]
    fn templates_builtin_and_user() {
        let dir = tmp("tpl");
        let s = PresetStore::new(&dir);
        let b = builtin_templates();
        assert!(b.len() >= 5);
        for t in &b {
            assert!(!t.project.tracks.is_empty(), "{}", t.name);
            for tr in t
                .project
                .tracks
                .iter()
                .filter(|t| t.kind == TrackKind::Instrument)
            {
                assert!(tr.instrument.is_some(), "{} / {}", t.name, tr.name);
            }
        }
        let (p, _) = project_with_track();
        let t = template_of(&p, "My Start", "Pop", "", &[], false);
        assert!(s.save_template(t.clone(), false).is_ok());
        let mut clash = t.clone();
        clash.name = "house".into();
        assert!(s.save_template(clash, false).is_err());
        assert!(s.rename_template("My Start", "Techno").is_err());
        assert_eq!(s.list_templates().len(), b.len() + 1);
        let got = s.get_template("my start").unwrap();
        assert!(!got.builtin);
        assert_eq!(project_from(&got).name, "My Start");
        assert!(s.get_template("House").unwrap().builtin);
        assert!(s.delete_template("House").is_err());
        s.delete_template("My Start").unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn chains_save_and_refuse_empty() {
        let dir = tmp("chain");
        let s = PresetStore::new(&dir);
        let (p, _) = project_with_track();
        let c = chain_of(&p.tracks[0], "Lead", &["Bright".into()], "Lead");
        s.save_chain(c, false).unwrap();
        assert_eq!(s.list_chains()[0].tags, ["bright"]);
        let mut empty = chain_of(&p.tracks[0], "Empty", &[], "");
        empty.instrument = None;
        empty.effects.clear();
        assert!(s.save_chain(empty, false).is_err());
        s.set_favourite(&FavKey::Chain("Lead".into()), true)
            .unwrap();
        s.rename_chain("lead", "Lead 2").unwrap();
        assert!(s.is_favourite(&FavKey::Chain("Lead 2".into())));
        s.delete_chain("Lead 2").unwrap();
        assert!(s.list_chains().is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }
}
