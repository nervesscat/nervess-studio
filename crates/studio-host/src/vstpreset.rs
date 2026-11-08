//! VST3 preset files (`.vstpreset`): reading one into a hosted plugin's state, writing the state
//! out as one, and finding the presets installed for a plugin.
//!
//! The format (Steinberg's `PresetFile`): a 48-byte header (`VST3`, version 1, the class id as
//! 32 ASCII hex digits, the offset of the chunk list), the chunk data, and the list (`List`,
//! a count, then id/offset/size per chunk). `Comp` is the component state, `Cont` the
//! controller's, `Info` an XML of metadata. A hosted VST3 device keeps those two states in its
//! data ([`crate::state`]), so a preset is applied as `SetDeviceData` commands, like any edit.

use crate::state::{encode, CONTROLLER_STATE_KEY, STATE_KEY};
use std::path::{Path, PathBuf};

const HEADER: usize = 4 + 4 + 32 + 8;
const VERSION: i32 = 1;

/// The states a preset holds, and the plugin class it is for.
#[derive(Debug, Clone, PartialEq)]
pub struct Preset {
    /// 32 hex digits, upper case, in the canonical (non-COM) order of the SDK's `FUID::toString`.
    pub class_id: String,
    pub component: Vec<u8>,
    pub controller: Option<Vec<u8>>,
    /// The `Info` chunk (XML metadata), if any.
    pub info: Option<Vec<u8>>,
}

fn i32_at(b: &[u8], at: usize) -> Option<i32> {
    Some(i32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn i64_at(b: &[u8], at: usize) -> Option<i64> {
    Some(i64::from_le_bytes(b.get(at..at + 8)?.try_into().ok()?))
}

/// Reads a preset file's bytes.
pub fn parse(b: &[u8]) -> Result<Preset, String> {
    if b.len() < HEADER || &b[..4] != b"VST3" {
        return Err("not a VST3 preset".into());
    }
    let class_id = std::str::from_utf8(&b[8..40])
        .ok()
        .filter(|s| s.bytes().all(|c| c.is_ascii_hexdigit()))
        .ok_or("the preset's class id is not hex")?
        .to_ascii_uppercase();
    let list = i64_at(b, 40).ok_or("truncated header")?;
    let list = usize::try_from(list).map_err(|_| "bad chunk list offset")?;
    if b.get(list..list + 4) != Some(b"List") {
        return Err("the preset has no chunk list".into());
    }
    let count = i32_at(b, list + 4).ok_or("truncated chunk list")?.max(0) as usize;
    let mut preset = Preset {
        class_id,
        component: Vec::new(),
        controller: None,
        info: None,
    };
    let mut has_component = false;
    for i in 0..count {
        let at = list + 8 + i * 20;
        let id = b.get(at..at + 4).ok_or("truncated chunk list")?;
        let offset = i64_at(b, at + 4).ok_or("truncated chunk list")?;
        let size = i64_at(b, at + 12).ok_or("truncated chunk list")?;
        let (Ok(offset), Ok(size)) = (usize::try_from(offset), usize::try_from(size)) else {
            return Err("bad chunk".into());
        };
        let data = b
            .get(offset..offset.checked_add(size).ok_or("bad chunk")?)
            .ok_or("a chunk runs past the end of the file")?
            .to_vec();
        match id {
            b"Comp" => {
                preset.component = data;
                has_component = true;
            }
            b"Cont" => preset.controller = Some(data),
            b"Info" => preset.info = Some(data),
            _ => {}
        }
    }
    if !has_component {
        return Err("the preset has no component state".into());
    }
    Ok(preset)
}

/// Reads a preset file.
pub fn read(path: &Path) -> Result<Preset, String> {
    let b = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    parse(&b).map_err(|e| format!("{}: {e}", path.display()))
}

/// The preset file's bytes.
pub fn to_bytes(p: &Preset) -> Vec<u8> {
    let mut chunks: Vec<(&[u8; 4], &[u8])> = vec![(b"Comp", &p.component)];
    if let Some(c) = &p.controller {
        chunks.push((b"Cont", c));
    }
    if let Some(i) = &p.info {
        chunks.push((b"Info", i));
    }
    let mut out = Vec::new();
    out.extend_from_slice(b"VST3");
    out.extend_from_slice(&VERSION.to_le_bytes());
    let mut id = p.class_id.to_ascii_uppercase().into_bytes();
    id.resize(32, b'0');
    out.extend_from_slice(&id);
    out.extend_from_slice(&0i64.to_le_bytes());
    let mut entries = Vec::new();
    for (name, data) in &chunks {
        entries.push((*name, out.len() as i64, data.len() as i64));
        out.extend_from_slice(data);
    }
    let list = out.len() as i64;
    out[40..48].copy_from_slice(&list.to_le_bytes());
    out.extend_from_slice(b"List");
    out.extend_from_slice(&(entries.len() as i32).to_le_bytes());
    for (name, offset, size) in entries {
        out.extend_from_slice(name);
        out.extend_from_slice(&offset.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
    }
    out
}

/// The device data entries that load the preset into a hosted device: the component state,
/// and the controller state (empty, i.e. removed, when the preset has none).
pub fn data_entries(p: &Preset) -> Vec<(String, String)> {
    vec![
        (STATE_KEY.to_string(), encode(&p.component)),
        (
            CONTROLLER_STATE_KEY.to_string(),
            p.controller.as_deref().map(encode).unwrap_or_default(),
        ),
    ]
}

/// The canonical class id of a `vst3:` kind's id. Kinds carry the raw bytes of the class id;
/// on Windows those are in COM order (the first three fields little-endian), which the preset
/// files' canonical string is not.
pub fn canonical_class_id(kind_id: &str) -> String {
    let id = kind_id.to_ascii_uppercase();
    if cfg!(windows) && id.len() == 32 && id.is_ascii() {
        let swap = |s: &str| -> String {
            (0..s.len() / 2)
                .rev()
                .map(|i| &s[2 * i..2 * i + 2])
                .collect()
        };
        format!(
            "{}{}{}{}",
            swap(&id[0..8]),
            swap(&id[8..12]),
            swap(&id[12..16]),
            &id[16..]
        )
    } else {
        id
    }
}

/// Whether a preset is for the plugin of this `vst3:` kind id.
pub fn is_for(p: &Preset, kind_id: &str) -> bool {
    p.class_id == canonical_class_id(kind_id)
}

/// Where VST3 presets live, by the SDK's conventions: `<root>/<vendor>/<plugin name>/`, the
/// user's root first.
pub fn preset_roots() -> Vec<PathBuf> {
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from);
    let mut out = Vec::new();
    if let Some(dir) = std::env::var_os(PRESET_DIR_ENV).filter(|d| !d.is_empty()) {
        out.push(PathBuf::from(dir));
        return out;
    }
    if cfg!(target_os = "macos") {
        if let Some(h) = &home {
            out.push(h.join("Library/Audio/Presets"));
        }
        out.push(PathBuf::from("/Library/Audio/Presets"));
    } else if cfg!(windows) {
        if let Some(h) = &home {
            out.push(h.join("Documents").join("VST3 Presets"));
        }
        if let Some(p) = std::env::var_os("APPDATA") {
            out.push(PathBuf::from(p).join("VST3 Presets"));
        }
        if let Some(p) = std::env::var_os("PROGRAMDATA") {
            out.push(PathBuf::from(p).join("VST3 Presets"));
        }
    } else {
        if let Some(h) = &home {
            out.push(h.join(".vst3/presets"));
        }
        out.push(PathBuf::from("/usr/share/vst3/presets"));
        out.push(PathBuf::from("/usr/local/share/vst3/presets"));
    }
    out
}

/// Set to a folder to use it as the only preset root (tests, portable installs).
pub const PRESET_DIR_ENV: &str = "NERVESS_STUDIO_VST3_PRESETS";

/// A file name without characters file systems refuse.
fn safe_name(s: &str) -> String {
    let n: String = s
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    let n = n.trim().trim_matches('.').to_string();
    if n.is_empty() {
        "Untitled".into()
    } else {
        n
    }
}

/// The folder new presets of a plugin are saved to: the user's root, `<vendor>/<name>`.
pub fn user_folder(vendor: &str, name: &str) -> Option<PathBuf> {
    let root = preset_roots().into_iter().next()?;
    let vendor = if vendor.trim().is_empty() {
        "Unknown"
    } else {
        vendor
    };
    Some(root.join(safe_name(vendor)).join(safe_name(name)))
}

/// Where a preset called `preset` of a plugin is saved by default.
pub fn user_path(vendor: &str, name: &str, preset: &str) -> Option<PathBuf> {
    Some(user_folder(vendor, name)?.join(format!("{}.vstpreset", safe_name(preset))))
}

/// A preset file found for a plugin.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Found {
    /// The file name without `.vstpreset`.
    pub name: String,
    pub path: PathBuf,
    /// The folders between the plugin's folder and the file, e.g. "Bass" (sub-banks).
    pub folder: String,
}

/// The presets installed for a plugin: `.vstpreset` files under `<root>/<vendor>/<name>/` (with
/// sub-folders) whose class id is the plugin's. Sorted by folder, then name.
pub fn find(kind_id: &str, vendor: &str, name: &str) -> Vec<Found> {
    let mut out = Vec::new();
    for root in preset_roots() {
        let dir = root.join(safe_name(vendor)).join(safe_name(name));
        walk(&dir, &dir, 0, &mut |path, rel| {
            let ok = header_class_id(path).is_some_and(|c| c == canonical_class_id(kind_id));
            if ok && !out.iter().any(|f: &Found| f.path == path) {
                out.push(Found {
                    name: path
                        .file_stem()
                        .map(|s| s.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                    path: path.to_owned(),
                    folder: rel,
                });
            }
        });
    }
    out.sort_by(|a, b| (&a.folder, &a.name).cmp(&(&b.folder, &b.name)));
    out
}

fn walk(base: &Path, dir: &Path, depth: usize, f: &mut dyn FnMut(&Path, String)) {
    if depth > 4 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<PathBuf> = entries.filter_map(|e| e.ok().map(|e| e.path())).collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            walk(base, &p, depth + 1, f);
        } else if p
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("vstpreset"))
        {
            let rel = p
                .parent()
                .and_then(|d| d.strip_prefix(base).ok())
                .map(|d| d.to_string_lossy().replace('\\', "/"))
                .unwrap_or_default();
            f(&p, rel);
        }
    }
}

/// The class id in a preset file's header, without reading the rest.
fn header_class_id(path: &Path) -> Option<String> {
    use std::io::Read;
    let mut h = [0u8; HEADER];
    std::fs::File::open(path).ok()?.read_exact(&mut h).ok()?;
    (&h[..4] == b"VST3")
        .then(|| {
            std::str::from_utf8(&h[8..40])
                .ok()
                .map(|s| s.to_ascii_uppercase())
        })
        .flatten()
}

/// Writes a preset file, making its folder.
pub fn write(path: &Path, p: &Preset) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    std::fs::write(path, to_bytes(p)).map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::decode;

    const CID: &str = "0123456789ABCDEF0123456789ABCDEF";

    fn preset() -> Preset {
        Preset {
            class_id: CID.into(),
            component: vec![1, 2, 3, 4, 5],
            controller: Some(vec![9, 8]),
            info: Some(b"<MetaInfo/>".to_vec()),
        }
    }

    #[test]
    fn round_trips_and_maps_to_device_data() {
        let p = preset();
        let b = to_bytes(&p);
        assert_eq!(&b[..4], b"VST3");
        assert_eq!(&b[8..40], CID.as_bytes());
        assert_eq!(parse(&b), Ok(p.clone()));
        let data = data_entries(&p);
        assert_eq!(data[0].0, STATE_KEY);
        assert_eq!(decode(&data[0].1), Some(vec![1, 2, 3, 4, 5]));
        assert_eq!(decode(&data[1].1), Some(vec![9, 8]));
        let bare = Preset {
            controller: None,
            info: None,
            ..p
        };
        assert_eq!(parse(&to_bytes(&bare)), Ok(bare.clone()));
        assert_eq!(
            data_entries(&bare)[1].1,
            "",
            "no controller state removes it"
        );
    }

    #[test]
    fn reads_the_sdk_layout_with_chunks_in_any_order() {
        // As the SDK writes it: header, Comp, Cont, then the list; here the list names Cont first.
        let mut b = Vec::new();
        b.extend_from_slice(b"VST3");
        b.extend_from_slice(&1i32.to_le_bytes());
        b.extend_from_slice(CID.to_ascii_lowercase().as_bytes());
        b.extend_from_slice(&0i64.to_le_bytes());
        b.extend_from_slice(&[7, 7, 7]); // Comp at 48
        b.extend_from_slice(&[5]); // Cont at 51
        let list = b.len() as i64;
        b[40..48].copy_from_slice(&list.to_le_bytes());
        b.extend_from_slice(b"List");
        b.extend_from_slice(&2i32.to_le_bytes());
        for (id, off, size) in [(b"Cont", 51i64, 1i64), (b"Comp", 48, 3)] {
            b.extend_from_slice(id);
            b.extend_from_slice(&off.to_le_bytes());
            b.extend_from_slice(&size.to_le_bytes());
        }
        let p = parse(&b).unwrap();
        assert_eq!(p.class_id, CID, "lower-case ids read as upper case");
        assert_eq!(p.component, vec![7, 7, 7]);
        assert_eq!(p.controller, Some(vec![5]));

        assert!(parse(b"VST2").is_err());
        assert!(parse(&b[..60]).is_err(), "truncated");
        let mut bad = b.clone();
        bad[list as usize + 8 + 4..list as usize + 8 + 12].copy_from_slice(&1000i64.to_le_bytes());
        assert!(parse(&bad).is_err(), "a chunk past the end");
    }

    #[test]
    fn finds_a_plugins_presets_in_its_vendor_folder() {
        let root = std::env::temp_dir().join(format!("nervess-vstpreset-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::env::set_var(PRESET_DIR_ENV, &root);
        let dir = root.join("Acme").join("Fake Synth");
        write(&dir.join("Init.vstpreset"), &preset()).unwrap();
        write(&dir.join("Bass/Deep.vstpreset"), &preset()).unwrap();
        let other = Preset {
            class_id: "F".repeat(32),
            ..preset()
        };
        write(&dir.join("Other.vstpreset"), &other).unwrap();
        std::fs::write(dir.join("notes.txt"), "x").unwrap();

        let found = find(CID, "Acme", "Fake Synth");
        let names: Vec<(&str, &str)> = found
            .iter()
            .map(|f| (f.folder.as_str(), f.name.as_str()))
            .collect();
        assert_eq!(names, [("", "Init"), ("Bass", "Deep")]);
        assert_eq!(read(&found[1].path).unwrap(), preset());
        assert_eq!(
            user_path("Acme", "Fake Synth", "My: Lead").unwrap(),
            dir.join("My_ Lead.vstpreset")
        );
        std::fs::remove_dir_all(&root).unwrap();
    }
}
