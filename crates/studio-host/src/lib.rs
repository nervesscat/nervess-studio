//! Third-party plugin hosting: CLAP, VST3 and LV2 plugins as studio instruments and effects.
//!
//! [`scan`] finds plugin files on the search paths and describes the plugins in them, keeping a
//! cached list so only files that changed are loaded again. Every plugin becomes a device kind,
//! `clap:<plugin id>`, `vst3:<class id>` or `lv2:<plugin URI>`, with a [`DeviceInfo`] built from its [`PluginDesc`]
//! (leaked once per kind: the device traits hand out `&'static` infos and the set of plugins is
//! only known at run time). [`create_instrument`] / [`create_effect`] load and activate one; the
//! per-format work lives in [`clap`] and [`vst3`]. Files are described in a scanner subprocess
//! ([`scanner`]); one that crashes it is blocked ([`blocked`], [`unblock_file`]). Running
//! instances register with [`live`], the control side's view of them: main-thread callbacks,
//! restarts after a latency change, parameter edits made in a plugin's own editor, and state.
//! With [`sandbox`] switched on, each plugin runs in a host process of its own instead.

pub mod clap;
#[cfg(feature = "editor")]
pub mod editor;
pub mod live;
pub mod lv2;
pub mod sandbox;
pub mod scan;
pub mod scanner;
mod sidechain;
pub mod state;
pub mod vst3;
pub mod vstpreset;

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock, RwLock};
use studio_device::{DeviceInfo, DeviceRole, Effect, Instrument, ParamInfo, Preset, Unit};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Format {
    Clap,
    Vst3,
    Lv2,
}

impl Format {
    pub const ALL: [Format; 3] = [Format::Clap, Format::Vst3, Format::Lv2];

    /// The kind prefix, before the `:`.
    pub fn prefix(self) -> &'static str {
        match self {
            Format::Clap => "clap",
            Format::Vst3 => "vst3",
            Format::Lv2 => "lv2",
        }
    }

    /// File (CLAP) or bundle (VST3, LV2) extension, without the dot.
    pub fn extension(self) -> &'static str {
        match self {
            Format::Clap => "clap",
            Format::Vst3 => "vst3",
            Format::Lv2 => "lv2",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Format::Clap => "CLAP",
            Format::Vst3 => "VST3",
            Format::Lv2 => "LV2",
        }
    }
}

/// Splits a hosted device kind into its format and plugin id:
/// `clap:org.surge-synth-team.surge-xt` → `(Clap, "org.surge-synth-team.surge-xt")`.
pub fn parse_kind(kind: &str) -> Option<(Format, &str)> {
    let (prefix, id) = kind.split_once(':')?;
    let format = Format::ALL.into_iter().find(|f| f.prefix() == prefix)?;
    (!id.is_empty()).then_some((format, id))
}

pub fn is_hosted_kind(kind: &str) -> bool {
    parse_kind(kind).is_some()
}

/// One parameter of a plugin, as read at scan time. Values are in the units of `unit`: CLAP
/// plain values, VST3 normalised 0..1 unless the plugin gives a step count.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ParamDesc {
    /// The plugin's parameter id as a decimal string (CLAP `clap_id`, VST3 `ParamID`): stable
    /// across versions of a plugin, so it is what projects save.
    pub id: String,
    pub name: String,
    pub min: f32,
    pub max: f32,
    pub default: f32,
    pub unit: Unit,
    #[serde(default)]
    pub choices: Vec<String>,
    /// The plugin's module/unit path, e.g. "Osc 1".
    #[serde(default)]
    pub group: String,
}

/// A plugin found by the scanner: enough to list it in the browser and load it again.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PluginDesc {
    pub format: Format,
    /// CLAP plugin id, or VST3 class id (32 hex digits).
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub vendor: String,
    #[serde(default)]
    pub version: String,
    pub role: DeviceRole,
    /// Browser category from the plugin's features / subcategories, e.g. "Synth", "Reverb".
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub description: String,
    /// The `.clap` file or `.vst3` bundle it lives in.
    pub path: PathBuf,
    #[serde(default)]
    pub params: Vec<ParamDesc>,
    /// Presets the plugin ships as parameter values (LV2 `pset:Preset`), in studio units.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub presets: Vec<PresetDesc>,
}

/// A plugin preset as parameter values (params by id, studio units).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PresetDesc {
    pub name: String,
    pub params: Vec<(String, f32)>,
}

impl PluginDesc {
    pub fn kind(&self) -> String {
        format!("{}:{}", self.format.prefix(), self.id)
    }
}

fn leak(s: &str) -> &'static str {
    Box::leak(s.to_owned().into_boxed_str())
}

/// Builds the device info of a plugin and leaks it. The registry calls it once per kind (again
/// only when a rescan changes the description), so the leak is bounded by the plugins installed.
pub fn leak_info(d: &PluginDesc) -> &'static DeviceInfo {
    let params: Vec<ParamInfo> = d
        .params
        .iter()
        .map(|p| {
            let choices: Vec<&'static str> = p.choices.iter().map(|c| leak(c)).collect();
            ParamInfo {
                id: leak(&p.id),
                name: leak(&p.name),
                min: p.min,
                max: p.max,
                default: p.default.clamp(p.min.min(p.max), p.max.max(p.min)),
                unit: p.unit,
                choices: Box::leak(choices.into_boxed_slice()),
                group: leak(&p.group),
            }
        })
        .collect();
    let description = if d.description.is_empty() {
        let by = if d.vendor.is_empty() {
            String::new()
        } else {
            format!(" by {}", d.vendor)
        };
        format!("{} plugin{by}.", d.format.label())
    } else {
        d.description.clone()
    };
    let category = if d.category.is_empty() {
        d.format.label()
    } else {
        &d.category
    };
    Box::leak(Box::new(DeviceInfo {
        kind: leak(&d.kind()),
        name: leak(&d.name),
        role: d.role,
        category: leak(category),
        description: leak(&description),
        params: Box::leak(params.into_boxed_slice()),
    }))
}

/// Leaks a plugin's presets as device presets (bounded like [`leak_info`]).
pub fn leak_presets(d: &PluginDesc) -> &'static [Preset] {
    let presets: Vec<Preset> = d
        .presets
        .iter()
        .map(|p| {
            let params: Vec<(&'static str, f32)> =
                p.params.iter().map(|(id, v)| (leak(id), *v)).collect();
            Preset {
                name: leak(&p.name),
                tags: &[],
                params: Box::leak(params.into_boxed_slice()),
            }
        })
        .collect();
    Box::leak(presets.into_boxed_slice())
}

struct Entry {
    desc: PluginDesc,
    info: &'static DeviceInfo,
    presets: &'static [Preset],
}

static REGISTRY: OnceLock<RwLock<Vec<Entry>>> = OnceLock::new();
/// Kinds that failed to load, so the engine's syncs do not retry them until a rescan.
static FAILED: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();

/// Counts the changes to the registry, so whoever keeps a list of devices knows to read it again.
static VERSION: AtomicU64 = AtomicU64::new(0);

/// A number that changes whenever the known plugins do (a rescan, a block, a saved preset).
pub fn version() -> u64 {
    VERSION.load(Ordering::Acquire)
}

/// Set to anything to skip plugin scanning entirely (tests, safe mode after a plugin crash).
pub const NO_PLUGINS_ENV: &str = "NERVESS_STUDIO_NO_PLUGINS";

fn registry() -> &'static RwLock<Vec<Entry>> {
    REGISTRY.get_or_init(|| {
        // Unit tests fill the registry themselves and never touch the machine's plugins.
        let plugins = if cfg!(test) || std::env::var_os(NO_PLUGINS_ENV).is_some() {
            Vec::new()
        } else {
            scan::load_or_scan()
        };
        RwLock::new(entries(plugins, &[]))
    })
}

fn failed() -> &'static Mutex<HashMap<String, String>> {
    FAILED.get_or_init(Default::default)
}

/// Pairs descriptions with infos, reusing the old info of an unchanged plugin.
fn entries(plugins: Vec<PluginDesc>, old: &[Entry]) -> Vec<Entry> {
    let mut out: Vec<Entry> = Vec::with_capacity(plugins.len());
    for desc in plugins {
        let kind = desc.kind();
        if out.iter().any(|e| e.info.kind == kind) {
            continue;
        }
        let (info, mut presets) = match old.iter().find(|e| e.desc == desc) {
            Some(e) => (e.info, e.presets),
            None => (leak_info(&desc), leak_presets(&desc)),
        };
        if desc.format == Format::Lv2 {
            // User presets live outside the plugin's bundle and change without it: read them
            // on every rebuild.
            let user = lv2::user_presets::presets_for(&desc);
            if !user.is_empty() {
                let mut all = desc.clone();
                all.presets.extend(
                    user.into_iter()
                        .filter(|u| !desc.presets.iter().any(|p| p.name == u.name)),
                );
                presets = leak_presets(&all);
            }
        }
        out.push(Entry {
            desc,
            info,
            presets,
        });
    }
    out
}

/// Every hosted plugin known (from the cache, scanning on first use).
pub fn plugins() -> Vec<PluginDesc> {
    let r = registry().read().unwrap();
    r.iter().map(|e| e.desc.clone()).collect()
}

/// Device infos of every hosted plugin, for the engine's device list.
pub fn infos() -> Vec<&'static DeviceInfo> {
    let r = registry().read().unwrap();
    r.iter().map(|e| e.info).collect()
}

/// The presets a hosted plugin ships (none for kinds that are not installed plugins).
pub fn presets(kind: &str) -> &'static [Preset] {
    if parse_kind(kind).is_none() {
        return &[];
    }
    let r = registry().read().unwrap();
    r.iter()
        .find(|e| e.info.kind == kind)
        .map_or(&[], |e| e.presets)
}

pub fn info(kind: &str) -> Option<&'static DeviceInfo> {
    lookup(kind).map(|(_, info)| info)
}

pub fn plugin(kind: &str) -> Option<PluginDesc> {
    lookup(kind).map(|(desc, _)| desc)
}

fn lookup(kind: &str) -> Option<(PluginDesc, &'static DeviceInfo)> {
    parse_kind(kind)?;
    let r = registry().read().unwrap();
    r.iter()
        .find(|e| e.info.kind == kind)
        .map(|e| (e.desc.clone(), e.info))
}

/// Replaces the registry's plugins (keeping infos of unchanged ones) and forgets load failures.
pub fn set_plugins(plugins: Vec<PluginDesc>) {
    let mut r = registry().write().unwrap();
    let old = std::mem::take(&mut *r);
    *r = entries(plugins, &old);
    failed().lock().unwrap().clear();
    VERSION.fetch_add(1, Ordering::AcqRel);
}

/// Reads the plugins' presets again (after a user preset was saved), keeping everything else.
pub fn refresh_presets() {
    let mut r = registry().write().unwrap();
    let old = std::mem::take(&mut *r);
    let plugins = old.iter().map(|e| e.desc.clone()).collect();
    // Entries are reused only for unchanged descriptions; presets are re-read for LV2.
    *r = entries(plugins, &old);
    VERSION.fetch_add(1, Ordering::AcqRel);
}

/// Scans the search paths again (loading only files that changed), updates the cache and the
/// registry, and returns the plugins found (none when plugins are switched off, see
/// [`NO_PLUGINS_ENV`]).
pub fn rescan() -> Vec<PluginDesc> {
    let plugins = if std::env::var_os(NO_PLUGINS_ENV).is_some() {
        Vec::new()
    } else {
        scan::load_or_scan()
    };
    set_plugins(plugins.clone());
    plugins
}

/// Plugin files the studio will not load: blocked by the user, or crashed the scanner.
pub fn blocked() -> Vec<scan::Blocked> {
    scan::load_cache().blocked()
}

/// Blocks a plugin file or bundle (its plugins disappear from the device list) and rescans.
pub fn block_file(path: &std::path::Path) -> Vec<PluginDesc> {
    scan::edit_cache(|c| c.block(path));
    rescan()
}

/// Lifts a block so the file is scanned again (in the scanner, so a plugin that still crashes
/// is blocked again), and rescans. Returns whether the file was blocked.
pub fn unblock_file(path: &std::path::Path) -> bool {
    let was = scan::edit_cache(|c| c.unblock(path));
    rescan();
    was
}

/// Why a hosted kind failed to load, if it did since the last rescan.
pub fn load_error(kind: &str) -> Option<String> {
    failed().lock().unwrap().get(kind).cloned()
}

fn create<T>(
    kind: &str,
    role: DeviceRole,
    make: impl FnOnce(&PluginDesc, &'static DeviceInfo) -> Result<T, String>,
) -> Result<T, String> {
    let (format, _) = parse_kind(kind).ok_or_else(|| format!("{kind} is not a plugin kind"))?;
    if let Some(e) = load_error(kind) {
        return Err(e);
    }
    let result = match lookup(kind) {
        None => Err(format!("{} plugin {kind} is not installed", format.label())),
        Some((desc, _)) if desc.role != role => Err(format!(
            "{} is an {}, not an {}",
            desc.name,
            role_name(desc.role),
            role_name(role)
        )),
        Some((desc, info)) => make(&desc, info),
    };
    if let Err(e) = &result {
        failed().lock().unwrap().insert(kind.to_string(), e.clone());
    }
    result
}

fn role_name(r: DeviceRole) -> &'static str {
    match r {
        DeviceRole::Instrument => "instrument",
        DeviceRole::Effect => "effect",
    }
}

/// Loads and activates a hosted instrument. Allocates and may block (it loads a library): call it
/// off the audio thread, as the engine's `sync` does. Drop it off the audio thread too.
pub fn create_instrument(kind: &str, sample_rate: f32) -> Result<Box<dyn Instrument>, String> {
    create_instrument_tagged(kind, sample_rate, 0)
}

/// As [`create_instrument`], registering the instance with the control side ([`live`]) under
/// `tag`, the project's device id, so its edits and state can be told apart.
pub fn create_instrument_tagged(
    kind: &str,
    sample_rate: f32,
    tag: u64,
) -> Result<Box<dyn Instrument>, String> {
    if sandbox::enabled_for(kind) {
        return create(kind, DeviceRole::Instrument, |desc, info| {
            sandbox::instrument(info, Some(desc.clone()), sample_rate, tag)
        });
    }
    create_instrument_local(kind, sample_rate, tag)
}

/// As [`create_instrument_tagged`], always in this process (what a plugin host runs).
pub fn create_instrument_local(
    kind: &str,
    sample_rate: f32,
    tag: u64,
) -> Result<Box<dyn Instrument>, String> {
    create(kind, DeviceRole::Instrument, |desc, info| {
        match desc.format {
            Format::Clap => clap::instrument(desc, info, sample_rate, tag),
            Format::Vst3 => vst3::instrument(desc, info, sample_rate, tag),
            Format::Lv2 => lv2::instrument(desc, info, sample_rate, tag),
        }
    })
}

/// Loads and activates a hosted effect (see [`create_instrument`]).
pub fn create_effect(kind: &str, sample_rate: f32) -> Result<Box<dyn Effect>, String> {
    create_effect_tagged(kind, sample_rate, 0)
}

/// As [`create_effect`], under a tag (see [`create_instrument_tagged`]).
pub fn create_effect_tagged(
    kind: &str,
    sample_rate: f32,
    tag: u64,
) -> Result<Box<dyn Effect>, String> {
    if sandbox::enabled_for(kind) {
        return create(kind, DeviceRole::Effect, |desc, info| {
            sandbox::effect(info, Some(desc.clone()), sample_rate, tag)
        });
    }
    create_effect_local(kind, sample_rate, tag)
}

/// As [`create_effect_tagged`], always in this process (what a plugin host runs).
pub fn create_effect_local(
    kind: &str,
    sample_rate: f32,
    tag: u64,
) -> Result<Box<dyn Effect>, String> {
    create(kind, DeviceRole::Effect, |desc, info| match desc.format {
        Format::Clap => clap::effect(desc, info, sample_rate, tag),
        Format::Vst3 => vst3::effect(desc, info, sample_rate, tag),
        Format::Lv2 => lv2::effect(desc, info, sample_rate, tag),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn desc(format: Format, id: &str, role: DeviceRole) -> PluginDesc {
        PluginDesc {
            format,
            id: id.into(),
            name: format!("Test {id}"),
            vendor: "Acme".into(),
            version: "1.0".into(),
            role,
            category: String::new(),
            description: String::new(),
            path: PathBuf::from("/nowhere"),
            params: vec![
                ParamDesc {
                    id: "7".into(),
                    name: "Cutoff".into(),
                    min: 20.0,
                    max: 20000.0,
                    default: 99999.0,
                    unit: Unit::Generic,
                    choices: vec![],
                    group: "Filter".into(),
                },
                ParamDesc {
                    id: "8".into(),
                    name: "Mode".into(),
                    min: 0.0,
                    max: 2.0,
                    default: 1.0,
                    unit: Unit::Choice,
                    choices: vec!["LP".into(), "BP".into(), "HP".into()],
                    group: String::new(),
                },
            ],
            presets: vec![PresetDesc {
                name: "Bright".into(),
                params: vec![("7".into(), 12000.0)],
            }],
        }
    }

    #[test]
    fn parses_kinds() {
        assert_eq!(
            parse_kind("clap:com.acme.synth"),
            Some((Format::Clap, "com.acme.synth"))
        );
        assert_eq!(
            parse_kind("vst3:0123456789ABCDEF0123456789ABCDEF"),
            Some((Format::Vst3, "0123456789ABCDEF0123456789ABCDEF"))
        );
        assert_eq!(parse_kind("synth.basic"), None);
        assert_eq!(parse_kind("clap:"), None);
        assert_eq!(parse_kind("au:x"), None);
        assert_eq!(
            parse_kind("lv2:http://lv2plug.in/plugins/eg-amp"),
            Some((Format::Lv2, "http://lv2plug.in/plugins/eg-amp"))
        );
    }

    #[test]
    fn info_mirrors_the_description() {
        let d = desc(Format::Clap, "com.acme.synth", DeviceRole::Instrument);
        let info = leak_info(&d);
        assert_eq!(info.kind, "clap:com.acme.synth");
        assert_eq!(info.name, "Test com.acme.synth");
        assert_eq!(info.category, "CLAP");
        assert_eq!(info.description, "CLAP plugin by Acme.");
        assert_eq!(info.params.len(), 2);
        assert_eq!(info.params[0].id, "7");
        assert_eq!(info.params[0].group, "Filter");
        // Out-of-range defaults are clamped so the UI's knobs stay sane.
        assert_eq!(info.params[0].default, 20000.0);
        assert_eq!(info.params[1].choices, &["LP", "BP", "HP"]);
    }

    #[test]
    fn registry_reuses_infos_and_rejects_wrong_roles() {
        let synth = desc(Format::Clap, "com.acme.synth", DeviceRole::Instrument);
        let fx = desc(Format::Vst3, "ABCDEF", DeviceRole::Effect);
        set_plugins(vec![synth.clone(), fx.clone(), synth.clone()]);
        assert_eq!(plugins().len(), 2, "duplicate kinds are dropped");
        let a = info("clap:com.acme.synth").unwrap();
        set_plugins(vec![synth, fx]);
        let b = info("clap:com.acme.synth").unwrap();
        assert!(std::ptr::eq(a, b), "an unchanged plugin keeps its info");
        let p = presets("clap:com.acme.synth");
        assert_eq!(p.len(), 1);
        assert_eq!((p[0].name, p[0].params), ("Bright", &[("7", 12000.0)][..]));
        assert!(presets("synth.basic").is_empty());

        let e = create_effect("clap:com.acme.synth", 48_000.0)
            .err()
            .unwrap();
        assert!(e.contains("not an effect"), "{e}");
        let e = create_instrument("clap:not.installed", 48_000.0)
            .err()
            .unwrap();
        assert!(e.contains("not installed"), "{e}");
        assert!(load_error("clap:not.installed").is_some());
        assert!(create_instrument("synth.basic", 48_000.0).is_err());
    }
}
