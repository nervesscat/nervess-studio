//! Finding plugins: search paths per OS, file/bundle discovery, and the scan cache.
//!
//! A scan walks the search paths for `.clap` files and `.vst3` bundles, then asks the format's
//! `describe` for the plugins in each. Results (and failures) are cached per file with its
//! modification time, so a rescan only loads files that are new or changed, and a file that
//! failed is not loaded again until it changes.
//!
//! The standard scan ([`load_or_scan`]) describes each file in a scanner subprocess (see
//! [`crate::scanner`]), so a plugin that crashes or hangs while loading takes down the scanner,
//! not the studio. Such a file is *blocked*: kept in the cache as crashed and never loaded in
//! the studio's process until it changes or is unblocked. The user can block files too.

use crate::{clap, lv2, vst3, Format, PluginDesc};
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

static EXTRA_PATHS: std::sync::RwLock<Vec<PathBuf>> = std::sync::RwLock::new(Vec::new());

/// Folders looked in before every other, for every format: the studio's configured plugin
/// paths (`plugins.paths` in its config file, `--plugin-path`).
pub fn set_extra_paths(paths: Vec<PathBuf>) {
    *EXTRA_PATHS.write().unwrap_or_else(|e| e.into_inner()) = paths;
}

/// Where plugins of a format are looked for, in order: the configured extra paths
/// ([`set_extra_paths`]), the format's environment variable (`CLAP_PATH`, `VST3_PATH`), then
/// the user's and the system's standard folders.
pub fn search_paths(format: Format) -> Vec<PathBuf> {
    let mut out = EXTRA_PATHS
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    out.extend(env_paths(match format {
        Format::Clap => "CLAP_PATH",
        Format::Vst3 => "VST3_PATH",
        Format::Lv2 => "LV2_PATH",
    }));
    let home = home();
    #[cfg(target_os = "linux")]
    {
        let (user, system): (&str, &[&str]) = match format {
            Format::Clap => (".clap", &["/usr/lib/clap", "/usr/local/lib/clap"]),
            Format::Vst3 => (".vst3", &["/usr/lib/vst3", "/usr/local/lib/vst3"]),
            Format::Lv2 => (
                ".lv2",
                &[
                    "/usr/lib/lv2",
                    "/usr/local/lib/lv2",
                    "/usr/lib/x86_64-linux-gnu/lv2",
                    "/usr/lib/aarch64-linux-gnu/lv2",
                    "/usr/lib64/lv2",
                ],
            ),
        };
        out.extend(home.map(|h| h.join(user)));
        out.extend(system.iter().map(PathBuf::from));
    }
    #[cfg(target_os = "macos")]
    {
        let dir = match format {
            Format::Clap => "Library/Audio/Plug-Ins/CLAP",
            Format::Vst3 => "Library/Audio/Plug-Ins/VST3",
            Format::Lv2 => "Library/Audio/Plug-Ins/LV2",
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
            Format::Lv2 => "LV2",
        };
        let var = |k: &str| {
            std::env::var_os(k)
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
        };
        // The user's folder: CLAP and VST3 (3.7+) use `%LOCALAPPDATA%\Programs\Common\<fmt>`,
        // LV2 `%APPDATA%\LV2`. Then the machine's, `%COMMONPROGRAMFILES%\<fmt>`, for all three.
        let user = match format {
            Format::Lv2 => var("APPDATA").map(|b| b.join(dir)),
            _ => var("LOCALAPPDATA").map(|b| b.join("Programs").join("Common").join(dir)),
        };
        out.extend(user);
        out.extend(var("COMMONPROGRAMFILES").map(|b| b.join(dir)));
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
    /// Describing it crashed or hung the scanner (`error` says how): it is blocked.
    #[serde(default)]
    pub crashed: bool,
}

/// Why describing a file failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScanFailure {
    pub message: String,
    /// The scanner crashed or hung on it, rather than the file being refused cleanly.
    pub crashed: bool,
}

impl ScanFailure {
    pub fn crashed(message: impl Into<String>) -> ScanFailure {
        ScanFailure {
            message: message.into(),
            crashed: true,
        }
    }
}

impl From<String> for ScanFailure {
    fn from(message: String) -> ScanFailure {
        ScanFailure {
            message,
            crashed: false,
        }
    }
}

/// A file the studio will not load, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Blocked {
    pub path: PathBuf,
    pub reason: String,
    /// Blocked by the user, rather than for crashing the scanner.
    pub by_user: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Cache {
    pub version: u32,
    pub files: Vec<CachedFile>,
    /// Files (or bundles) the user blocked: not loaded, whatever their state.
    #[serde(default)]
    pub blocklist: Vec<PathBuf>,
}

impl Default for Cache {
    fn default() -> Self {
        Self {
            version: CACHE_VERSION,
            files: Vec::new(),
            blocklist: Vec::new(),
        }
    }
}

impl Cache {
    /// Every plugin in the cache, CLAP before VST3 (the scan order); a kind seen twice keeps the
    /// first (a plugin installed both per user and system-wide).
    pub fn plugins(&self) -> Vec<PluginDesc> {
        let mut out: Vec<PluginDesc> = Vec::new();
        for f in &self.files {
            if self.blocklist.contains(&f.path) {
                continue;
            }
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

    /// Every blocked file: the user's blocklist first, then files that crashed the scanner.
    pub fn blocked(&self) -> Vec<Blocked> {
        let user = self.blocklist.iter().map(|p| Blocked {
            path: p.clone(),
            reason: "blocked by the user".into(),
            by_user: true,
        });
        let crashed = self
            .files
            .iter()
            .filter(|f| f.crashed && !self.blocklist.contains(&f.path))
            .map(|f| Blocked {
                path: f.path.clone(),
                reason: f
                    .error
                    .clone()
                    .unwrap_or_else(|| "crashed the scanner".into()),
                by_user: false,
            });
        user.chain(crashed).collect()
    }

    /// Blocks a file: it is no longer loaded, and a rescan does not describe it.
    pub fn block(&mut self, path: &Path) {
        if !self.blocklist.iter().any(|p| p == path) {
            self.blocklist.push(path.to_path_buf());
        }
    }

    /// Lifts a block, the user's or a crash's: the next scan describes the file again.
    /// Returns whether it was blocked.
    pub fn unblock(&mut self, path: &Path) -> bool {
        let was = self.blocklist.iter().any(|p| p == path)
            || self.files.iter().any(|f| f.crashed && f.path == path);
        if was {
            self.blocklist.retain(|p| p != path);
            self.files.retain(|f| f.path != path);
        }
        was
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
/// unchanged and calling `describe` for the rest. Files no longer present are dropped; files
/// on the user's blocklist are listed but never described.
pub fn scan_with<E: Into<ScanFailure>>(
    dirs: &[(Format, Vec<PathBuf>)],
    old: &Cache,
    mut describe: impl FnMut(Format, &Path) -> Result<Vec<PluginDesc>, E>,
) -> Cache {
    let mut cache = Cache {
        blocklist: old.blocklist.clone(),
        ..Cache::default()
    };
    for (format, paths) in dirs {
        for path in find_plugin_files(*format, paths) {
            let modified_ms = modified_ms(&path);
            let reused = old
                .files
                .iter()
                .find(|f| f.format == *format && f.path == path && f.modified_ms == modified_ms);
            let entry = match reused {
                Some(f) => f.clone(),
                None if cache.blocklist.contains(&path) => CachedFile {
                    path,
                    format: *format,
                    modified_ms,
                    plugins: Vec::new(),
                    error: Some("blocked by the user".into()),
                    crashed: false,
                },
                None => {
                    let (plugins, error, crashed) = match describe(*format, &path) {
                        Ok(p) => (p, None, false),
                        Err(e) => {
                            let e = e.into();
                            (Vec::new(), Some(e.message), e.crashed)
                        }
                    };
                    CachedFile {
                        path,
                        format: *format,
                        modified_ms,
                        plugins,
                        error,
                        crashed,
                    }
                }
            };
            cache.files.push(entry);
        }
    }
    cache
}

/// Describes the plugins in one file with the format's host, in this process.
pub fn describe(format: Format, path: &Path) -> Result<Vec<PluginDesc>, String> {
    match format {
        Format::Clap => clap::describe(path),
        Format::Vst3 => vst3::describe(path),
        Format::Lv2 => lv2::describe(path),
    }
}

/// The cache on disk (empty when there is none).
pub fn load_cache() -> Cache {
    cache_path().as_deref().map(Cache::load).unwrap_or_default()
}

fn save_cache(cache: &Cache) {
    if let Some(path) = cache_path() {
        if let Err(e) = cache.save(&path) {
            eprintln!("plugin cache {}: {e}", path.display());
        }
    }
}

/// Changes the cache on disk (to block or unblock a file); the next scan follows it.
pub fn edit_cache<R>(edit: impl FnOnce(&mut Cache) -> R) -> R {
    let mut cache = load_cache();
    let r = edit(&mut cache);
    save_cache(&cache);
    r
}

/// Scans the standard search paths against the cache on disk, describing new and changed files
/// in the scanner subprocess, saves the cache when it changed and returns every plugin found.
pub fn load_or_scan() -> Vec<PluginDesc> {
    let old = load_cache();
    let dirs: Vec<(Format, Vec<PathBuf>)> =
        Format::ALL.iter().map(|f| (*f, search_paths(*f))).collect();
    let cache = scan_with(&dirs, &old, crate::scanner::describe_isolated);
    if cache != old {
        save_cache(&cache);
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
            presets: vec![],
        }
    }

    #[test]
    fn finds_files_and_bundles_and_skips_the_rest() {
        let d = temp_dir("find");
        std::fs::create_dir_all(d.join("Vendor").join("Sub")).unwrap();
        std::fs::write(d.join("a.clap"), b"").unwrap();
        std::fs::write(d.join("Vendor").join("Sub").join("b.CLAP"), b"").unwrap();
        std::fs::write(d.join("notes.txt"), b"").unwrap();
        std::fs::create_dir_all(
            d.join("Vendor")
                .join("C.vst3")
                .join("Contents")
                .join("x86_64-linux"),
        )
        .unwrap();
        std::fs::write(
            d.join("Vendor")
                .join("C.vst3")
                .join("Contents")
                .join("x86_64-linux")
                .join("C.so"),
            b"",
        )
        .unwrap();

        let clap = find_plugin_files(Format::Clap, &[d.clone(), d.join("missing")]);
        assert_eq!(
            clap,
            vec![
                d.join("Vendor").join("Sub").join("b.CLAP"),
                d.join("a.clap")
            ]
        );
        // The bundle is found and not walked into.
        let vst3 = find_plugin_files(Format::Vst3, &[d.clone()]);
        assert_eq!(vst3, vec![d.join("Vendor").join("C.vst3")]);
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
        let mut describe = |f: Format, p: &Path| -> Result<Vec<PluginDesc>, String> {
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
        let file = d.join("cache").join("plugins.json");
        first.save(&file).unwrap();
        let loaded = Cache::load(&file);
        assert_eq!(loaded, first);
        let second = scan_with(&dirs, &loaded, &mut describe);
        assert_eq!(second, first);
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
            Ok::<_, String>(vec![plugin(f, p)])
        });
        assert_eq!(again, 1);
        assert_eq!(third.files.len(), 1);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn crashed_and_user_blocked_files_stay_blocked() {
        let d = temp_dir("blocked");
        for f in ["crash.clap", "good.clap", "mine.clap"] {
            std::fs::write(d.join(f), b"").unwrap();
        }
        let dirs = vec![(Format::Clap, vec![d.clone()])];
        let mut described = Vec::new();
        let mut describe = |f: Format, p: &Path| {
            described.push(p.file_name().unwrap().to_string_lossy().into_owned());
            if p.ends_with("crash.clap") {
                Err(ScanFailure::crashed("the plugin crashed the scanner"))
            } else {
                Ok(vec![plugin(f, p)])
            }
        };
        let mut cache = scan_with(&dirs, &Cache::default(), &mut describe);
        assert_eq!(cache.plugins().len(), 2);
        let blocked = cache.blocked();
        assert_eq!(blocked.len(), 1);
        assert!(blocked[0].path.ends_with("crash.clap") && !blocked[0].by_user);

        // The user blocks a file: its plugins go, and it survives a disk round trip.
        cache.block(&d.join("mine.clap"));
        cache.block(&d.join("mine.clap"));
        assert_eq!(cache.blocklist.len(), 1);
        let ids: Vec<String> = cache.plugins().into_iter().map(|p| p.id).collect();
        assert_eq!(ids, ["good"]);
        let file = d.join("cache/plugins.json");
        cache.save(&file).unwrap();
        let loaded = Cache::load(&file);
        assert_eq!(loaded, cache);

        // A rescan describes nothing: the crash is cached, the block kept.
        let again = scan_with(&dirs, &loaded, &mut describe);
        assert_eq!(again.blocked().len(), 2);
        assert_eq!(again.plugins().len(), 1);

        // Unblocking the crashed file and the user's: both are described on the next scan.
        let mut lifted = again.clone();
        assert!(lifted.unblock(&d.join("crash.clap")));
        assert!(lifted.unblock(&d.join("mine.clap")));
        assert!(!lifted.unblock(&d.join("good.clap")));
        let last = scan_with(&dirs, &lifted, &mut describe);
        assert_eq!(last.plugins().len(), 2);
        assert_eq!(
            described,
            [
                "crash.clap",
                "good.clap",
                "mine.clap",
                "crash.clap",
                "mine.clap"
            ]
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn caches_from_before_the_blocklist_still_load() {
        let d = temp_dir("old-cache");
        let f = d.join("plugins.json");
        std::fs::write(
            &f,
            br#"{"version":1,"files":[{"path":"/a.clap","format":"clap","modified_ms":5,"error":"x"}]}"#,
        )
        .unwrap();
        let c = Cache::load(&f);
        assert_eq!(c.files.len(), 1);
        assert!(!c.files[0].crashed && c.blocklist.is_empty());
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
        #[cfg(windows)]
        if let Some(common) = std::env::var_os("COMMONPROGRAMFILES") {
            assert!(paths.contains(&PathBuf::from(common).join("CLAP")));
            let vst3 = search_paths(Format::Vst3);
            let common = std::env::var_os("COMMONPROGRAMFILES").unwrap();
            assert!(vst3.contains(&PathBuf::from(common).join("VST3")));
        }
        #[cfg(windows)]
        if let Some(appdata) = std::env::var_os("APPDATA") {
            let lv2 = search_paths(Format::Lv2);
            assert!(lv2.contains(&PathBuf::from(appdata).join("LV2")), "{lv2:?}");
        }
        // Configured paths come before everything, for every format.
        set_extra_paths(vec![PathBuf::from("/my/plugins")]);
        let clap = search_paths(Format::Clap);
        let vst3 = search_paths(Format::Vst3);
        set_extra_paths(Vec::new());
        assert_eq!(clap.first(), Some(&PathBuf::from("/my/plugins")));
        assert_eq!(vst3.first(), Some(&PathBuf::from("/my/plugins")));
        assert_eq!(&clap[1..], &paths[..]);
    }
}
