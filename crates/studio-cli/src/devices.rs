//! `nervess devices` and `nervess presets`: the device catalogue as JSON or markdown, from the
//! devices' own `DeviceInfo`/`ParamInfo`/presets.

use anyhow::{bail, Result};
use serde_json::{json, Value};
use std::fmt::Write;
use studio_device::{DeviceInfo, DeviceRole, ParamInfo, Unit};
use studio_mcp::catalog;

pub fn parse_role(s: Option<&str>) -> Result<Option<DeviceRole>> {
    Ok(match s.map(str::to_ascii_lowercase).as_deref() {
        None | Some("all") => None,
        Some("instrument" | "instruments" | "synth" | "synths") => Some(DeviceRole::Instrument),
        Some("effect" | "effects" | "fx") => Some(DeviceRole::Effect),
        Some(other) => bail!("unknown role {other:?} (instrument or effect)"),
    })
}

/// The devices to list: `query` picks by kind, name or search words.
pub fn select(role: Option<DeviceRole>, query: Option<&str>) -> Result<Vec<&'static DeviceInfo>> {
    match query {
        None => Ok(catalog::infos(role)),
        Some(q) => {
            if let Some(i) = catalog::info(q) {
                return Ok(vec![i]);
            }
            let found: Vec<_> = catalog::search(role, q)
                .into_iter()
                .map(|(i, _)| i)
                .collect();
            if found.is_empty() {
                bail!("no device matches {q:?}");
            }
            Ok(found)
        }
    }
}

pub fn devices_json(infos: &[&DeviceInfo], with_params: bool) -> Value {
    Value::Array(
        infos
            .iter()
            .map(|i| {
                let mut v = json!({
                    "kind": i.kind,
                    "name": i.name,
                    "role": i.role,
                    "category": i.category,
                    "description": i.description,
                    "presets": catalog::presets(i.kind).len(),
                });
                if with_params {
                    v["params"] = serde_json::to_value(i.params).unwrap_or_default();
                }
                v
            })
            .collect(),
    )
}

pub fn devices_markdown(infos: &[&DeviceInfo], with_params: bool) -> String {
    let mut s = String::new();
    let roles = [
        (DeviceRole::Instrument, "Instruments"),
        (DeviceRole::Effect, "Effects"),
    ];
    for (role, title) in roles {
        let of: Vec<_> = infos.iter().filter(|i| i.role == role).collect();
        if of.is_empty() {
            continue;
        }
        let _ = writeln!(s, "## {title}\n");
        if !with_params {
            let _ = writeln!(s, "| Kind | Name | Category | Presets | Description |");
            let _ = writeln!(s, "|---|---|---|---|---|");
            for i in &of {
                let _ = writeln!(
                    s,
                    "| `{}` | {} | {} | {} | {} |",
                    i.kind,
                    i.name,
                    i.category,
                    catalog::presets(i.kind).len(),
                    cell(i.description)
                );
            }
            s.push('\n');
            continue;
        }
        for i in &of {
            let _ = writeln!(s, "### {} (`{}`)\n", i.name, i.kind);
            let _ = writeln!(s, "{} {}\n", i.category, cell(i.description));
            let _ = writeln!(s, "| Param | Name | Group | Range | Default |");
            let _ = writeln!(s, "|---|---|---|---|---|");
            for p in i.params {
                let _ = writeln!(
                    s,
                    "| `{}` | {} | {} | {} | {} |",
                    p.id,
                    p.name,
                    p.group,
                    range(p),
                    value(p, p.default)
                );
            }
            s.push('\n');
        }
    }
    s
}

/// Whether a preset carries every one of `tags` (case-insensitive; none asked matches all).
pub fn has_tags(p: &studio_device::Preset, tags: &[String]) -> bool {
    tags.iter()
        .all(|t| p.tags.iter().any(|x| x.eq_ignore_ascii_case(t.trim())))
}

pub fn presets_json(infos: &[&DeviceInfo], tags: &[String]) -> Value {
    Value::Array(
        infos
            .iter()
            .flat_map(|i| {
                catalog::presets(i.kind)
                    .iter()
                    .filter(|p| has_tags(p, tags))
                    .map(move |p| {
                        json!({
                            "kind": i.kind,
                            "name": p.name,
                            "tags": p.tags,
                            "params": catalog::preset_params(i, p),
                        })
                    })
            })
            .collect(),
    )
}

pub fn presets_markdown(infos: &[&DeviceInfo], tags: &[String]) -> String {
    let mut s = String::new();
    for i in infos {
        let presets: Vec<_> = catalog::presets(i.kind)
            .iter()
            .filter(|p| has_tags(p, tags))
            .collect();
        if presets.is_empty() {
            continue;
        }
        let _ = writeln!(s, "## {} (`{}`)\n", i.name, i.kind);
        let _ = writeln!(s, "| Preset | Tags |");
        let _ = writeln!(s, "|---|---|");
        for p in presets {
            let _ = writeln!(s, "| {} | {} |", cell(p.name), p.tags.join(", "));
        }
        s.push('\n');
    }
    s
}

/// One preset in full: every parameter's value, shown in its unit, and whether the preset
/// moves it from the default.
pub fn preset_show(kind: &str, name: &str) -> anyhow::Result<(Value, String)> {
    let info = catalog::resolve_kind(None, kind).map_err(anyhow::Error::msg)?;
    let preset = catalog::preset(info.kind, name).map_err(anyhow::Error::msg)?;
    let values = catalog::preset_params(info, preset);
    let mut rows = Vec::new();
    let mut md = format!(
        "# {} ({})\n\n{}\n\n| Group | Param | Value | Default |\n|---|---|---|---|\n",
        preset.name,
        info.name,
        preset.tags.join(", ")
    );
    for p in info.params {
        let v = values.get(p.id).copied().unwrap_or(p.default);
        let changed = (v - p.default).abs() > 1e-6;
        rows.push(json!({
            "id": p.id, "name": p.name, "group": p.group, "value": v,
            "shown": value(p, v), "default": p.default, "changed": changed,
        }));
        let _ = writeln!(
            md,
            "| {} | {} | {}{} | {} |",
            p.group,
            p.name,
            value(p, v),
            if changed { " *" } else { "" },
            value(p, p.default)
        );
    }
    md.push_str("\n`*` moved from the default.\n");
    let v =
        json!({ "kind": info.kind, "preset": preset.name, "tags": preset.tags, "params": rows });
    Ok((v, md))
}

fn cell(s: &str) -> String {
    s.replace('|', "\\|").replace('\n', " ")
}

fn unit(u: Unit) -> &'static str {
    match u {
        Unit::Hz => " Hz",
        Unit::Db => " dB",
        Unit::Ms => " ms",
        Unit::Seconds => " s",
        Unit::Semitones => " st",
        Unit::Cents => " ct",
        Unit::Bpm => " BPM",
        Unit::Ratio => ":1",
        _ => "",
    }
}

fn value(p: &ParamInfo, v: f32) -> String {
    match p.unit {
        Unit::Choice => p
            .choices
            .get(v.round().max(0.0) as usize)
            .map_or_else(|| format!("{v}"), |c| c.to_string()),
        Unit::Toggle => if v >= 0.5 { "on" } else { "off" }.into(),
        Unit::Normal => format!("{}%", (v * 100.0).round()),
        u => format!("{}{}", trim(v), unit(u)),
    }
}

fn range(p: &ParamInfo) -> String {
    match p.unit {
        Unit::Choice => p.choices.join(" / "),
        Unit::Toggle => "off / on".into(),
        _ => format!("{} to {}", value(p, p.min), value(p, p.max)),
    }
}

fn trim(v: f32) -> String {
    let s = format!("{:.3}", v);
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}
