//! The browser's index of sample folders: the built-in library, the samples imported into the
//! studio, and the user's own places. Built on a background thread and kept in a JSON cache
//! (`<data>/browser/index.json`, keyed by path, size and modification time) so a restart only
//! analyses what changed. A watcher polls the indexed folders' modification times and rescans
//! only the folders that changed, with a full sweep every few minutes for files edited in place.
//!
//! Favourites (`favourites.json`) and recently used files (`recent.json`) live beside the cache.

use crate::analysis::{self, Mono};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant, SystemTime};

/// Cache format; a cache of another version is rebuilt.
const CACHE_VERSION: u32 = 3;
/// The most files indexed in all places together.
pub const MAX_FILES: usize = 200_000;
/// Folders deeper than this under a place are not scanned.
const MAX_DEPTH: usize = 16;
/// The most recently used files remembered.
pub const MAX_RECENT: usize = 50;
/// How often the watcher looks at folder modification times.
const POLL: Duration = Duration::from_secs(2);
/// How often everything is swept for files changed in place.
const SWEEP: Duration = Duration::from_secs(300);

/// A folder the browser shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Place {
    pub name: String,
    pub path: PathBuf,
    /// The library and the imported samples: always there, not removable.
    #[serde(default)]
    pub builtin: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileKind {
    Audio,
    Midi,
}

/// One indexed file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub path: PathBuf,
    /// The place it is in, by name, and its path inside it (`/`-separated).
    pub place: String,
    pub rel: String,
    /// The file name without its extension.
    pub name: String,
    pub kind: FileKind,
    pub size: u64,
    /// Seconds since the Unix epoch.
    pub modified: u64,
    pub seconds: f64,
    #[serde(default)]
    pub sample_rate: u32,
    #[serde(default)]
    pub channels: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bpm: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    #[serde(default, rename = "loop")]
    pub is_loop: bool,
    #[serde(default)]
    pub tags: Vec<String>,
    /// The library's category ("Drums", "Loops", ...) or the first folder inside the place.
    #[serde(default)]
    pub category: String,
    /// Tags the user gave it (kept in `user_tags.json`, so a rescan keeps them).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub user_tags: Vec<String>,
    /// Its character (audio only), for [`Index::similar`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sound: Option<analysis::Sound>,
}

impl Entry {
    /// Its tags and the user's.
    pub fn all_tags(&self) -> impl Iterator<Item = &String> {
        self.tags.iter().chain(&self.user_tags)
    }
}

/// The most tags a user gives one file, and the longest tag.
pub const MAX_USER_TAGS: usize = 16;
pub const MAX_TAG_LEN: usize = 32;

/// Tags as stored: trimmed, lowercase, no duplicates, at most [`MAX_USER_TAGS`].
pub fn clean_tags(tags: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for t in tags {
        let t: String = t.trim().to_lowercase().chars().take(MAX_TAG_LEN).collect();
        if !t.is_empty() && !out.contains(&t) && out.len() < MAX_USER_TAGS {
            out.push(t);
        }
    }
    out
}

/// What to look for. Everything is optional; an empty query lists everything.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Query {
    /// Words that must all appear in the name, folders, tags, category or key.
    pub text: String,
    /// Tags that must all be there.
    pub tags: Vec<String>,
    pub place: Option<String>,
    /// Only files under this folder of the place (its `rel` prefix).
    pub folder: Option<String>,
    pub category: Option<String>,
    pub kind: Option<FileKind>,
    pub loops: Option<bool>,
    pub bpm_min: Option<f64>,
    pub bpm_max: Option<f64>,
    /// "Am", "C", ...; relative major/minor do not match.
    pub key: Option<String>,
    pub favourites: bool,
    /// "name" (default), "bpm", "key", "seconds", "modified" (newest first), "path", or
    /// "taste" (most like the favourites and recently used files first).
    pub sort: Option<String>,
    pub offset: usize,
    /// Default 200, at most 2000.
    pub limit: Option<usize>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Results {
    pub total: usize,
    pub entries: Vec<Entry>,
}

/// How far the index is.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Status {
    pub files: usize,
    pub scanning: bool,
    /// Library generation: samples done of total (both 0 when not generating).
    pub library_done: usize,
    pub library_total: usize,
    /// Bumped whenever the index changes, so clients know to refresh.
    pub revision: u64,
    /// New or changed files the running scan analyses: done of total (0 when idle).
    pub analysing_done: usize,
    pub analysing_total: usize,
}

#[derive(Serialize, Deserialize)]
struct Cache {
    version: u32,
    entries: Vec<Entry>,
}

pub struct Index {
    data_dir: PathBuf,
    entries: RwLock<BTreeMap<PathBuf, Entry>>,
    /// Folder → modification time, for the watcher.
    dirs: Mutex<HashMap<PathBuf, SystemTime>>,
    user_places: RwLock<Vec<Place>>,
    scanning: AtomicBool,
    revision: AtomicU64,
    pub library_progress: crate::Progress,
    /// Serialises scans.
    scan_lock: Mutex<()>,
    stop: AtomicBool,
    /// Whether a scan has finished since the index was opened.
    scanned: AtomicBool,
    /// Files being analysed by the running scan: done of total.
    analysing_done: std::sync::atomic::AtomicUsize,
    analysing_total: std::sync::atomic::AtomicUsize,
    user_tags: RwLock<BTreeMap<PathBuf, Vec<String>>>,
}

fn mtime_secs(t: SystemTime) -> u64 {
    t.duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// The file kinds the browser indexes, by extension.
pub fn kind_of(path: &Path) -> Option<FileKind> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    match ext.as_str() {
        "wav" | "flac" => Some(FileKind::Audio),
        "mid" | "midi" => Some(FileKind::Midi),
        _ => None,
    }
}

fn write_json(path: &Path, value: &impl Serialize) -> std::io::Result<()> {
    let bytes = serde_json::to_vec(value).map_err(std::io::Error::other)?;
    studio_files::write_atomic(path, &bytes).map_err(std::io::Error::other)
}

impl Index {
    /// Opens the index of `data_dir`, with what the cache remembers. Nothing is scanned until
    /// [`Index::scan`] or [`Index::start`].
    pub fn open(data_dir: &Path) -> Arc<Self> {
        let dir = data_dir.join("browser");
        let entries = std::fs::read(dir.join("index.json"))
            .ok()
            .and_then(|b| serde_json::from_slice::<Cache>(&b).ok())
            .filter(|c| c.version == CACHE_VERSION)
            .map(|c| c.entries.into_iter().map(|e| (e.path.clone(), e)).collect())
            .unwrap_or_default();
        let places = std::fs::read(dir.join("places.json"))
            .ok()
            .and_then(|b| serde_json::from_slice::<Vec<Place>>(&b).ok())
            .unwrap_or_default();
        let user_tags = std::fs::read(dir.join("user_tags.json"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        Arc::new(Self {
            user_tags: RwLock::new(user_tags),
            data_dir: data_dir.to_path_buf(),
            entries: RwLock::new(entries),
            dirs: Mutex::new(HashMap::new()),
            user_places: RwLock::new(places),
            scanning: AtomicBool::new(false),
            revision: AtomicU64::new(1),
            library_progress: crate::Progress::default(),
            scan_lock: Mutex::new(()),
            stop: AtomicBool::new(false),
            scanned: AtomicBool::new(false),
            analysing_done: Default::default(),
            analysing_total: Default::default(),
        })
    }

    fn browser_dir(&self) -> PathBuf {
        self.data_dir.join("browser")
    }

    /// The built-in places, then the user's.
    pub fn places(&self) -> Vec<Place> {
        let mut out = vec![
            Place {
                name: "Library".into(),
                path: crate::dir(&self.data_dir),
                builtin: true,
            },
            Place {
                name: "Imported".into(),
                path: self.data_dir.join("samples"),
                builtin: true,
            },
        ];
        out.extend(self.user_places.read().unwrap().iter().cloned());
        out
    }

    /// Adds a folder as a place (named after it unless `name` is given). Errors when it is not
    /// a folder or is already a place; returns the place.
    pub fn add_place(&self, path: &Path, name: Option<&str>) -> Result<Place, String> {
        let path = std::path::absolute(path).map_err(|e| e.to_string())?;
        if !path.is_dir() {
            return Err(format!("{} is not a folder", path.display()));
        }
        let name = name
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .map(String::from)
            .or_else(|| path.file_name().map(|n| n.to_string_lossy().into_owned()))
            .unwrap_or_else(|| path.display().to_string());
        let place = {
            let mut places = self.user_places.write().unwrap();
            if self.places_contain(&places, &path, &name) {
                return Err(format!("{} is already a place", path.display()));
            }
            let place = Place {
                name,
                path,
                builtin: false,
            };
            places.push(place.clone());
            write_json(&self.browser_dir().join("places.json"), &*places)
                .map_err(|e| e.to_string())?;
            place
        };
        self.bump();
        Ok(place)
    }

    fn places_contain(&self, user: &[Place], path: &Path, name: &str) -> bool {
        let builtin = [crate::dir(&self.data_dir), self.data_dir.join("samples")];
        builtin.iter().any(|b| b == path)
            || ["Library", "Imported"].contains(&name)
            || user.iter().any(|p| p.path == path || p.name == name)
    }

    /// Removes a user place by name (its files leave the index).
    pub fn remove_place(&self, name: &str) -> Result<(), String> {
        let removed = {
            let mut places = self.user_places.write().unwrap();
            let Some(i) = places.iter().position(|p| p.name == name) else {
                return Err(format!("no place named {name:?} (built-in places stay)"));
            };
            let p = places.remove(i);
            write_json(&self.browser_dir().join("places.json"), &*places)
                .map_err(|e| e.to_string())?;
            p
        };
        self.entries
            .write()
            .unwrap()
            .retain(|_, e| e.place != removed.name);
        self.dirs
            .lock()
            .unwrap()
            .retain(|d, _| !d.starts_with(&removed.path));
        self.bump();
        self.save_cache();
        Ok(())
    }

    fn bump(&self) {
        self.revision.fetch_add(1, Ordering::Relaxed);
    }

    pub fn status(&self) -> Status {
        Status {
            files: self.entries.read().unwrap().len(),
            scanning: self.scanning.load(Ordering::Relaxed),
            library_done: self.library_progress.done.load(Ordering::Relaxed),
            library_total: self.library_progress.total.load(Ordering::Relaxed),
            revision: self.revision.load(Ordering::Relaxed),
            analysing_done: self.analysing_done.load(Ordering::Relaxed),
            analysing_total: self.analysing_total.load(Ordering::Relaxed),
        }
    }

    /// Scans now unless a scan already finished (or is running: then waits for it), so a
    /// search right after start-up sees the files.
    pub fn ensure_scanned(&self) {
        if !self.scanned.load(Ordering::Relaxed) {
            self.scan();
        }
    }

    /// Scans every place now (blocking): new and changed files are analysed, gone ones dropped.
    pub fn scan(&self) {
        let _guard = self.scan_lock.lock().unwrap_or_else(|e| e.into_inner());
        self.scanning.store(true, Ordering::Relaxed);
        let manifest = crate::load(&self.data_dir);
        let mut seen: BTreeSet<PathBuf> = BTreeSet::new();
        let mut dirs = HashMap::new();
        let mut todo: Vec<(Place, PathBuf, FileKind)> = Vec::new();
        for place in self.places() {
            let path = place.path.clone();
            self.scan_dir(&place, &path, 0, &mut seen, &mut dirs, &mut todo);
        }
        // Analysing is the slow part (decoding): new and changed files on a few threads.
        self.analysing_total.store(todo.len(), Ordering::Relaxed);
        self.analysing_done.store(0, Ordering::Relaxed);
        let next = std::sync::atomic::AtomicUsize::new(0);
        let any = AtomicBool::new(false);
        let threads = std::thread::available_parallelism()
            .map_or(2, |n| n.get())
            .clamp(1, 4)
            .min(todo.len().max(1));
        std::thread::scope(|sc| {
            for _ in 0..threads {
                sc.spawn(|| loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some((place, path, kind)) = todo.get(i) else {
                        break;
                    };
                    if self.stop.load(Ordering::Relaxed) {
                        break;
                    }
                    if self.index_file(place, path, *kind, manifest.as_ref()) {
                        any.store(true, Ordering::Relaxed);
                    }
                    // Let clients refresh as a big folder comes in, not only at the end.
                    if self.analysing_done.fetch_add(1, Ordering::Relaxed) % 64 == 63 {
                        self.bump();
                    }
                });
            }
        });
        self.analysing_total.store(0, Ordering::Relaxed);
        self.analysing_done.store(0, Ordering::Relaxed);
        let mut changed = any.load(Ordering::Relaxed);
        {
            let mut entries = self.entries.write().unwrap();
            let before = entries.len();
            entries.retain(|p, _| seen.contains(p));
            changed |= entries.len() != before;
        }
        *self.dirs.lock().unwrap() = dirs;
        self.scanning.store(false, Ordering::Relaxed);
        self.scanned.store(true, Ordering::Relaxed);
        if changed {
            self.bump();
            self.save_cache();
        }
    }

    /// Walks one folder and below: every indexable file is `seen`, and the new or changed
    /// ones (by size and modification time) go on `todo`.
    fn scan_dir(
        &self,
        place: &Place,
        dir: &Path,
        depth: usize,
        seen: &mut BTreeSet<PathBuf>,
        dirs: &mut HashMap<PathBuf, SystemTime>,
        todo: &mut Vec<(Place, PathBuf, FileKind)>,
    ) {
        if depth > MAX_DEPTH || self.stop.load(Ordering::Relaxed) {
            return;
        }
        let Ok(meta) = std::fs::metadata(dir) else {
            return;
        };
        if let Ok(m) = meta.modified() {
            dirs.insert(dir.to_path_buf(), m);
        }
        let Ok(read) = std::fs::read_dir(dir) else {
            return;
        };
        let mut items: Vec<_> = read.filter_map(|e| e.ok()).collect();
        items.sort_by_key(|e| e.file_name());
        for item in items {
            let path = item.path();
            let hidden = item.file_name().to_string_lossy().starts_with('.');
            let Ok(ft) = item.file_type() else { continue };
            if hidden {
                continue;
            }
            if ft.is_dir() {
                // The library's partial renders are not part of it.
                if !item
                    .file_name()
                    .to_string_lossy()
                    .starts_with("library.partial")
                {
                    self.scan_dir(place, &path, depth + 1, seen, dirs, todo);
                }
            } else if let Some(kind) = kind_of(&path) {
                if seen.len() >= MAX_FILES {
                    continue;
                }
                seen.insert(path.clone());
                if self.is_stale(place, &path) {
                    todo.push((place.clone(), path, kind));
                }
            }
        }
    }

    /// Whether a file is new, changed or moved to another place since it was indexed.
    fn is_stale(&self, place: &Place, path: &Path) -> bool {
        let Ok(meta) = std::fs::metadata(path) else {
            return false;
        };
        let modified = meta.modified().map_or(0, mtime_secs);
        !self.entries.read().unwrap().get(path).is_some_and(|e| {
            e.size == meta.len() && e.modified == modified && e.place == place.name
        })
    }

    /// (Re)indexes one file if it is new or changed; true when it was.
    fn index_file(
        &self,
        place: &Place,
        path: &Path,
        kind: FileKind,
        manifest: Option<&crate::Manifest>,
    ) -> bool {
        let Ok(meta) = std::fs::metadata(path) else {
            return false;
        };
        let size = meta.len();
        let modified = meta.modified().map_or(0, mtime_secs);
        if let Some(e) = self.entries.read().unwrap().get(path) {
            if e.size == size && e.modified == modified && e.place == place.name {
                return false;
            }
        }
        let Some(mut entry) = describe(place, path, kind, size, modified, manifest) else {
            return false;
        };
        entry.user_tags = self
            .user_tags
            .read()
            .unwrap()
            .get(path)
            .cloned()
            .unwrap_or_default();
        self.entries
            .write()
            .unwrap()
            .insert(path.to_path_buf(), entry);
        true
    }

    /// Folders whose modification time moved since the last look (or that are new or gone).
    fn changed_dirs(&self) -> Vec<PathBuf> {
        let dirs = self.dirs.lock().unwrap();
        let mut out: Vec<PathBuf> = dirs
            .iter()
            .filter(|(d, t)| std::fs::metadata(d).and_then(|m| m.modified()).ok() != Some(**t))
            .map(|(d, _)| d.clone())
            .collect();
        for p in self.places() {
            if !dirs.contains_key(&p.path) && p.path.is_dir() {
                out.push(p.path);
            }
        }
        out
    }

    /// Rescans the folders that changed (their files, and new subfolders); true if any did.
    pub fn refresh_changed(&self) -> bool {
        let changed = self.changed_dirs();
        if changed.is_empty() {
            return false;
        }
        // Simplest correct answer: a full scan only touches files whose size or time moved, so
        // it is cheap next to analysing; the folders' times tell us when to run it.
        self.scan();
        true
    }

    /// Starts the background thread: generates the library if needed, scans, then watches.
    pub fn start(self: &Arc<Self>) -> std::thread::JoinHandle<()> {
        let me = Arc::clone(self);
        std::thread::Builder::new()
            .name("sample-index".into())
            .spawn(move || {
                lower_to_idle_priority();
                me.scan();
                if crate::load(&me.data_dir).is_none() {
                    if let Err(e) = crate::ensure(&me.data_dir, &me.library_progress) {
                        eprintln!("library: {e}");
                    }
                    me.library_progress.total.store(0, Ordering::Relaxed);
                    me.library_progress.done.store(0, Ordering::Relaxed);
                    me.scan();
                }
                let mut last_sweep = Instant::now();
                while !me.stop.load(Ordering::Relaxed) {
                    std::thread::sleep(POLL);
                    if last_sweep.elapsed() >= SWEEP {
                        me.scan();
                        last_sweep = Instant::now();
                    } else {
                        me.refresh_changed();
                    }
                }
            })
            .expect("spawn the sample index thread")
    }

    /// Asks the background thread to finish.
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    fn save_cache(&self) {
        let cache = Cache {
            version: CACHE_VERSION,
            entries: self.entries.read().unwrap().values().cloned().collect(),
        };
        if let Err(e) = write_json(&self.browser_dir().join("index.json"), &cache) {
            eprintln!("sample index: {e}");
        }
    }

    pub fn get(&self, path: &Path) -> Option<Entry> {
        self.entries.read().unwrap().get(path).cloned()
    }

    /// Entries matching `q`, sorted, one page of them.
    pub fn search(&self, q: &Query) -> Results {
        let favs = if q.favourites {
            self.favourites()
        } else {
            BTreeSet::new()
        };
        let taste = (q.sort.as_deref() == Some("taste")).then(|| self.taste_weights());
        let words: Vec<String> = q
            .text
            .to_lowercase()
            .split_whitespace()
            .map(String::from)
            .collect();
        let tags: Vec<String> = q.tags.iter().map(|t| t.to_lowercase()).collect();
        let key = q.key.as_deref().and_then(analysis::parse_key);
        let entries = self.entries.read().unwrap();
        let mut hits: Vec<&Entry> = entries
            .values()
            .filter(|e| {
                if q.favourites && !favs.contains(&e.path) {
                    return false;
                }
                if q.place.as_ref().is_some_and(|p| *p != e.place)
                    || q.kind.is_some_and(|k| k != e.kind)
                    || q.loops.is_some_and(|l| l != e.is_loop)
                    || q.category
                        .as_ref()
                        .is_some_and(|c| !c.eq_ignore_ascii_case(&e.category))
                    || q.folder.as_ref().is_some_and(|f| {
                        let f = f.trim_matches('/');
                        !f.is_empty() && !e.rel.starts_with(&format!("{f}/"))
                    })
                {
                    return false;
                }
                if q.bpm_min.is_some() || q.bpm_max.is_some() {
                    let Some(b) = e.bpm else { return false };
                    if q.bpm_min.is_some_and(|m| b < m) || q.bpm_max.is_some_and(|m| b > m) {
                        return false;
                    }
                }
                if let Some(k) = key {
                    if e.key.as_deref().and_then(analysis::parse_key) != Some(k) {
                        return false;
                    }
                }
                if !tags.iter().all(|t| e.all_tags().any(|x| x == t)) {
                    return false;
                }
                if words.is_empty() {
                    return true;
                }
                let hay = format!(
                    "{} {} {} {} {} {}",
                    e.rel,
                    e.tags.join(" "),
                    e.user_tags.join(" "),
                    e.category,
                    e.key.as_deref().unwrap_or(""),
                    e.place
                )
                .to_lowercase();
                words.iter().all(|w| hay.contains(w.as_str()))
            })
            .collect();
        let by_name = |a: &&Entry, b: &&Entry| {
            a.name
                .to_lowercase()
                .cmp(&b.name.to_lowercase())
                .then(a.path.cmp(&b.path))
        };
        match q.sort.as_deref().unwrap_or("name") {
            "bpm" => hits.sort_by(|a, b| {
                a.bpm
                    .unwrap_or(f64::MAX)
                    .total_cmp(&b.bpm.unwrap_or(f64::MAX))
                    .then(by_name(a, b))
            }),
            "key" => hits.sort_by(|a, b| {
                let k = |e: &Entry| {
                    e.key
                        .as_deref()
                        .and_then(analysis::parse_key)
                        .map_or((99, false), |k| k)
                };
                k(a).cmp(&k(b)).then(by_name(a, b))
            }),
            "seconds" => hits.sort_by(|a, b| a.seconds.total_cmp(&b.seconds).then(by_name(a, b))),
            "modified" => hits.sort_by(|a, b| b.modified.cmp(&a.modified).then(by_name(a, b))),
            "path" => hits.sort_by(|a, b| (&a.place, &a.rel).cmp(&(&b.place, &b.rel))),
            "taste" => {
                let w = taste.unwrap_or_default();
                let score = |e: &Entry| -> f64 {
                    let tags: BTreeSet<&String> = e.all_tags().collect();
                    tags.iter()
                        .map(|t| w.get(*t).copied().unwrap_or(0.0))
                        .sum::<f64>()
                        + w.get(&format!("category:{}", e.category))
                            .copied()
                            .unwrap_or(0.0)
                };
                hits.sort_by(|a, b| score(b).total_cmp(&score(a)).then(by_name(a, b)))
            }
            _ => hits.sort_by(by_name),
        }
        let limit = q.limit.unwrap_or(200).min(2000);
        Results {
            total: hits.len(),
            entries: hits
                .into_iter()
                .skip(q.offset)
                .take(limit)
                .cloned()
                .collect(),
        }
    }

    /// The `n` audio files that sound most like `path`'s (character, length, loop or not, tempo,
    /// category and tags), closest first, with their distance (0 = alike).
    pub fn similar(&self, path: &Path, n: usize) -> Option<Vec<(f64, Entry)>> {
        let entries = self.entries.read().unwrap();
        let me = entries.get(path)?;
        let mut out: Vec<(f64, Entry)> = entries
            .values()
            .filter(|e| e.path != me.path && e.kind == FileKind::Audio)
            .filter_map(|e| distance(me, e).map(|d| (d, e.clone())))
            .collect();
        out.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.name.cmp(&b.1.name)));
        out.truncate(n);
        Some(out)
    }

    /// What the human reaches for, as weights per tag (and `category:<name>`): favourites count
    /// twice, recently used files once, each spread over its tags. Empty with no history.
    pub fn taste_weights(&self) -> HashMap<String, f64> {
        let favs = self.favourites();
        let recent = self.read_list("recent.json");
        let entries = self.entries.read().unwrap();
        let mut w: HashMap<String, f64> = HashMap::new();
        let mut add = |e: &Entry, weight: f64| {
            let tags: BTreeSet<&String> = e.all_tags().collect();
            let n = tags.len().max(1) as f64;
            for t in tags {
                *w.entry(t.clone()).or_default() += weight / n;
            }
            if !e.category.is_empty() {
                *w.entry(format!("category:{}", e.category)).or_default() += weight * 0.5;
            }
        };
        for p in &favs {
            if let Some(e) = entries.get(p) {
                add(e, 2.0);
            }
        }
        for p in &recent {
            if let Some(e) = entries.get(p) {
                add(e, 1.0);
            }
        }
        w
    }

    /// Every tag in the index with how many files carry it, most used first.
    pub fn tags(&self) -> Vec<(String, usize)> {
        let mut counts: HashMap<String, usize> = HashMap::new();
        for e in self.entries.read().unwrap().values() {
            for t in e.all_tags() {
                *counts.entry(t.clone()).or_default() += 1;
            }
        }
        let mut v: Vec<_> = counts.into_iter().collect();
        v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        v
    }

    /// Replaces the user's tags of an indexed file; returns them as stored.
    pub fn set_user_tags(&self, path: &Path, tags: &[String]) -> Result<Vec<String>, String> {
        if self.get(path).is_none() {
            return Err(format!("{} is not in the browser", path.display()));
        }
        let tags = clean_tags(tags);
        {
            let mut map = self.user_tags.write().unwrap();
            if tags.is_empty() {
                map.remove(path);
            } else {
                map.insert(path.to_path_buf(), tags.clone());
            }
            write_json(&self.browser_dir().join("user_tags.json"), &*map)
                .map_err(|e| e.to_string())?;
        }
        if let Some(e) = self.entries.write().unwrap().get_mut(path) {
            e.user_tags = tags.clone();
        }
        self.bump();
        self.save_cache();
        Ok(tags)
    }

    fn read_list(&self, file: &str) -> Vec<PathBuf> {
        std::fs::read(self.browser_dir().join(file))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn favourites(&self) -> BTreeSet<PathBuf> {
        self.read_list("favourites.json").into_iter().collect()
    }

    pub fn set_favourite(&self, path: &Path, on: bool) -> std::io::Result<()> {
        let mut favs = self.favourites();
        let changed = if on {
            favs.insert(path.to_path_buf())
        } else {
            favs.remove(path)
        };
        if changed {
            write_json(&self.browser_dir().join("favourites.json"), &favs)?;
            self.bump();
        }
        Ok(())
    }

    /// Recently used files, latest first (only those still indexed).
    pub fn recent(&self) -> Vec<Entry> {
        let entries = self.entries.read().unwrap();
        self.read_list("recent.json")
            .iter()
            .filter_map(|p| entries.get(p).cloned())
            .collect()
    }

    /// Marks a file used (placed, loaded, previewed by a human).
    pub fn touch_recent(&self, path: &Path) -> std::io::Result<()> {
        let mut list = self.read_list("recent.json");
        list.retain(|p| p != path);
        list.insert(0, path.to_path_buf());
        list.truncate(MAX_RECENT);
        write_json(&self.browser_dir().join("recent.json"), &list)?;
        self.bump();
        Ok(())
    }

    /// The place and path inside it of a file, if it is under one.
    pub fn locate(&self, path: &Path) -> Option<(Place, String)> {
        self.places()
            .into_iter()
            .filter(|p| path.starts_with(&p.path))
            .max_by_key(|p| p.path.as_os_str().len())
            .map(|p| {
                let rel = path
                    .strip_prefix(&p.path)
                    .map(|r| {
                        r.components()
                            .map(|c| c.as_os_str().to_string_lossy())
                            .collect::<Vec<_>>()
                            .join("/")
                    })
                    .unwrap_or_default();
                (p, rel)
            })
    }
}

/// Puts the calling thread in the idle scheduling class (Linux `SCHED_IDLE`), so the first-launch
/// library render and the scans only use cycles the audio and UI threads leave free. Threads it
/// spawns inherit the class. Best effort: elsewhere, or if the kernel refuses, the thread keeps
/// its normal priority.
pub(crate) fn lower_to_idle_priority() {
    #[cfg(target_os = "linux")]
    {
        // SAFETY: a zeroed sched_param is valid, and pid 0 names the calling thread on Linux.
        let param = libc::sched_param { sched_priority: 0 };
        let _ = unsafe { libc::sched_setscheduler(0, libc::SCHED_IDLE, &param) };
    }
}

/// The process's index of `data_dir`, opened once and shared by the server and the MCP tools;
/// its background thread starts with the first call.
pub fn shared(data_dir: &Path) -> Arc<Index> {
    static ALL: std::sync::OnceLock<Mutex<HashMap<PathBuf, Arc<Index>>>> =
        std::sync::OnceLock::new();
    let key = std::path::absolute(data_dir).unwrap_or_else(|_| data_dir.to_path_buf());
    let mut all = ALL.get_or_init(Default::default).lock().unwrap();
    all.entry(key.clone())
        .or_insert_with(|| {
            let index = Index::open(&key);
            index.start();
            index
        })
        .clone()
}

/// How unlike two audio files are (0 = alike); `None` without sound features.
pub fn distance(a: &Entry, b: &Entry) -> Option<f64> {
    let (sa, sb) = (a.sound?, b.sound?);
    let log2 = |x: f64, y: f64| (x.max(1e-3) / y.max(1e-3)).log2().abs();
    // Zero-crossing brightness swings with a loop's hat pattern: a light weight.
    let mut d =
        0.6 * log2(
            sa.brightness_hz as f64 + 20.0,
            sb.brightness_hz as f64 + 20.0,
        ) + 1.5 * (sa.sustain - sb.sustain).abs() as f64
            + 0.5 * log2(a.seconds + 0.05, b.seconds + 0.05);
    if a.is_loop && b.is_loop {
        // A loop's loudest hit can be anywhere in it: attack says nothing; tempo does.
        if let (Some(x), Some(y)) = (a.bpm, b.bpm) {
            // Half and double time count as close.
            let r = log2(x, y);
            d += 2.0 * (r - r.round()).abs();
        }
    } else {
        d += 0.5 * log2(sa.attack_ms as f64 + 5.0, sb.attack_ms as f64 + 5.0);
    }
    if a.is_loop != b.is_loop {
        d += 1.5;
    }
    // Tonal (it has a key) against percussive.
    if a.key.is_some() != b.key.is_some() {
        d += 0.6;
    }
    if !a.category.is_empty() && a.category != b.category {
        d += 0.4;
    }
    let ta: Vec<&String> = a.all_tags().collect();
    let shared = b.all_tags().filter(|t| ta.contains(t)).count();
    d -= 0.15 * shared.min(6) as f64;
    Some((d.max(0.0) * 1000.0).round() / 1000.0)
}

/// Analyses one file into an entry; `None` if it cannot be read.
fn describe(
    place: &Place,
    path: &Path,
    kind: FileKind,
    size: u64,
    modified: u64,
    manifest: Option<&crate::Manifest>,
) -> Option<Entry> {
    let rel = path
        .strip_prefix(&place.path)
        .ok()?
        .components()
        .map(|c| c.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/");
    let name = path.file_stem()?.to_string_lossy().into_owned();
    let first_folder = rel
        .split_once('/')
        .map(|(f, _)| f.to_string())
        .unwrap_or_default();
    let mut entry = Entry {
        path: path.to_path_buf(),
        place: place.name.clone(),
        rel: rel.clone(),
        name: name.clone(),
        kind,
        size,
        modified,
        seconds: 0.0,
        sample_rate: 0,
        channels: 0,
        bpm: None,
        key: None,
        is_loop: false,
        tags: analysis::tags_of(&rel),
        category: first_folder,
        user_tags: Vec::new(),
        sound: None,
    };
    match kind {
        FileKind::Midi => {
            let bytes = std::fs::read(path).ok()?;
            let imp = studio_files::midi::import(&Default::default(), &bytes, &Default::default())
                .ok()?;
            let bpm = imp.tempo_bpm.unwrap_or(120.0);
            entry.seconds = imp.length_beats * 60.0 / bpm;
            entry.bpm = imp.tempo_bpm;
            entry.is_loop = true;
            if !entry.tags.iter().any(|t| t == "midi") {
                entry.tags.push("midi".into());
            }
        }
        FileKind::Audio => {
            let (sample_rate, channels, _, seconds) =
                studio_files::samples::probe_file(path).ok()?;
            entry.sample_rate = sample_rate;
            entry.channels = channels;
            entry.seconds = (seconds * 1000.0).round() / 1000.0;
            // The library knows its own samples.
            let lib = manifest.and_then(|m| {
                (place.builtin && place.name == "Library")
                    .then(|| m.samples.iter().find(|s| s.path == rel))
                    .flatten()
            });
            let buf = studio_synths::sampler::load_wav(path).ok()?;
            let n = buf
                .len()
                .min((analysis::MAX_SECONDS * buf.rate as f64) as usize);
            let mono: Vec<f32> = if buf.right.is_empty() {
                buf.left[..n].to_vec()
            } else {
                (0..n).map(|i| 0.5 * (buf.left[i] + buf.right[i])).collect()
            };
            let mono = Mono {
                samples: &mono,
                rate: buf.rate,
            };
            entry.sound = Some(analysis::sound_of(&mono));
            if let Some(s) = lib {
                entry.name = s.name.clone();
                entry.bpm = s.bpm;
                entry.key = s.key.clone();
                entry.is_loop = s.is_loop;
                entry.category = s.category.clone();
                for t in &s.tags {
                    if !entry.tags.contains(t) {
                        entry.tags.push(t.clone());
                    }
                }
            } else {
                let found = analysis::analyse(&mono, seconds, &name);
                entry.bpm = found.bpm;
                entry.key = found.key;
                entry.is_loop = found.is_loop;
                if found.is_loop && !entry.tags.iter().any(|t| t == "loop") {
                    entry.tags.push("loop".into());
                }
                if !found.is_loop && seconds < 4.0 && !entry.tags.iter().any(|t| t == "one-shot") {
                    entry.tags.push("one-shot".into());
                }
            }
        }
    }
    Some(entry)
}

#[cfg(test)]
mod tests;
