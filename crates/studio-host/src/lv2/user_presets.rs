//! User presets: the `*.lv2` bundles of `pset:Preset`s that hosts (Ardour, Carla, this studio)
//! save in the user's LV2 folder, read into the plugin's presets, and saving a new one.
//!
//! The folder is `~/.lv2` (macOS: `~/Library/Audio/Plug-Ins/LV2`, Windows: `%APPDATA%\LV2`),
//! or `NERVESS_STUDIO_LV2_USER_DIR` when set. A saved preset is a bundle of its own,
//! `<plugin>_<preset>.preset.lv2`, with a manifest and one file holding the port values.

use super::{bundle_specs, read_bundle, LV2, PSET, RDFS};
use crate::lv2::ttl::{Node, RDF_TYPE};
use crate::{PluginDesc, PresetDesc};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub const USER_DIR_ENV: &str = "NERVESS_STUDIO_LV2_USER_DIR";

/// Where user presets live (and are saved).
pub fn user_dir() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os(USER_DIR_ENV).filter(|d| !d.is_empty()) {
        return Some(PathBuf::from(d));
    }
    #[cfg(windows)]
    return std::env::var_os("APPDATA").map(|a| PathBuf::from(a).join("LV2"));
    #[cfg(not(windows))]
    {
        let home = PathBuf::from(std::env::var_os("HOME").filter(|h| !h.is_empty())?);
        if cfg!(target_os = "macos") {
            Some(home.join("Library/Audio/Plug-Ins/LV2"))
        } else {
            Some(home.join(".lv2"))
        }
    }
}

/// A preset as saved: its name and port values by symbol.
type Saved = (String, Vec<(String, f32)>);

/// The user folder's presets, by the plugin URI they apply to.
fn index(dir: &Path) -> HashMap<String, Vec<Saved>> {
    let mut out: HashMap<String, Vec<Saved>> = HashMap::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return out;
    };
    let preset_class = Node::Iri(format!("{PSET}Preset"));
    for e in entries.flatten() {
        let bundle = e.path();
        if !bundle.join("manifest.ttl").is_file() {
            continue;
        }
        let Ok(g) = read_bundle(&bundle) else {
            continue;
        };
        let mut seen = Vec::new();
        for p in g.subjects(RDF_TYPE, &preset_class) {
            if seen.contains(p) {
                continue;
            }
            seen.push(p.clone());
            let Some(plugin) = g.object(p, &format!("{LV2}appliesTo")).and_then(Node::iri) else {
                continue;
            };
            let Some(name) = g.text(p, &format!("{RDFS}label")) else {
                continue;
            };
            let values: Vec<(String, f32)> = g
                .objects(p, &format!("{LV2}port"))
                .filter_map(|port| {
                    let symbol = g.text(port, &format!("{LV2}symbol"))?;
                    let v = g.object(port, &format!("{PSET}value"))?.number()? as f32;
                    Some((symbol, v))
                })
                .collect();
            if !values.is_empty() {
                out.entry(plugin.to_string())
                    .or_default()
                    .push((name, values));
            }
        }
    }
    out
}

/// The user presets of an LV2 plugin, in studio values, sorted by name.
pub fn presets_for(desc: &PluginDesc) -> Vec<PresetDesc> {
    let Some(dir) = user_dir() else {
        return Vec::new();
    };
    let Some(saved) = index(&dir).remove(&desc.id) else {
        return Vec::new();
    };
    let Ok(specs) = bundle_specs(&desc.path) else {
        return Vec::new();
    };
    let Some(spec) = specs.iter().find(|s| s.uri == desc.id) else {
        return Vec::new();
    };
    let mut out: Vec<PresetDesc> = saved
        .into_iter()
        .map(|(name, values)| PresetDesc {
            name,
            params: values
                .into_iter()
                .filter_map(|(symbol, v)| {
                    let port = spec
                        .ports
                        .iter()
                        .find(|p| p.symbol == symbol && p.is_param())?;
                    Some((symbol, port.studio_value(v)))
                })
                .collect(),
        })
        .filter(|p| !p.params.is_empty())
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out.dedup_by(|a, b| a.name == b.name);
    out
}

fn file_name(s: &str) -> String {
    let mut out: String = s
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    out.truncate(60);
    if out.is_empty() {
        out.push('_');
    }
    out
}

fn literal(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Saves `params` (studio values by param id) as a user preset `name` of an LV2 plugin, as its
/// own bundle in the user folder (replacing one of the same name). Returns the bundle.
pub fn save_preset(
    desc: &PluginDesc,
    name: &str,
    params: &[(String, f32)],
) -> Result<PathBuf, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("a preset needs a name".into());
    }
    if desc.id.contains('>') {
        return Err(format!("{} cannot be written as an IRI", desc.id));
    }
    let dir = user_dir().ok_or("no user LV2 folder (HOME is not set)")?;
    let specs = bundle_specs(&desc.path)?;
    let spec = specs
        .iter()
        .find(|s| s.uri == desc.id)
        .ok_or_else(|| format!("{} is no longer in {}", desc.id, desc.path.display()))?;
    let mut ports = String::new();
    for (id, v) in params {
        let Some(port) = spec.ports.iter().find(|p| &p.symbol == id && p.is_param()) else {
            continue;
        };
        if !v.is_finite() {
            continue;
        }
        if !ports.is_empty() {
            ports.push_str(" ,\n");
        }
        ports.push_str(&format!(
            "\t\t[ lv2:symbol {} ; pset:value {:?} ]",
            literal(&port.symbol),
            port.port_value(*v) as f64
        ));
    }
    if ports.is_empty() {
        return Err(format!("none of those are parameters of {}", desc.name));
    }
    let bundle = dir.join(format!(
        "{}_{}.preset.lv2",
        file_name(&desc.name),
        file_name(name)
    ));
    std::fs::create_dir_all(&bundle).map_err(|e| format!("{}: {e}", bundle.display()))?;
    let prefixes =
        format!("@prefix lv2: <{LV2}> .\n@prefix pset: <{PSET}> .\n@prefix rdfs: <{RDFS}> .\n\n");
    let manifest = format!(
        "{prefixes}<preset.ttl>\n\ta pset:Preset ;\n\tlv2:appliesTo <{}> ;\n\trdfs:seeAlso <preset.ttl> .\n",
        desc.id
    );
    let preset = format!(
        "{prefixes}<preset.ttl>\n\ta pset:Preset ;\n\tlv2:appliesTo <{}> ;\n\trdfs:label {} ;\n\tlv2:port\n{ports} .\n",
        desc.id,
        literal(name)
    );
    let write = |file: &str, text: &str| {
        std::fs::write(bundle.join(file), text).map_err(|e| format!("{file}: {e}"))
    };
    write("preset.ttl", &preset)?;
    write("manifest.ttl", &manifest)?;
    Ok(bundle)
}
