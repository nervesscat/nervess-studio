//! LV2 hosting: describing the plugins of a `.lv2` bundle from its Turtle files ([`ttl`], no
//! lilv needed), and running one as a studio device ([`processor`]).
//!
//! A bundle is a folder with a `manifest.ttl` naming its plugins, their binaries and the files
//! describing them (`rdfs:seeAlso`). Plugins are device kinds `lv2:<plugin URI>`. Parameters are
//! the control input ports, by symbol (what projects save). The host gives plugins the URID
//! map/unmap, options (block lengths, sample rate), bounded block lengths and a worker
//! (`worker:schedule`, its jobs run on the control side's idle); MIDI goes to the first atom
//! input that takes `midi:MidiEvent`; state goes through `state:interface`. A plugin that
//! requires any other feature is left out of the scan, with the reason.

mod ffi;
mod processor;
pub mod ttl;
mod urid;
pub mod user_presets;
mod worker;

use crate::{Format, ParamDesc, PluginDesc, PresetDesc};
use std::path::{Path, PathBuf};
use studio_device::{DeviceInfo, DeviceRole, Effect, Instrument, Unit};
use ttl::{file_iri, iri_path, Graph, Node, RDF_TYPE};

pub(crate) const LV2: &str = "http://lv2plug.in/ns/lv2core#";
const ATOM: &str = "http://lv2plug.in/ns/ext/atom#";
const MIDI_EVENT: &str = "http://lv2plug.in/ns/ext/midi#MidiEvent";
const DOAP: &str = "http://usefulinc.com/ns/doap#";
const FOAF: &str = "http://xmlns.com/foaf/0.1/";
const RDFS: &str = "http://www.w3.org/2000/01/rdf-schema#";
const UNITS: &str = "http://lv2plug.in/ns/extensions/units#";
const PORT_PROPS: &str = "http://lv2plug.in/ns/ext/port-props#";
const PSET: &str = "http://lv2plug.in/ns/ext/presets#";
const PORT_GROUPS: &str = "http://lv2plug.in/ns/ext/port-groups#";

/// Features a plugin may require: what the host gives, plus properties that ask nothing of it.
const SUPPORTED_FEATURES: &[&str] = &[
    "http://lv2plug.in/ns/ext/urid#map",
    "http://lv2plug.in/ns/ext/urid#unmap",
    "http://lv2plug.in/ns/ext/options#options",
    "http://lv2plug.in/ns/ext/buf-size#boundedBlockLength",
    "http://lv2plug.in/ns/ext/worker#schedule",
    "http://lv2plug.in/ns/lv2core#hardRTCapable",
    "http://lv2plug.in/ns/lv2core#isLive",
    "http://lv2plug.in/ns/lv2core#inPlaceBroken",
];

/// LV2 plugin class → browser category, first match wins.
const CATEGORIES: &[(&str, &str)] = &[
    ("InstrumentPlugin", "Synth"),
    ("OscillatorPlugin", "Synth"),
    ("ReverbPlugin", "Reverb"),
    ("DelayPlugin", "Delay"),
    ("ChorusPlugin", "Modulation"),
    ("FlangerPlugin", "Modulation"),
    ("PhaserPlugin", "Modulation"),
    ("ModulatorPlugin", "Modulation"),
    ("CompressorPlugin", "Dynamics"),
    ("LimiterPlugin", "Dynamics"),
    ("ExpanderPlugin", "Dynamics"),
    ("GatePlugin", "Dynamics"),
    ("DynamicsPlugin", "Dynamics"),
    ("ParaEQPlugin", "EQ"),
    ("MultiEQPlugin", "EQ"),
    ("EQPlugin", "EQ"),
    ("LowpassPlugin", "Filter"),
    ("HighpassPlugin", "Filter"),
    ("BandpassPlugin", "Filter"),
    ("CombPlugin", "Filter"),
    ("AllpassPlugin", "Filter"),
    ("FilterPlugin", "Filter"),
    ("DistortionPlugin", "Distortion"),
    ("WaveshaperPlugin", "Distortion"),
    ("SimulatorPlugin", "Distortion"),
    ("PitchPlugin", "Pitch"),
    ("SpatialPlugin", "Spatial"),
    ("SpectralPlugin", "Spectral"),
    ("AnalyserPlugin", "Analyzer"),
    ("AmplifierPlugin", "Utility"),
    ("MixerPlugin", "Utility"),
    ("UtilityPlugin", "Utility"),
    ("ConverterPlugin", "Utility"),
];

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum PortKind {
    Audio,
    Control,
    /// An atom sequence; `midi` when it takes or gives MIDI events.
    Atom {
        midi: bool,
    },
    Cv,
    Other,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PortSpec {
    pub index: u32,
    pub symbol: String,
    pub name: String,
    pub kind: PortKind,
    pub input: bool,
    pub default: f32,
    pub min: f32,
    pub max: f32,
    pub toggled: bool,
    /// Scale points of an enumeration, by value.
    pub choices: Vec<(f32, String)>,
    pub unit: Unit,
    /// Reports the plugin's latency (a control output).
    pub latency: bool,
    /// Not a parameter: a designated port (enabled, free-wheeling, sample rate) or hidden.
    pub hidden: bool,
    /// Its designation, e.g. `lv2:enabled`, for the host to set.
    pub designation: Option<String>,
    /// Smallest atom buffer the port wants, in bytes.
    pub min_size: usize,
    /// An audio input that is not signal: a sidechain or a CV input (by property or name).
    pub side: bool,
    /// An atom input that takes `time:Position` (the transport: tempo, bar, beat, playing).
    pub time: bool,
}

impl PortSpec {
    pub fn is_param(&self) -> bool {
        self.kind == PortKind::Control && self.input && !self.hidden
    }

    /// The parameter as the studio shows it.
    pub fn param(&self) -> ParamDesc {
        let (min, max, default, unit, choices) = if self.toggled {
            (
                0.0,
                1.0,
                (self.default > 0.0) as u8 as f32,
                Unit::Toggle,
                Vec::new(),
            )
        } else if self.choices.len() >= 2 {
            let n = self.choices.len();
            let default = self
                .choices
                .iter()
                .enumerate()
                .min_by(|a, b| {
                    (a.1 .0 - self.default)
                        .abs()
                        .total_cmp(&(b.1 .0 - self.default).abs())
                })
                .map_or(0, |(i, _)| i);
            let labels = self.choices.iter().map(|c| c.1.clone()).collect();
            ((0.0), (n - 1) as f32, default as f32, Unit::Choice, labels)
        } else {
            (self.min, self.max, self.default, self.unit, Vec::new())
        };
        ParamDesc {
            id: self.symbol.clone(),
            name: self.name.clone(),
            min,
            max,
            default,
            unit,
            choices,
            group: String::new(),
        }
    }

    /// The studio value for a port value (the inverse of [`PortSpec::port_value`]).
    pub fn studio_value(&self, port: f32) -> f32 {
        if self.toggled {
            (port > 0.0) as u8 as f32
        } else if self.choices.len() >= 2 {
            self.choices
                .iter()
                .enumerate()
                .min_by(|a, b| (a.1 .0 - port).abs().total_cmp(&(b.1 .0 - port).abs()))
                .map_or(0.0, |(i, _)| i as f32)
        } else {
            port.clamp(self.min, self.max)
        }
    }

    /// The port value for a studio value: an enumeration's index becomes its scale point.
    pub fn port_value(&self, studio: f32) -> f32 {
        if self.toggled {
            if studio >= 0.5 {
                1.0
            } else {
                0.0
            }
        } else if self.choices.len() >= 2 {
            let i = (studio.round().max(0.0) as usize).min(self.choices.len() - 1);
            self.choices[i].0
        } else {
            studio
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PluginSpec {
    pub uri: String,
    pub name: String,
    pub vendor: String,
    pub version: String,
    pub description: String,
    pub category: String,
    pub role: Option<DeviceRole>,
    pub binary: PathBuf,
    pub bundle: PathBuf,
    pub ports: Vec<PortSpec>,
    /// Required features the host does not have.
    pub missing: Vec<String>,
    /// The bundle's presets for this plugin, sorted by name.
    pub presets: Vec<PresetDesc>,
}

impl PluginSpec {
    /// The left and right main audio ports of one direction, as positions among that
    /// direction's audio ports: port-group designations when given, else the first two that are
    /// not sidechain or CV inputs. One port means mono (`[Some(i), None]`).
    pub fn main_audio(&self, input: bool) -> [Option<usize>; 2] {
        let ports: Vec<&PortSpec> = self.audio(input).collect();
        let designated = |d: &str| {
            ports
                .iter()
                .position(|p| p.designation.as_deref() == Some(&format!("{PORT_GROUPS}{d}")))
        };
        if let Some(l) = designated("left") {
            return [Some(l), designated("right")];
        }
        if let Some(c) = designated("center") {
            return [Some(c), None];
        }
        let mut main = ports
            .iter()
            .enumerate()
            .filter(|(_, p)| !p.side)
            .map(|(i, _)| i);
        [main.next(), main.next()]
    }

    /// Sidechain inputs (left, then right if there is one), as positions among the audio
    /// inputs: inputs marked as sidechains or named so, that are not main inputs.
    pub fn sidechain(&self) -> Vec<usize> {
        let main = self.main_audio(true);
        self.audio(true)
            .enumerate()
            .filter(|(i, p)| p.side && !main.contains(&Some(*i)))
            .map(|(i, _)| i)
            .take(2)
            .collect()
    }

    pub fn audio(&self, input: bool) -> impl Iterator<Item = &PortSpec> {
        self.ports
            .iter()
            .filter(move |p| p.kind == PortKind::Audio && p.input == input)
    }

    fn desc(&self) -> Option<PluginDesc> {
        Some(PluginDesc {
            format: Format::Lv2,
            id: self.uri.clone(),
            name: self.name.clone(),
            vendor: self.vendor.clone(),
            version: self.version.clone(),
            role: self.role?,
            category: self.category.clone(),
            description: self.description.clone(),
            path: self.bundle.clone(),
            params: self
                .ports
                .iter()
                .filter(|p| p.is_param())
                .map(PortSpec::param)
                .collect(),
            presets: self.presets.clone(),
        })
    }
}

/// Reads a bundle's manifest and every file it points to into one graph.
fn read_bundle(bundle: &Path) -> Result<Graph, String> {
    let manifest = bundle.join("manifest.ttl");
    let text =
        std::fs::read_to_string(&manifest).map_err(|e| format!("{}: {e}", manifest.display()))?;
    let mut g = Graph::default();
    g.parse(&text, &file_iri(&manifest))
        .map_err(|e| format!("manifest.ttl: {e}"))?;
    let see_also = format!("{RDFS}seeAlso");
    let mut read = std::collections::HashSet::from([manifest.clone()]);
    // Files named by `rdfs:seeAlso` in the manifest (and in those files) inside the bundle,
    // looking only at the triples each pass added.
    let mut from = 0;
    loop {
        let more: Vec<PathBuf> = g.triples[from..]
            .iter()
            .filter(|t| t.predicate == see_also)
            .filter_map(|t| t.object.iri().and_then(iri_path))
            .filter(|p| p.starts_with(bundle))
            .collect();
        from = g.triples.len();
        let mut any = false;
        for path in more {
            if !read.insert(path.clone()) {
                continue;
            }
            any = true;
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            g.parse(&text, &file_iri(&path))
                .map_err(|e| format!("{name}: {e}"))?;
        }
        if !any {
            break;
        }
    }
    Ok(g)
}

fn is(g: &Graph, s: &Node, class: &str) -> bool {
    g.has(s, RDF_TYPE, &Node::Iri(class.to_string()))
}

fn number(g: &Graph, s: &Node, p: &str) -> Option<f32> {
    g.object(s, p).and_then(Node::number).map(|v| v as f32)
}

fn unit_of(g: &Graph, port: &Node) -> Unit {
    let Some(u) = g.object(port, &format!("{UNITS}unit")).and_then(Node::iri) else {
        return Unit::Generic;
    };
    match u.strip_prefix(UNITS).unwrap_or("") {
        "db" => Unit::Db,
        "hz" => Unit::Hz,
        "ms" => Unit::Ms,
        "s" => Unit::Seconds,
        "semitone12TET" => Unit::Semitones,
        "cent" => Unit::Cents,
        "bpm" => Unit::Bpm,
        _ => Unit::Generic,
    }
}

fn port(g: &Graph, node: &Node) -> Option<PortSpec> {
    let lv2 = |s: &str| format!("{LV2}{s}");
    let index = g.object(node, &lv2("index"))?.number()? as u32;
    let symbol = g.text(node, &lv2("symbol"))?;
    let name = g.text(node, &lv2("name")).unwrap_or_else(|| symbol.clone());
    let input = is(g, node, &lv2("InputPort"));
    let kind = if is(g, node, &lv2("AudioPort")) {
        PortKind::Audio
    } else if is(g, node, &lv2("ControlPort")) {
        PortKind::Control
    } else if is(g, node, &lv2("CVPort")) {
        PortKind::Cv
    } else if is(g, node, &format!("{ATOM}AtomPort")) {
        let midi = g
            .objects(node, &format!("{ATOM}supports"))
            .any(|o| o.iri() == Some(MIDI_EVENT));
        PortKind::Atom { midi }
    } else {
        PortKind::Other
    };
    let has_prop = |p: &str| {
        g.objects(node, &lv2("portProperty"))
            .any(|o| o.iri() == Some(p))
    };
    let designation = g
        .object(node, &lv2("designation"))
        .and_then(Node::iri)
        .map(str::to_string);
    let latency = !input
        && (has_prop(&lv2("reportsLatency")) || designation.as_deref() == Some(&lv2("latency")));
    let hidden = designation.is_some() || has_prop(&format!("{PORT_PROPS}notOnGUI"));
    let min = number(g, node, &lv2("minimum")).unwrap_or(0.0);
    let max = number(g, node, &lv2("maximum")).unwrap_or(1.0).max(min);
    let default = number(g, node, &lv2("default"))
        .unwrap_or(min)
        .clamp(min, max);
    let mut choices: Vec<(f32, String)> = if has_prop(&lv2("enumeration")) {
        g.objects(node, &lv2("scalePoint"))
            .filter_map(|sp| {
                let v = number(g, sp, "http://www.w3.org/1999/02/22-rdf-syntax-ns#value")?;
                let label = g
                    .text(sp, &format!("{RDFS}label"))
                    .unwrap_or_else(|| v.to_string());
                Some((v, label))
            })
            .collect()
    } else {
        Vec::new()
    };
    choices.sort_by(|a, b| a.0.total_cmp(&b.0));
    choices.dedup_by(|a, b| a.0 == b.0);
    let time = input
        && matches!(kind, PortKind::Atom { .. })
        && g.objects(node, &format!("{ATOM}supports"))
            .any(|o| o.iri() == Some("http://lv2plug.in/ns/ext/time#Position"));
    let min_size = g
        .object(node, "http://lv2plug.in/ns/ext/resize-port#minimumSize")
        .and_then(Node::number)
        .map_or(0, |v| v.max(0.0) as usize);
    let side = input
        && kind == PortKind::Audio
        && (has_prop(&lv2("isSideChain"))
            || [&symbol, &name].iter().any(|t| {
                t.to_ascii_lowercase()
                    .split(|c: char| !c.is_ascii_alphanumeric())
                    .any(|w| matches!(w, "cv" | "sidechain" | "sc"))
            }));
    Some(PortSpec {
        time,
        side,
        index,
        symbol,
        name,
        kind,
        input,
        default,
        min,
        max,
        toggled: has_prop(&lv2("toggled")),
        choices,
        unit: unit_of(g, node),
        latency,
        hidden,
        designation,
        min_size,
    })
}

/// The maintainer's name, from the plugin or its project.
fn vendor(g: &Graph, plugin: &Node) -> String {
    let project = g.object(plugin, &format!("{LV2}project")).cloned();
    for s in [Some(plugin.clone()), project].into_iter().flatten() {
        for p in ["maintainer", "developer"] {
            for m in g.objects(&s, &format!("{DOAP}{p}")) {
                if let Some(n) = g.text(m, &format!("{FOAF}name")) {
                    return n;
                }
            }
        }
    }
    String::new()
}

/// The `pset:Preset`s that apply to `plugin`, as studio parameter values.
fn presets(g: &Graph, plugin: &Node, ports: &[PortSpec]) -> Vec<PresetDesc> {
    let preset_class = Node::Iri(format!("{PSET}Preset"));
    let mut out: Vec<PresetDesc> = g
        .subjects(&format!("{LV2}appliesTo"), plugin)
        .filter(|p| g.has(p, RDF_TYPE, &preset_class))
        .filter_map(|p| {
            let name = g.text(p, &format!("{RDFS}label")).or_else(|| {
                p.iri()
                    .map(|i| i.rsplit(['/', '#']).next().unwrap_or(i).into())
            })?;
            let params: Vec<(String, f32)> = g
                .objects(p, &format!("{LV2}port"))
                .filter_map(|port| {
                    let symbol = g.text(port, &format!("{LV2}symbol"))?;
                    let value = g.object(port, &format!("{PSET}value"))?.number()? as f32;
                    let spec = ports.iter().find(|s| s.symbol == symbol && s.is_param())?;
                    Some((symbol, spec.studio_value(value)))
                })
                .collect();
            (!params.is_empty()).then_some(PresetDesc { name, params })
        })
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out.dedup_by(|a, b| a.name == b.name);
    out
}

fn spec(g: &Graph, plugin: &Node, bundle: &Path) -> Result<PluginSpec, String> {
    let uri = plugin.iri().ok_or("plugin without a URI")?.to_string();
    let binary = g
        .object(plugin, &format!("{LV2}binary"))
        .and_then(Node::iri)
        .and_then(iri_path)
        .ok_or_else(|| format!("{uri} names no binary"))?;
    let mut ports: Vec<PortSpec> = g
        .objects(plugin, &format!("{LV2}port"))
        .filter_map(|p| port(g, p))
        .collect();
    ports.sort_by_key(|p| p.index);
    ports.dedup_by_key(|p| p.index);
    let name = g
        .text(plugin, &format!("{DOAP}name"))
        .unwrap_or_else(|| uri.rsplit(['/', '#']).next().unwrap_or(&uri).to_string());
    let class = |c: &str| is(g, plugin, &format!("{LV2}{c}"));
    let category = CATEGORIES
        .iter()
        .find(|(c, _)| class(c))
        .map(|(_, n)| n.to_string())
        .unwrap_or_default();
    let audio_in = ports
        .iter()
        .filter(|p| p.kind == PortKind::Audio && p.input)
        .count();
    let audio_out = ports
        .iter()
        .filter(|p| p.kind == PortKind::Audio && !p.input)
        .count();
    let midi_in = ports
        .iter()
        .any(|p| p.input && p.kind == PortKind::Atom { midi: true });
    let role = if audio_out == 0 {
        None
    } else if class("InstrumentPlugin") || (midi_in && audio_in == 0) {
        Some(DeviceRole::Instrument)
    } else if audio_in > 0 {
        Some(DeviceRole::Effect)
    } else {
        None
    };
    let missing = g
        .objects(plugin, &format!("{LV2}requiredFeature"))
        .filter_map(Node::iri)
        .filter(|f| !SUPPORTED_FEATURES.contains(f))
        .map(str::to_string)
        .collect();
    let minor = number(g, plugin, &format!("{LV2}minorVersion"));
    let micro = number(g, plugin, &format!("{LV2}microVersion"));
    let version = match (minor, micro) {
        (Some(a), Some(b)) => format!("0.{}.{}", a as u32, b as u32),
        (Some(a), None) => format!("0.{}", a as u32),
        _ => String::new(),
    };
    Ok(PluginSpec {
        presets: presets(g, plugin, &ports),
        description: g
            .text(plugin, &format!("{RDFS}comment"))
            .unwrap_or_default(),
        vendor: vendor(g, plugin),
        uri,
        name,
        version,
        category,
        role,
        binary,
        bundle: bundle.to_path_buf(),
        ports,
        missing,
    })
}

/// Every plugin a bundle declares.
pub(crate) fn specs(bundle: &Path) -> Result<Vec<PluginSpec>, String> {
    let g = read_bundle(bundle)?;
    let plugin_class = Node::Iri(format!("{LV2}Plugin"));
    let mut plugins: Vec<Node> = Vec::new();
    for p in g.subjects(RDF_TYPE, &plugin_class) {
        if !plugins.contains(p) {
            plugins.push(p.clone());
        }
    }
    // A plugin that cannot be described (no binary, say) is left out; the bundle fails only
    // when none of its plugins can be.
    let (mut ok, mut errors) = (Vec::new(), Vec::new());
    for p in plugins.iter().filter(|p| p.iri().is_some()) {
        match spec(&g, p, bundle) {
            Ok(s) => ok.push(s),
            Err(e) => {
                eprintln!("{}: {e}", bundle.display());
                errors.push(e);
            }
        }
    }
    if ok.is_empty() && !errors.is_empty() {
        return Err(errors.join("; "));
    }
    Ok(ok)
}

/// The plugins of a `.lv2` bundle the studio can run.
pub fn describe(bundle: &Path) -> Result<Vec<PluginDesc>, String> {
    let mut out = Vec::new();
    let mut lacking = Vec::new();
    for s in specs(bundle)? {
        if !s.missing.is_empty() {
            let why = format!(
                "{} needs {}, which this host lacks",
                s.name,
                s.missing.join(", ")
            );
            eprintln!("{}: {why}", bundle.display());
            lacking.push(why);
            continue;
        }
        out.extend(s.desc());
    }
    // A bundle with nothing the studio can run says why, so the scan lists it as failed
    // instead of it silently not being there.
    if out.is_empty() && !lacking.is_empty() {
        return Err(lacking.join("; "));
    }
    Ok(out)
}

/// Bundles read for instantiation, by path, with the bundle's modification time: big bundles
/// (lsp-plugins holds 32 MB of Turtle) take a second to read, and every new device needs its
/// plugin's ports.
static SPECS: std::sync::Mutex<Vec<(PathBuf, u64, std::sync::Arc<Vec<PluginSpec>>)>> =
    std::sync::Mutex::new(Vec::new());

fn bundle_specs(bundle: &Path) -> Result<std::sync::Arc<Vec<PluginSpec>>, String> {
    let modified = crate::scan::modified_ms(bundle);
    let mut cache = SPECS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, _, s)) = cache.iter().find(|(p, m, _)| p == bundle && *m == modified) {
        return Ok(s.clone());
    }
    let s = std::sync::Arc::new(specs(bundle)?);
    cache.retain(|(p, _, _)| p != bundle);
    cache.push((bundle.to_path_buf(), modified, s.clone()));
    Ok(s)
}

fn find_spec(desc: &PluginDesc) -> Result<PluginSpec, String> {
    bundle_specs(&desc.path)?
        .iter()
        .find(|s| s.uri == desc.id)
        .cloned()
        .ok_or_else(|| format!("{} is no longer in {}", desc.id, desc.path.display()))
}

/// Instantiates and activates an instrument plugin.
pub fn instrument(
    desc: &PluginDesc,
    info: &'static DeviceInfo,
    sample_rate: f32,
    tag: u64,
) -> Result<Box<dyn Instrument>, String> {
    let p = processor::Processor::new(find_spec(desc)?, info, sample_rate, tag)?;
    Ok(Box::new(processor::Lv2Instrument(p)))
}

/// Instantiates and activates an effect plugin.
pub fn effect(
    desc: &PluginDesc,
    info: &'static DeviceInfo,
    sample_rate: f32,
    tag: u64,
) -> Result<Box<dyn Effect>, String> {
    let p = processor::Processor::new(find_spec(desc)?, info, sample_rate, tag)?;
    Ok(Box::new(processor::Lv2Effect(p)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MANIFEST: &str = r#"
@prefix lv2: <http://lv2plug.in/ns/lv2core#> .
@prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .
<urn:test:synth> a lv2:Plugin ; lv2:binary <synth.so> ; rdfs:seeAlso <synth.ttl> .
<urn:test:needy> a lv2:Plugin ; lv2:binary <synth.so> ; rdfs:seeAlso <synth.ttl> .
"#;

    const SYNTH: &str = r#"
@prefix atom: <http://lv2plug.in/ns/ext/atom#> .
@prefix doap: <http://usefulinc.com/ns/doap#> .
@prefix foaf: <http://xmlns.com/foaf/0.1/> .
@prefix lv2: <http://lv2plug.in/ns/lv2core#> .
@prefix rdf: <http://www.w3.org/1999/02/22-rdf-syntax-ns#> .
@prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .
@prefix units: <http://lv2plug.in/ns/extensions/units#> .
<urn:test:project> doap:maintainer [ foaf:name "Acme Audio" ] .
<urn:test:synth> a lv2:InstrumentPlugin , lv2:Plugin ;
  doap:name "Test Synth" ; lv2:project <urn:test:project> ;
  lv2:minorVersion 2 ; lv2:microVersion 4 ; rdfs:comment "Beeps." ;
  lv2:requiredFeature <http://lv2plug.in/ns/ext/urid#map> ;
  lv2:port [ a lv2:InputPort , atom:AtomPort ; atom:bufferType atom:Sequence ;
      atom:supports <http://lv2plug.in/ns/ext/midi#MidiEvent> ; lv2:index 0 ; lv2:symbol "midi" ; lv2:name "MIDI" ] ,
    [ a lv2:OutputPort , lv2:AudioPort ; lv2:index 2 ; lv2:symbol "out_r" ; lv2:name "R" ] ,
    [ a lv2:OutputPort , lv2:AudioPort ; lv2:index 1 ; lv2:symbol "out_l" ; lv2:name "L" ] ,
    [ a lv2:InputPort , lv2:ControlPort ; lv2:index 3 ; lv2:symbol "cutoff" ; lv2:name "Cutoff" ;
      lv2:default 1000 ; lv2:minimum 20 ; lv2:maximum 20000 ; units:unit units:hz ] ,
    [ a lv2:InputPort , lv2:ControlPort ; lv2:index 4 ; lv2:symbol "wave" ; lv2:name "Wave" ;
      lv2:portProperty lv2:enumeration , lv2:integer ; lv2:default 5 ; lv2:minimum 0 ; lv2:maximum 10 ;
      lv2:scalePoint [ rdfs:label "Saw" ; rdf:value 5 ] , [ rdfs:label "Sine" ; rdf:value 0 ] , [ rdfs:label "Pulse" ; rdf:value 10 ] ] ,
    [ a lv2:InputPort , lv2:ControlPort ; lv2:index 5 ; lv2:symbol "mono" ; lv2:name "Mono" ;
      lv2:portProperty lv2:toggled ; lv2:default 1 ] ,
    [ a lv2:InputPort , lv2:ControlPort ; lv2:index 6 ; lv2:symbol "enabled" ; lv2:name "Enabled" ;
      lv2:designation lv2:enabled ; lv2:default 1 ] ,
    [ a lv2:OutputPort , lv2:ControlPort ; lv2:index 7 ; lv2:symbol "latency" ; lv2:name "Latency" ;
      lv2:portProperty lv2:reportsLatency ] .
<urn:test:needy> a lv2:Plugin , lv2:ReverbPlugin ; doap:name "Needy" ;
  lv2:requiredFeature <http://example.org/teleport> ;
  lv2:port [ a lv2:InputPort , lv2:AudioPort ; lv2:index 0 ; lv2:symbol "in" ] ,
    [ a lv2:OutputPort , lv2:AudioPort ; lv2:index 1 ; lv2:symbol "out" ] .
"#;

    fn bundle(name: &str) -> PathBuf {
        let d = std::env::temp_dir()
            .join(format!("nervess-lv2-{}-{name}", std::process::id()))
            .join("test.lv2");
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("manifest.ttl"), MANIFEST).unwrap();
        std::fs::write(d.join("synth.ttl"), SYNTH).unwrap();
        d
    }

    #[test]
    fn describes_a_bundle_from_its_turtle() {
        let d = bundle("describe");
        let all = specs(&d).unwrap();
        assert_eq!(all.len(), 2);
        let needy = all.iter().find(|s| s.name == "Needy").unwrap();
        assert_eq!(needy.missing, ["http://example.org/teleport"]);
        assert_eq!(needy.role, Some(DeviceRole::Effect));
        assert_eq!(needy.category, "Reverb");

        let plugins = describe(&d).unwrap();
        assert_eq!(
            plugins.len(),
            1,
            "the plugin needing an unknown feature is left out"
        );
        let p = &plugins[0];
        assert_eq!(p.kind(), "lv2:urn:test:synth");
        assert_eq!(p.name, "Test Synth");
        assert_eq!(p.vendor, "Acme Audio");
        assert_eq!(p.version, "0.2.4");
        assert_eq!(p.description, "Beeps.");
        assert_eq!(p.role, DeviceRole::Instrument);
        assert_eq!(p.category, "Synth");
        assert_eq!(p.path, d);
        let ids: Vec<&str> = p.params.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(
            ids,
            ["cutoff", "wave", "mono"],
            "designated and output ports are not params"
        );
        assert_eq!(p.params[0].unit, Unit::Hz);
        assert_eq!(
            (p.params[0].min, p.params[0].max, p.params[0].default),
            (20.0, 20000.0, 1000.0)
        );
        assert_eq!(p.params[1].unit, Unit::Choice);
        assert_eq!(p.params[1].choices, ["Sine", "Saw", "Pulse"]);
        assert_eq!(p.params[1].default, 1.0, "the default's scale point");
        assert_eq!(p.params[2].unit, Unit::Toggle);

        let s = all.iter().find(|s| s.name == "Test Synth").unwrap();
        assert_eq!(s.binary, d.join("synth.so"));
        let wave = s.ports.iter().find(|p| p.symbol == "wave").unwrap();
        assert_eq!(wave.port_value(2.0), 10.0);
        assert_eq!(wave.port_value(0.4), 0.0);
        assert!(s.ports.iter().any(|p| p.latency));
        assert_eq!(
            s.audio(false)
                .map(|p| p.symbol.as_str())
                .collect::<Vec<_>>(),
            ["out_l", "out_r"]
        );
    }

    #[test]
    fn main_audio_skips_cv_inputs_and_follows_port_groups() {
        let port = |i: u32, symbol: &str, input: bool, designation: Option<&str>| {
            let mut g = Graph::default();
            let kind = if input { "InputPort" } else { "OutputPort" };
            let d = designation.map_or(String::new(), |d| {
                format!(" ; lv2:designation <{PORT_GROUPS}{d}>")
            });
            g.parse(
                &format!(
                    "@prefix lv2: <{LV2}> . <urn:p> lv2:port [ a lv2:AudioPort , lv2:{kind} ; \
                     lv2:index {i} ; lv2:symbol \"{symbol}\" {d} ] ."
                ),
                "file:///x.ttl",
            )
            .unwrap();
            let node = g
                .object(&Node::Iri("urn:p".into()), &format!("{LV2}port"))
                .unwrap();
            port(&g, node).unwrap()
        };
        let mut s = specs(&bundle("main")).unwrap().remove(0);
        s.ports = vec![
            port(0, "input", true, None),
            port(1, "shift_cv", true, None),
            port(2, "out", false, None),
        ];
        assert_eq!(
            s.main_audio(true),
            [Some(0), None],
            "the CV input is not the right channel"
        );
        assert_eq!(s.main_audio(false), [Some(0), None]);
        s.ports = vec![
            port(0, "sc_l", true, None),
            port(1, "in_r", true, Some("right")),
            port(2, "in_l", true, Some("left")),
        ];
        assert_eq!(s.main_audio(true), [Some(2), Some(1)]);
    }

    #[test]
    fn instantiation_reads_a_bundle_once_until_it_changes() {
        let d = bundle("cache");
        let a = bundle_specs(&d).unwrap();
        let b = bundle_specs(&d).unwrap();
        assert!(std::sync::Arc::ptr_eq(&a, &b), "read once");
        // A change to the bundle (a newer file) reads it again.
        std::thread::sleep(std::time::Duration::from_millis(20));
        let text = std::fs::read_to_string(d.join("synth.ttl")).unwrap();
        std::fs::write(d.join("synth.ttl"), text.replace("Test Synth", "Renamed")).unwrap();
        let c = bundle_specs(&d).unwrap();
        assert!(!std::sync::Arc::ptr_eq(&a, &c));
        assert!(c.iter().any(|s| s.name == "Renamed"));
    }

    #[test]
    fn a_bundle_of_only_unsupported_plugins_is_an_error_naming_the_feature() {
        let d = bundle("unsupported");
        let manifest = MANIFEST.replace(
            "<urn:test:synth> a lv2:Plugin ; lv2:binary <synth.so> ; rdfs:seeAlso <synth.ttl> .\n",
            "",
        );
        std::fs::write(d.join("manifest.ttl"), manifest).unwrap();
        let e = describe(&d).unwrap_err();
        assert!(e.contains("Needy needs http://example.org/teleport"), "{e}");
        // The synth, still described in synth.ttl, lost its binary with its manifest entry:
        // it is left out rather than failing the bundle.
        assert_eq!(specs(&d).unwrap().len(), 1);
    }

    #[test]
    fn broken_bundles_say_why() {
        let d = bundle("broken");
        std::fs::write(d.join("synth.ttl"), "<urn:x> lv2:oops 1 .").unwrap();
        let e = describe(&d).unwrap_err();
        assert!(e.contains("synth.ttl") && e.contains("lv2"), "{e}");
        assert!(describe(&d.join("missing.lv2")).is_err());
    }
}
