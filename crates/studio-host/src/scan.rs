//! Finding plugins: search paths per OS, file/bundle discovery, and the scan cache.
//!
//! A scan walks the search paths for `.clap` files and `.vst3` bundles, then asks the format's
//! `describe` for the plugins in each. Results (and failures) are cached per file with its
//! modification time, so a rescan only loads files that are new or changed, and a file that
//! failed is not loaded again until it changes.

use crate::{clap, vst3, Format, PluginDesc};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

/// Bump when [`PluginDesc`] changes shape, so old caches are rebuilt instead of misread.
pub const CACHE_VERSION: u32 = 1;

/// How deep the walk goes below a search path (vendors nest folders; bundles are not entered).
const MAX_DEPTH: usize = 6;

fn home() -> Option<PathBuf> {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
}

fn env_paths(var: &str) -> Vec<PathBuf> {
    std::env::var_os(var)
        .map(|v| {
            std::env::split_paths(&v)
                .filter(|p| !p.as_os_str().is_empty())
                .collect()
        })
        .unwrap_or_default()
}

/// Where plugins of a format are looked for, in order: the format's environment variable
/// (`CLAP_PATH`, `VST3_PATH`) first, then the user's and the system's standard folders.
pub fn search_paths(format: Format) -> Vec<PathBuf> {
    let mut out = env_paths(match format {
        Format::Clap => "CLAP_PATH",
        Format::Vst3 => "VST3_PATH",
    });
    let home = home();
    #[cfg(target_os = "linux")]
    {
        let (user, system): (&str, &[&str]) = match format {
            Format::Clap => (".clap", &["/usr/lib/clap", "/usr/local/lib/clap"]),
            Format::Vst3 => (".vst3", &["/usr/lib/vst3", "/usr/local/lib/vst3"]),
        };
        out.extend(home.map(|h| h.join(user)));
        out.extend(system.iter().map(PathBuf::from));
    }
    #[cfg(target_os = "macos")]
    {
        let dir = match format {
            Format::Clap => "Library/Audio/Plug-Ins/CLAP",
            Format::Vst3 => "Library/Audio/Plug-Ins/VST3",
        };
        out.extend(home.map(|h| h.join(dir)));
        out.push(Path::new("/").join(dir));
    }
    #[cfg(windows)]
    {
        let _ = home;
        let dir = match format {
            Format::Clap => "CLAP",
            Format::Vst3 => "VST3",
        };
        for var in ["LOCALAPPDATA", "COMMONPROGRAMFILES"] {
            if let Some(base) = std::env::var_os(var) {
                let base = PathBuf::from(base);
                out.push(if var == "LOCALAPPDATA" {
                    base.join("Programs").join("Common").join(dir)
                } else {
                    base.join(dir)
                });
            }
        }
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    let _ = home;
    let mut seen = Vec::new();
    out.retain(|p| {
        let new = !seen.contains(p);
        seen.push(p.clone());
        new
    });
    out
}

fn has_extension(p: &Path, ext: &str) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case(ext))
}

/// The plugin files (CLAP: `.clap` files, or bundles on macOS) and bundles (VST3: `.vst3`
/// directories, or single `.vst3` files as older Windows plugins ship) under `dirs`, sorted.
/// Missing or unreadable folders are skipped.
pub fn find_plugin_files(format: Format, dirs: &[PathBuf]) -> Vec<PathBuf> {
    fn walk(dir: &Path, ext: &str, depth: usize, out: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for e in entries.flatten() {
            let p = e.path();
            if has_extension(&p, ext) {
                out.push(p);
            } else if depth < MAX_DEPTH && p.is_dir() {
                walk(&p, ext, depth + 1, out);
            }
        }
    }
    let mut out = Vec::new();
    for d in dirs {
        if has_extension(d, format.extension()) {
            out.push(d.clone());
        } else {
            walk(d, format.extension(), 0, &mut out);
        }
    }
    out.sort();
    out.dedup();
    out
}

/// Latest modification time (ms since the epoch) of a file, or of anything inside a bundle.
pub fn modified_ms(p: &Path) -> u64 {
    fn mtime(p: &Path) -> u64 {
        std::fs::metadata(p)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_millis() as u64)
    }
    fn walk(p: &Path, depth: usize) -> u64 {
        let mut latest = mtime(p);
        if depth < MAX_DEPTH && p.is_dir() {
            if let Ok(entries) = std::fs::read_dir(p) {
                for e in entries.flatten() {
                    latest = latest.max(walk(&e.path(), depth + 1));
                }
            }
        }
        latest
    }
    walk(p, 0)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CachedFile {
    pub path: PathBuf,
    pub format: Format,
    pub modified_ms: u64,
    #[serde(default)]
    pub plugins: Vec<PluginDesc>,
    /// Why describing it failed; the file is not loaded again until it changes.
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Cache {
    pub version: u32,
    pub files: Vec<CachedFile>,
}

impl Default for Cache {
    fn default() -> Self {
        Self {
            version: CACHE_VERSION,
            files: Vec::new(),
        }
    }
}

impl Cache {
    /// Every plugin in the cache, CLAP before VST3 (the scan order); a kind seen twice keeps the
    /// first (a plugin installed both per user and system-wide).
    pub fn plugins(&self) -> Vec<PluginDesc> {
        let mut out: Vec<PluginDesc> = Vec::new();
        for f in &self.files {
            for p in &f.plugins {
                if !out.iter().any(|o| o.format == p.format && o.id == p.id) {
                    out.push(p.clone());
                }
            }
        }
        out
    }

    /// Files that failed to describe, with the reason.
    pub fn errors(&self) -> impl Iterator<Item = (&Path, &str)> {
        self.files
            .iter()
            .filter_map(|f| f.error.as_deref().map(|e| (f.path.as_path(), e)))
    }

    /// Reads a cache file; a missing, unreadable or old-version file is an empty cache.
    pub fn load(path: &Path) -> Cache {
        std::fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice::<Cache>(&b).ok())
            .filter(|c| c.version == CACHE_VERSION)
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(self)?)?;
        std::fs::rename(tmp, path)
    }
}

/// Where the scan cache lives: `$NERVESS_STUDIO_PLUGIN_CACHE`, else the user's cache folder
/// (`$XDG_CACHE_HOME` or `~/.cache` on Linux, `%LOCALAPPDATA%` on Windows,
/// `~/Library/Caches` on macOS) under `nervess-studio/plugins.json`.
pub fn cache_path() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("NERVESS_STUDIO_PLUGIN_CACHE") {
        return Some(PathBuf::from(p));
    }
    let base = if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        home().map(|h| h.join("Library").join("Caches"))
    } else {
        std::env::var_os("XDG_CACHE_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| home().map(|h| h.join(".cache")))
    }?;
    Some(base.join("nervess-studio").join("plugins.json"))
}

/// Scans `dirs` per format, reusing `old`'s entry for every file whose modification time is
/// unchanged and calling `describe` for the rest. Files no longer present are dropped.
pub fn scan_with(
    dirs: &[(Format, Vec<PathBuf>)],
    old: &Cache,
    mut describe: impl FnMut(Format, &Path) -> Result<Vec<PluginDesc>, String>,
) -> Cache {
    let mut cache = Cache::default();
    for (format, paths) in dirs {
        for path in find_plugin_files(*format, paths) {
            let modified_ms = modified_ms(&path);
            let reused = old
                .files
                .iter()
                .find(|f| f.format == *format && f.path == path && f.modified_ms == modified_ms);
            let entry = match reused {
                Some(f) => f.clone(),
                None => {
                    let (plugins, error) = match describe(*format, &path) {
                        Ok(p) => (p, None),
                        Err(e) => (Vec::new(), Some(e)),
                    };
                    CachedFile {
                        path,
                        format: *format,
                        modified_ms,
                        plugins,
                        error,
                    }
                }
            };
            cache.files.push(entry);
        }
    }
    cache
}

/// Describes the plugins in one file with the format's host.
pub fn describe(format: Format, path: &Path) -> Result<Vec<PluginDesc>, String> {
    match format {
        Format::Clap => clap::describe(path),
        Format::Vst3 => vst3::describe(path),
    }
}

/// Scans the standard search paths against the cache on disk, saves the cache when it changed
/// and returns every plugin found.
pub fn load_or_scan() -> Vec<PluginDesc> {
    let path = cache_path();
    let old = path.as_deref().map(Cache::load).unwrap_or_default();
    let dirs: Vec<(Format, Vec<PathBuf>)> =
        Format::ALL.iter().map(|f| (*f, search_paths(*f))).collect();
    let cache = scan_with(&dirs, &old, describe);
    if let Some(path) = &path {
        if cache != old {
            if let Err(e) = cache.save(path) {
                eprintln!("plugin cache {}: {e}", path.display());
            }
        }
    }
    for (path, e) in cache.errors() {
        eprintln!("plugin {}: {e}", path.display());
    }
    cache.plugins()
}

#[cfg(test)]
mod tests {
    use super::*;
    use studio_device::DeviceRole;

    fn temp_dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("studio-host-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn plugin(format: Format, path: &Path) -> PluginDesc {
        PluginDesc {
            format,
            id: path.file_stem().unwrap().to_string_lossy().into(),
            name: "P".into(),
            vendor: String::new(),
            version: String::new(),
            role: DeviceRole::Effect,
            category: String::new(),
            description: String::new(),
            path: path.to_path_buf(),
            params: vec![],
        }
    }

    #[test]
    fn finds_files_and_bundles_and_skips_the_rest() {
        let d = temp_dir("find");
        std::fs::create_dir_all(d.join("Vendor/Sub")).unwrap();
        std::fs::write(d.join("a.clap"), b"").unwrap();
        std::fs::write(d.join("Vendor/Sub/b.CLAP"), b"").unwrap();
        std::fs::write(d.join("notes.txt"), b"").unwrap();
        std::fs::create_dir_all(d.join("Vendor/C.vst3/Contents/x86_64-linux")).unwrap();
        std::fs::write(d.join("Vendor/C.vst3/Contents/x86_64-linux/C.so"), b"").unwrap();

        let clap = find_plugin_files(Format::Clap, &[d.clone(), d.join("missing")]);
        assert_eq!(clap, vec![d.join("Vendor/Sub/b.CLAP"), d.join("a.clap")]);
        // The bundle is found and not walked into.
        let vst3 = find_plugin_files(Format::Vst3, &[d.clone()]);
        assert_eq!(vst3, vec![d.join("Vendor/C.vst3")]);
        assert!(find_plugin_files(Format::Clap, &[]).is_empty());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn cache_skips_unchanged_files_and_remembers_failures() {
        let d = temp_dir("cache");
        std::fs::write(d.join("good.clap"), b"").unwrap();
        std::fs::write(d.join("bad.clap"), b"").unwrap();
        let dirs = vec![(Format::Clap, vec![d.clone()])];
        let mut calls = 0;
        let mut describe = |f: Format, p: &Path| {
            calls += 1;
            if p.ends_with("bad.clap") {
                Err("no entry point".to_string())
            } else {
                Ok(vec![plugin(f, p)])
            }
        };
        let first = scan_with(&dirs, &Cache::default(), &mut describe);
        assert_eq!(first.plugins().len(), 1);
        assert_eq!(first.errors().count(), 1);

        // Round trip through disk, then rescan: nothing is loaded again.
        let file = d.join("cache/plugins.json");
        first.save(&file).unwrap();
        let loaded = Cache::load(&file);
        assert_eq!(loaded, first);
        let second = scan_with(&dirs, &loaded, &mut describe);
        assert_eq!(second, first);
        drop(describe);
        assert_eq!(calls, 2);

        // A removed file drops out; a changed file is described again.
        std::fs::remove_file(d.join("bad.clap")).unwrap();
        let mut stale = second.clone();
        for f in &mut stale.files {
            if f.path.ends_with("good.clap") {
                f.modified_ms = 1;
            }
        }
        let mut again = 0;
        let third = scan_with(&dirs, &stale, |f, p| {
            again += 1;
            Ok(vec![plugin(f, p)])
        });
        assert_eq!(again, 1);
        assert_eq!(third.files.len(), 1);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn old_or_broken_caches_are_empty() {
        let d = temp_dir("broken");
        let f = d.join("plugins.json");
        assert_eq!(Cache::load(&f), Cache::default());
        std::fs::write(&f, b"{not json").unwrap();
        assert_eq!(Cache::load(&f), Cache::default());
        std::fs::write(&f, br#"{"version":0,"files":[]}"#).unwrap();
        assert_eq!(Cache::load(&f).version, CACHE_VERSION);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn search_paths_include_the_env_var_first() {
        // Only checks the shape: the standard folders depend on the machine.
        let paths = search_paths(Format::Clap);
        if let Some(v) = std::env::var_os("CLAP_PATH") {
            let first = std::env::split_paths(&v).next();
            assert_eq!(paths.first(), first.as_ref());
        }
        #[cfg(target_os = "linux")]
        assert!(paths.contains(&PathBuf::from("/usr/lib/clap")));
    }
}
