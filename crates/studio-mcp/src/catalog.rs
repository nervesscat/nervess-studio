//! The device catalogue as agents search it: kinds by exact key, short name or search words,
//! and the presets each device ships with.

use std::collections::{BTreeMap, HashMap};
use std::sync::OnceLock;
use studio_device::{DeviceInfo, DeviceRole, Preset};

pub fn infos(role: Option<DeviceRole>) -> Vec<&'static DeviceInfo> {
    studio_engine::device_infos()
        .into_iter()
        .filter(|i| role.is_none_or(|r| i.role == r))
        .collect()
}

pub fn info(kind: &str) -> Option<&'static DeviceInfo> {
    studio_engine::device_info(kind)
}

fn role_name(role: Option<DeviceRole>) -> &'static str {
    match role {
        Some(DeviceRole::Instrument) => "instrument",
        Some(DeviceRole::Effect) => "effect",
        None => "device",
    }
}

/// The presets of a device kind. Built-in devices only list presets on an instance, so each
/// kind is instantiated once (off the audio thread) and its list kept; hosted plugins' presets
/// were read when they were scanned.
pub fn presets(kind: &str) -> &'static [Preset] {
    static CACHE: OnceLock<HashMap<&'static str, &'static [Preset]>> = OnceLock::new();
    CACHE
        .get_or_init(|| {
            let mut m: HashMap<&'static str, &'static [Preset]> = HashMap::new();
            for (info, make) in studio_synths::REGISTRY {
                m.insert(info.kind, make(48_000.0).presets());
            }
            for i in studio_fx::infos() {
                if let Some(fx) = studio_fx::create(i.kind, 48_000.0) {
                    m.insert(i.kind, fx.presets());
                }
            }
            m
        })
        .get(kind)
        .copied()
        // Hosted plugins' presets come from their scan, without an instance.
        .unwrap_or_else(|| studio_host::presets(kind))
}

/// A preset of `kind` by name (case-insensitive; a unique prefix or substring also matches).
pub fn preset(kind: &str, name: &str) -> Result<&'static Preset, String> {
    let all = presets(kind);
    let n = name.trim().to_ascii_lowercase();
    let exact: Vec<_> = all
        .iter()
        .filter(|p| p.name.to_ascii_lowercase() == n)
        .collect();
    let found = if exact.is_empty() {
        all.iter()
            .filter(|p| p.name.to_ascii_lowercase().contains(&n))
            .collect()
    } else {
        exact
    };
    match found.as_slice() {
        [one] => Ok(one),
        [] if all.is_empty() => Err(format!("{kind} has no presets")),
        [] => Err(format!(
            "{kind} has no preset {name:?}; presets: {}",
            all.iter().map(|p| p.name).collect::<Vec<_>>().join(", ")
        )),
        many => Err(format!(
            "{} presets of {kind} match {name:?}: {}",
            many.len(),
            many.iter().map(|p| p.name).collect::<Vec<_>>().join(", ")
        )),
    }
}

/// Every parameter of a preset: the device's defaults overlaid with the preset's values, so
/// loading it fully replaces the sound.
pub fn preset_params(info: &DeviceInfo, preset: &Preset) -> BTreeMap<String, f32> {
    let mut m: BTreeMap<String, f32> = info
        .params
        .iter()
        .map(|p| (p.id.to_string(), p.default))
        .collect();
    for (k, v) in preset.params {
        m.insert(k.to_string(), *v);
    }
    m
}

/// How well `info` (and its presets) match search words; 0 = not at all.
pub fn score(info: &DeviceInfo, query: &str) -> u32 {
    let words: Vec<String> = query
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|w| !w.is_empty())
        .map(str::to_ascii_lowercase)
        .collect();
    let kind = info.kind.to_ascii_lowercase();
    let name = info.name.to_ascii_lowercase();
    let category = info.category.to_ascii_lowercase();
    let desc = info.description.to_ascii_lowercase();
    let tags: Vec<String> = presets(info.kind)
        .iter()
        .flat_map(|p| p.tags.iter().map(|t| t.to_ascii_lowercase()))
        .chain(
            presets(info.kind)
                .iter()
                .map(|p| p.name.to_ascii_lowercase()),
        )
        .collect();
    let mut total = 0;
    for w in &words {
        let s = if kind == *w || kind.rsplit(['.', ':']).next() == Some(w) || name == *w {
            10
        } else if kind.contains(w.as_str()) || name.contains(w.as_str()) {
            6
        } else if category.contains(w.as_str()) {
            5
        } else if tags.iter().any(|t| t == w) {
            4
        } else if desc.contains(w.as_str()) {
            3
        } else if tags.iter().any(|t| t.contains(w.as_str())) {
            2
        } else {
            0
        };
        if s == 0 {
            return 0;
        }
        total += s;
    }
    total
}

/// Devices matching search words, best first.
pub fn search(role: Option<DeviceRole>, query: &str) -> Vec<(&'static DeviceInfo, u32)> {
    let mut v: Vec<_> = infos(role)
        .into_iter()
        .map(|i| (i, score(i, query)))
        .filter(|(_, s)| *s > 0)
        .collect();
    v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.kind.cmp(b.0.kind)));
    v
}

/// A device kind from an exact kind (`synth.fm4`), its short name (`fm4`), its display name, or
/// search words (`"drums"`, `"tape echo"`) when one device matches best.
/// Generic words that name a family of devices, and the one to give for each.
const ALIASES: &[(&str, &str)] = &[
    ("reverb", "fx.hall"),
    ("verb", "fx.hall"),
    ("room", "fx.plate"),
    ("echo", "fx.delay"),
    ("saturation", "fx.drive"),
    ("distortion", "fx.drive"),
    ("overdrive", "fx.drive"),
    ("eq", "fx.eq"),
    ("equalizer", "fx.eq"),
    ("compression", "fx.compressor"),
    ("comp", "fx.compressor"),
    ("sidechain", "fx.ducker"),
    ("width", "fx.widener"),
    ("stereo", "fx.imager"),
];

pub fn resolve_kind(role: Option<DeviceRole>, query: &str) -> Result<&'static DeviceInfo, String> {
    let q = query.trim();
    let all = infos(role);
    // A guessed kind ("fx.reverb") that does not exist reads as its last word ("reverb").
    let bare = q.rsplit(['.', ':']).next().filter(|b| {
        !b.is_empty() && *b != q && !all.iter().any(|i| i.kind.eq_ignore_ascii_case(q))
    });
    for word in [Some(q), bare].into_iter().flatten() {
        let w = word.to_ascii_lowercase();
        if let Some((_, kind)) = ALIASES.iter().find(|(a, _)| *a == w) {
            if let Some(i) = all.iter().find(|i| i.kind == *kind) {
                return Ok(i);
            }
        }
    }
    let q = match bare {
        Some(b) if !all.iter().any(|i| i.name.eq_ignore_ascii_case(q)) => b,
        _ => q,
    };
    if let Some(i) = all.iter().find(|i| {
        i.kind.eq_ignore_ascii_case(q)
            || i.name.eq_ignore_ascii_case(q)
            || i.kind
                .rsplit(['.', ':'])
                .next()
                .is_some_and(|s| s.eq_ignore_ascii_case(q))
    }) {
        return Ok(i);
    }
    let found = search(role, q);
    match found.as_slice() {
        [] => Err(format!(
            "no {} matches {q:?}; {}s: {}",
            role_name(role),
            role_name(role),
            all.iter().map(|i| i.kind).collect::<Vec<_>>().join(", ")
        )),
        [(one, _)] => Ok(one),
        [(a, sa), (_, sb), ..] if sa > sb => Ok(a),
        many => Err(format!(
            "several {}s match {q:?}: {}; use a kind",
            role_name(role),
            many.iter()
                .map(|(i, _)| i.kind)
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generic_words_and_guessed_kinds_resolve() {
        let fx = Some(DeviceRole::Effect);
        assert_eq!(resolve_kind(fx, "reverb").unwrap().kind, "fx.hall");
        assert_eq!(resolve_kind(fx, "fx.reverb").unwrap().kind, "fx.hall");
        assert_eq!(resolve_kind(fx, "Echo").unwrap().kind, "fx.delay");
        assert_eq!(resolve_kind(fx, "fx.plate").unwrap().kind, "fx.plate");
        assert_eq!(
            resolve_kind(fx, "fx.tape_echo").unwrap().kind,
            "fx.tape_echo"
        );
        assert!(resolve_kind(fx, "fx.nothing_like_it").is_err());
    }

    #[test]
    fn kinds_resolve_by_key_short_name_and_words() {
        assert_eq!(
            resolve_kind(Some(DeviceRole::Instrument), "synth.basic")
                .unwrap()
                .kind,
            "synth.basic"
        );
        assert_eq!(
            resolve_kind(Some(DeviceRole::Instrument), "basic")
                .unwrap()
                .kind,
            "synth.basic"
        );
        assert_eq!(
            resolve_kind(Some(DeviceRole::Effect), "bitcrush")
                .unwrap()
                .kind,
            "fx.bitcrush"
        );
        assert!(resolve_kind(Some(DeviceRole::Instrument), "zzz").is_err());
    }
}
