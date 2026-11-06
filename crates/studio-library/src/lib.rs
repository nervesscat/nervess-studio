//! The built-in sample library: drum kits (808/909/707/LinnDrum-style and more), percussion,
//! drum and musical loops at several tempos and keys, bass and chord one-shots, risers,
//! impacts and effects, all rendered from the studio's own instruments and effects (so there is
//! nothing to license) into `<data>/library` as 24-bit FLAC, with a `library.json` manifest of
//! tags, tempo and key.
//!
//! [`index`] keeps the browser's index of the library, imported samples and the user's own
//! folders, with tempo, key and tags from [`analysis`].
//!
//! [`ensure`] generates it on first run (and again when [`VERSION`] changes); every kit folder
//! doubles as a `synth.drumsampler` kit and is saved as a user preset for it.

pub mod analysis;
pub mod index;
pub mod recipes;
pub mod render;

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

/// Bumped whenever the recipes change, so an older library is regenerated.
pub const VERSION: u32 = 2;
/// The manifest's file name inside the library folder.
pub const MANIFEST: &str = "library.json";

/// A sample of the library as the manifest lists it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LibrarySample {
    /// Relative to the library folder, `/`-separated.
    pub path: String,
    pub name: String,
    /// "Drums", "Percussion", "Loops", "Bass", "Stabs", "One-Shots", "Risers", "Impacts", "FX".
    pub category: String,
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bpm: Option<f64>,
    /// "C", "Am", "Eb", ...
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    pub seconds: f64,
    #[serde(default, rename = "loop")]
    pub is_loop: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kit: Option<String>,
}

/// A drum kit folder.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LibraryKit {
    pub name: String,
    /// Relative to the library folder.
    pub folder: String,
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    pub version: u32,
    pub samples: Vec<LibrarySample>,
    pub kits: Vec<LibraryKit>,
}

impl Manifest {
    /// A sample's absolute path, given the library folder.
    pub fn abs(dir: &Path, s: &LibrarySample) -> PathBuf {
        s.path.split('/').fold(dir.to_path_buf(), |p, c| p.join(c))
    }
}

/// `<data>/library`.
pub fn dir(data_dir: &Path) -> PathBuf {
    data_dir.join("library")
}

/// The manifest of a library already generated at this [`VERSION`], if there is one.
pub fn load(data_dir: &Path) -> Option<Manifest> {
    let text = std::fs::read_to_string(dir(data_dir).join(MANIFEST)).ok()?;
    let m: Manifest = serde_json::from_str(&text).ok()?;
    (m.version == VERSION).then_some(m)
}

/// The library's name for a drum sampler preset of a kit.
pub fn kit_preset_name(kit: &str) -> String {
    format!("{kit} (Library)")
}

/// Progress of a generation: samples done of the total.
#[derive(Debug, Default)]
pub struct Progress {
    pub done: AtomicUsize,
    pub total: AtomicUsize,
}

/// Returns the library, generating it first if it is missing or from another [`VERSION`].
pub fn ensure(data_dir: &Path, progress: &Progress) -> std::io::Result<Manifest> {
    // One generation at a time per process.
    static BUSY: Mutex<()> = Mutex::new(());
    let _guard = BUSY.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(m) = load(data_dir) {
        return Ok(m);
    }
    generate(data_dir, progress)
}

/// Renders every recipe into `<data>/library` (replacing what is there), writes the manifest
/// and saves a drum sampler preset per kit. Renders into a temporary folder first, so a crash
/// never leaves half a library behind.
pub fn generate(data_dir: &Path, progress: &Progress) -> std::io::Result<Manifest> {
    let target = dir(data_dir);
    sweep_partials(data_dir, std::time::Duration::from_secs(3600));
    let tmp = data_dir.join(format!("library.partial-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp)?;
    let recipes = recipes::all();
    progress.total.store(recipes.len(), Ordering::Relaxed);
    progress.done.store(0, Ordering::Relaxed);

    // Render on a few threads: each recipe is independent.
    let threads = std::thread::available_parallelism()
        .map_or(2, |n| n.get())
        .clamp(1, 4);
    let next = AtomicUsize::new(0);
    let results: Mutex<Vec<(usize, LibrarySample)>> = Mutex::new(Vec::new());
    let failure: Mutex<Option<std::io::Error>> = Mutex::new(None);
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some(r) = recipes.get(i) else { break };
                match write_one(&tmp, r) {
                    Ok(Some(sample)) => results.lock().unwrap().push((i, sample)),
                    Ok(None) => {}
                    Err(e) => {
                        failure.lock().unwrap().get_or_insert(e);
                    }
                }
                progress.done.fetch_add(1, Ordering::Relaxed);
            });
        }
    });
    if let Some(e) = failure.into_inner().unwrap() {
        let _ = std::fs::remove_dir_all(&tmp);
        return Err(e);
    }
    let mut results = results.into_inner().unwrap();
    results.sort_by_key(|(i, _)| *i);
    let samples: Vec<LibrarySample> = results.into_iter().map(|(_, s)| s).collect();
    let kits = recipes::KITS
        .iter()
        .filter(|k| {
            samples
                .iter()
                .any(|s| s.kit.as_deref() == Some(k.name) && !s.is_loop)
        })
        .map(|k| LibraryKit {
            name: k.name.to_string(),
            folder: format!("Drums/{}", k.name),
            tags: k.tags.iter().map(|t| t.to_string()).collect(),
        })
        .collect();
    let manifest = Manifest {
        version: VERSION,
        samples,
        kits,
    };
    let json = serde_json::to_vec_pretty(&manifest).map_err(std::io::Error::other)?;
    std::fs::write(tmp.join(MANIFEST), json)?;
    if target.exists() {
        std::fs::remove_dir_all(&target)?;
    }
    std::fs::rename(&tmp, &target)?;
    save_kit_presets(data_dir, &manifest);
    Ok(manifest)
}

/// Removes `library.partial-*` folders not touched for `age`: generations a process left
/// behind when it exited mid-way (a short-lived CLI or MCP session).
pub fn sweep_partials(data_dir: &Path, age: std::time::Duration) {
    let Ok(dir) = std::fs::read_dir(data_dir) else {
        return;
    };
    let mine = format!("library.partial-{}", std::process::id());
    for e in dir.filter_map(|e| e.ok()) {
        let name = e.file_name().to_string_lossy().into_owned();
        if !name.starts_with("library.partial-") || name == mine {
            continue;
        }
        let old = e
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|d| d >= age);
        if old {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
}

/// Renders one recipe to FLAC; `None` when it came out silent (a kit without that sound).
fn write_one(dir: &Path, r: &recipes::Recipe) -> std::io::Result<Option<LibrarySample>> {
    let audio = (r.make)();
    if audio.is_empty() || audio.peak() < 1e-4 {
        return Ok(None);
    }
    let rel = format!("{}.flac", r.path);
    let path = rel.split('/').fold(dir.to_path_buf(), |p, c| p.join(c));
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let seconds = (audio.seconds() * 1000.0).round() / 1000.0;
    studio_engine::flac::write(&path, &audio.into_stereo(), 24)?;
    Ok(Some(LibrarySample {
        path: rel,
        name: r.name.clone(),
        category: r.category.to_string(),
        tags: r.tags.clone(),
        bpm: r.bpm,
        key: r.key.clone(),
        seconds,
        is_loop: r.is_loop,
        kit: r.kit.clone(),
    }))
}

/// A `synth.drumsampler` user preset per kit, its `kit` data the kit's folder. Existing presets
/// of the same name are replaced; failures are only logged (the library is still usable).
/// The instruments that load a folder of hits as their `kit`, where registered.
pub const KIT_KINDS: &[&str] = &["synth.drumsampler", "synth.drummachine"];

/// [`KIT_KINDS`] this build has.
pub fn kit_kinds() -> impl Iterator<Item = &'static str> {
    KIT_KINDS
        .iter()
        .copied()
        .filter(|k| studio_synths::infos().any(|i| i.kind == *k))
}

fn save_kit_presets(data_dir: &Path, m: &Manifest) {
    let store = studio_files::presets::PresetStore::new(data_dir);
    let lib = dir(data_dir);
    for (kit, kind) in m
        .kits
        .iter()
        .flat_map(|k| kit_kinds().map(move |kind| (k, kind)))
    {
        let folder = kit.folder.split('/').fold(lib.clone(), |p, c| p.join(c));
        let mut tags = vec!["library".to_string(), "kit".to_string()];
        tags.extend(kit.tags.iter().cloned());
        let preset = studio_files::presets::UserPreset {
            name: kit_preset_name(&kit.name),
            kind: kind.into(),
            tags,
            category: "Kits".into(),
            params: Default::default(),
            data: [("kit".to_string(), folder.to_string_lossy().into_owned())]
                .into_iter()
                .collect(),
            created: 0,
            modified: 0,
        };
        if let Err(e) = store.save_device(preset, true) {
            eprintln!("library: kit preset {}: {e}", kit.name);
        }
    }
}

#[cfg(test)]
mod tests;
