//! The library file and the operations on it.

use crate::bundle;
use crate::catalog;
use crate::model::*;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};

/// Linked files up to this size are hashed when added.
const MAX_HASHED: u64 = 256 << 20;

static HOME: std::sync::RwLock<Option<Library>> = std::sync::RwLock::new(None);

/// The library file's format version.
pub const VERSION: u32 = 1;

#[derive(Debug, Default, Serialize, Deserialize)]
struct File {
    version: u32,
    entries: Vec<Entry>,
    /// Ids of discovered banks the user removed: a later discovery run does not bring them back.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    dismissed: Vec<String>,
}

/// The library of one data dir. Cheap: it reads the file on every call, so the studio, the
/// offline tools and the plugin always agree.
#[derive(Debug, Clone)]
pub struct Library {
    root: PathBuf,
    /// Where the app's bundled sets are, when not the process-wide [`bundle::dir`].
    bundled: Option<PathBuf>,
}

/// What [`Library::import_sf2`] did.
#[derive(Debug, Clone)]
pub struct Imported {
    /// The library entry holding the copy.
    pub entry: Entry,
    /// True when the same content was already in the library and nothing was copied.
    pub reused: bool,
}

/// What [`Library::merge_discovered`] did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Merge {
    pub added: u32,
    pub updated: u32,
    pub unchanged: u32,
    pub removed: u32,
    pub skipped: u32,
}

/// What `add_link` asks to know about a bank on disk.
#[derive(Debug, Clone, Default)]
pub struct LinkRequest {
    pub name: Option<String>,
    pub family: Option<String>,
    pub licence: Option<Licence>,
    pub attribution: Option<String>,
    pub homepage: Option<String>,
}

impl Library {
    /// The library under `<data_dir>/soundbanks`.
    pub fn open(data_dir: &Path) -> Library {
        Library {
            root: data_dir.join("soundbanks"),
            bundled: None,
        }
    }

    /// The same library with the app's bundled sets read from `dir` (the default is
    /// [`bundle::dir`]).
    pub fn with_bundled(mut self, dir: &Path) -> Library {
        self.bundled = Some(dir.to_path_buf());
        self
    }

    fn bundled_root(&self) -> Option<PathBuf> {
        self.bundled.clone().or_else(bundle::dir)
    }

    /// The bundled set `id`, when this app ships it and its folder is there.
    fn bundled_entry(&self, id: &str) -> Option<Entry> {
        let root = self.bundled_root()?;
        let cat = catalog::entries().into_iter().find(|e| e.id == id)?;
        bundle::entry_in(&root, &cat)
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Where downloaded banks go.
    pub fn banks_dir(&self) -> PathBuf {
        self.root.join("banks")
    }

    fn file(&self) -> PathBuf {
        self.root.join("library.json")
    }

    /// Runs `f` on the entries holding the library's lock (across processes), and saves them
    /// when `f` succeeds.
    fn edit<T>(&self, f: impl FnOnce(&mut Vec<Entry>) -> Result<T, String>) -> Result<T, String> {
        self.edit_file(|file| f(&mut file.entries))
    }

    fn edit_file<T>(&self, f: impl FnOnce(&mut File) -> Result<T, String>) -> Result<T, String> {
        fs::create_dir_all(&self.root).map_err(|e| format!("soundbank library: {e}"))?;
        let lock = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(self.root.join(".lock"))
            .map_err(|e| format!("soundbank library: {e}"))?;
        lock.lock().map_err(|e| format!("soundbank library: {e}"))?;
        let mut file = self.read_file();
        let out = f(&mut file)?;
        file.version = VERSION;
        let text = serde_json::to_string_pretty(&file).map_err(|e| e.to_string())?;
        let tmp = self.root.join("library.json.tmp");
        let mut t = fs::File::create(&tmp).map_err(|e| format!("soundbank library: {e}"))?;
        t.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
        t.sync_all().ok();
        fs::rename(&tmp, self.file()).map_err(|e| format!("soundbank library: {e}"))?;
        Ok(out)
    }

    /// The library file. A damaged file reads as empty.
    fn read_file(&self) -> File {
        let Ok(text) = fs::read_to_string(self.file()) else {
            return File::default();
        };
        let mut f = serde_json::from_str::<File>(&text).unwrap_or_default();
        f.entries.retain(|e| valid_id(&e.id));
        f
    }

    /// The entries of the library file (not the catalog).
    fn read(&self) -> Vec<Entry> {
        self.read_file().entries
    }

    /// Entries the user has (downloaded or linked), as stored.
    pub fn entries(&self) -> Vec<Entry> {
        self.read()
    }

    /// One entry of the library file, else the bundled set, else the catalog's, by id.
    pub fn get(&self, id: &str) -> Option<Entry> {
        self.read()
            .into_iter()
            .find(|e| e.id == id)
            .or_else(|| self.bundled_entry(id))
            .or_else(|| catalog::entries().into_iter().find(|e| e.id == id))
    }

    /// Every bank the user could use: the library's, then the catalog's that are not in it (a
    /// set the app ships shows as installed).
    pub fn list(&self) -> Vec<View> {
        let mut out: Vec<View> = self.read().into_iter().map(|e| self.view(e)).collect();
        let root = self.bundled_root();
        for e in catalog::entries() {
            if !out.iter().any(|v| v.entry.id == e.id) {
                let e = root
                    .as_deref()
                    .and_then(|r| bundle::entry_in(r, &e))
                    .unwrap_or(e);
                out.push(self.view(e));
            }
        }
        out
    }

    /// Searches [`Library::list`]: every word of `query` must appear in a bank's name, family,
    /// licence, notes or tags (and the source a discovered bank came from); `family`, `format`,
    /// `state` and `discovered` (found by the scraper or not) narrow it.
    pub fn search(
        &self,
        query: &str,
        family: Option<&str>,
        format: Option<Format>,
        state: Option<State>,
        discovered: Option<bool>,
    ) -> Vec<View> {
        let words: Vec<String> = query
            .split_whitespace()
            .map(|w| w.to_ascii_lowercase())
            .collect();
        self.list()
            .into_iter()
            .filter(|v| {
                let e = &v.entry;
                let hay = format!(
                    "{} {} {} {} {} {} {}",
                    e.name,
                    e.family,
                    e.licence.id,
                    e.licence.name,
                    e.notes,
                    e.tags.join(" "),
                    e.discovery.as_ref().map_or("", |d| d.source.as_str())
                )
                .to_ascii_lowercase();
                words.iter().all(|w| hay.contains(w.as_str()))
                    && family.is_none_or(|f| e.family.eq_ignore_ascii_case(f))
                    && format.is_none_or(|f| e.format == f)
                    && state.is_none_or(|s| v.state == s)
                    && discovered.is_none_or(|d| e.discovery.is_some() == d)
            })
            .collect()
    }

    /// An entry with its state.
    pub fn view(&self, entry: Entry) -> View {
        let state = match &entry.origin {
            Origin::Catalog => State::Available,
            Origin::Downloaded | Origin::Bundled | Origin::Linked { .. } => {
                if self.main_path(&entry).is_some_and(|p| p.exists()) {
                    if matches!(entry.origin, Origin::Linked { .. }) {
                        State::Linked
                    } else {
                        State::Downloaded
                    }
                } else {
                    State::Missing
                }
            }
        };
        let downloadable = entry.origin != Origin::Bundled
            && entry.licence.redistributable()
            && entry.source.as_ref().is_some_and(|s| !s.url.is_empty());
        View {
            entry,
            state,
            downloadable,
        }
    }

    /// The folder a bank's files are in.
    pub fn bank_dir(&self, entry: &Entry) -> Option<PathBuf> {
        match &entry.origin {
            Origin::Catalog => None,
            Origin::Downloaded => Some(self.banks_dir().join(&entry.id)),
            Origin::Bundled => Some(self.bundled_root()?.join(&entry.id)),
            Origin::Linked { path } => {
                let p = PathBuf::from(path);
                if entry.format == Format::WavFolder || p.is_dir() {
                    Some(p)
                } else {
                    p.parent().map(Path::to_path_buf)
                }
            }
        }
    }

    /// The bank's main file (or folder) on disk, whether or not it exists.
    pub fn main_path(&self, entry: &Entry) -> Option<PathBuf> {
        let dir = self.bank_dir(entry)?;
        if let Origin::Linked { path } = &entry.origin {
            // A linked single file is the bank itself.
            if !Path::new(path).is_dir() && entry.format != Format::WavFolder {
                return Some(PathBuf::from(path));
            }
        }
        Some(if entry.file.is_empty() {
            dir
        } else {
            join_inside(&dir, &entry.file).ok()?
        })
    }

    /// A file of a bank (`rel` empty: its main file), if the bank is here. `rel` stays inside
    /// the bank's folder. This is what `soundbank:<id>/<rel>` resolves to.
    pub fn path_of(&self, id: &str, rel: &str) -> Option<PathBuf> {
        let entry = self
            .read()
            .into_iter()
            .find(|e| e.id == id)
            .or_else(|| self.bundled_entry(id))?;
        let p = if rel.is_empty() {
            self.main_path(&entry)?
        } else {
            join_inside(&self.bank_dir(&entry)?, rel).ok()?
        };
        p.exists().then_some(p)
    }

    /// The on-disk path a data value names, when it is a `soundbank:<id>[/<rel>]` path of this
    /// library (through the library, not the process's resolver).
    pub fn data_path(&self, value: &str) -> Option<PathBuf> {
        let (id, rel) = studio_synths::bankref::parse(value)?;
        self.path_of(id, rel)
    }

    /// Makes this the process's library: the one the multisampler resolves `soundbank:` paths
    /// through, and the one the MCP tools and routes use ([`Library::home`]), so a tool never
    /// reads one library while renders read another. The studio, `nervess` and the stdio MCP
    /// server call this once at start-up.
    pub fn install_resolver(&self) {
        let lib = self.clone();
        *HOME.write().unwrap_or_else(|e| e.into_inner()) = Some(self.clone());
        studio_synths::bankref::set_resolver(move |id, rel| lib.path_of(id, rel));
    }

    /// The library [`Library::install_resolver`] installed, if any.
    pub fn home() -> Option<Library> {
        HOME.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Adds (or updates) an entry of the library file. Used by the downloader and the plugin.
    pub fn put(&self, entry: Entry) -> Result<(), String> {
        if !valid_id(&entry.id) {
            return Err(format!("`{}` is not a valid soundbank id", entry.id));
        }
        self.edit(|es| {
            match es.iter_mut().find(|e| e.id == entry.id) {
                Some(e) => *e = entry,
                None => es.push(entry),
            }
            Ok(())
        })
    }

    /// Copies a SoundFont into the library, once per content: a valid `.sf2` whose SHA-256
    /// matches an on-disk SoundFont copy in the library reuses that entry and file (no second
    /// entry, no second copy); anything else gets a fresh id and its own folder under
    /// `<data>/soundbanks/banks/<id>/`. The source file is never changed or moved. The file is
    /// parsed before anything is written, and the copy lands through a staging folder so a
    /// failure leaves neither a partial folder nor an entry.
    pub fn import_sf2(&self, source: &Path) -> Result<Imported, String> {
        let source =
            std::path::absolute(source).map_err(|e| format!("{}: {e}", source.display()))?;
        let shown = source
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| source.display().to_string());
        if !source.is_file() {
            return Err(format!("{shown}: not a file"));
        }
        let ext = source
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .unwrap_or_default();
        if ext != "sf2" {
            return Err(format!("{shown}: not an .sf2 file"));
        }
        // The library stores the file under a relative path that `join_inside` keeps inside
        // `banks/<id>/`: a backslash in the file name cannot be copied in, so refuse it before
        // an entry or a folder is written.
        if shown.contains('\\') || shown.contains('\0') {
            return Err(format!(
                "{shown}: the file name cannot hold a backslash or a null byte"
            ));
        }
        // Parse before copying: an invalid file leaves nothing behind.
        studio_synths::sf2::presets(&source).map_err(|e| format!("{shown}: {e}"))?;
        let sha = sha256_file(&source).map_err(|e| format!("{shown}: {e}"))?;
        let size = source
            .metadata()
            .map(|m| m.len())
            .map_err(|e| format!("{shown}: {e}"))?;
        let file = source
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        self.edit(|es| {
            if let Some(e) = es.iter().find(|e| {
                e.format == Format::Sf2
                    && e.origin == Origin::Downloaded
                    && e.sha256.eq_ignore_ascii_case(&sha)
                    && self.main_path(e).is_some_and(|p| p.is_file())
            }) {
                return Ok(Imported {
                    entry: e.clone(),
                    reused: true,
                });
            }
            // A project link stores the bank name in 200 bytes (`SoundbankLink`), and a
            // same-name entry gets " <n>" appended: keep room for that suffix and shorten the
            // stem to fit instead of saving a name the link command refuses.
            let readable = readable_name(&file);
            let base_name = {
                let mut end = readable.len().min(190);
                while end > 0 && !readable.is_char_boundary(end) {
                    end -= 1;
                }
                readable[..end].trim_end().to_string()
            };
            let base_id = slug(&base_name);
            let taken: Vec<String> = es
                .iter()
                .map(|e| e.id.clone())
                .chain(catalog::entries().into_iter().map(|e| e.id))
                .collect();
            let id = if !taken.contains(&base_id) {
                base_id.clone()
            } else {
                (2..)
                    .map(|n| format!("{base_id}-{n}"))
                    .find(|id| !taken.contains(id))
                    .unwrap()
            };
            let name = if id == base_id {
                base_name
            } else if let Some(n) = id.strip_prefix(&format!("{base_id}-")) {
                format!("{base_name} {n}")
            } else {
                base_name
            };
            let banks = self.banks_dir();
            fs::create_dir_all(&banks).map_err(|e| format!("soundbank library: {e}"))?;
            let dest = banks.join(&id);
            let _ = fs::remove_dir_all(&dest);
            let stage = banks.join(format!(".import-{}-{}", id, std::process::id()));
            let _ = fs::remove_dir_all(&stage);
            let result = (|| -> Result<(), String> {
                fs::create_dir_all(&stage).map_err(|e| format!("soundbank library: {e}"))?;
                fs::copy(&source, stage.join(&file)).map_err(|e| format!("{shown}: {e}"))?;
                fs::rename(&stage, &dest).map_err(|e| format!("soundbank library: {e}"))?;
                Ok(())
            })();
            if let Err(e) = result {
                let _ = fs::remove_dir_all(&stage);
                let _ = fs::remove_dir_all(&dest);
                return Err(e);
            }
            let entry = Entry {
                id,
                name,
                family: "Other".into(),
                format: Format::Sf2,
                file,
                origin: Origin::Downloaded,
                source: None,
                licence: Licence::unknown(),
                attribution: String::new(),
                homepage: String::new(),
                notes: String::new(),
                tags: Vec::new(),
                size_bytes: size,
                sha256: sha,
                discovery: None,
            };
            match es.iter_mut().find(|e| e.id == entry.id) {
                Some(e) => *e = entry.clone(),
                None => es.push(entry.clone()),
            }
            Ok(Imported {
                entry,
                reused: false,
            })
        })
    }

    /// An id for `name` that no entry of the library or catalog uses.
    pub fn free_id(&self, name: &str) -> String {
        let base = slug(name);
        let taken: Vec<String> = self
            .read()
            .into_iter()
            .map(|e| e.id)
            .chain(catalog::entries().into_iter().map(|e| e.id))
            .collect();
        if !taken.contains(&base) {
            return base;
        }
        (2..)
            .map(|n| format!("{base}-{n}"))
            .find(|id| !taken.contains(id))
            .unwrap()
    }

    /// Links a bank (an `.sf2`, an `.sfz`, or a folder) the user already has. Nothing is copied.
    pub fn add_link(&self, path: &Path, req: LinkRequest) -> Result<Entry, String> {
        let path = std::path::absolute(path).map_err(|e| e.to_string())?;
        let (format, file) = detect(&path)?;
        let name = req
            .name
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| {
                path.file_stem()
                    .or_else(|| path.file_name())
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "Soundbank".into())
            });
        let id = self.free_id(&name);
        let mut entry = Entry {
            id,
            name,
            family: req.family.unwrap_or_else(|| "Other".into()),
            format,
            file,
            origin: Origin::Linked {
                path: path.to_string_lossy().into_owned(),
            },
            source: None,
            licence: req.licence.unwrap_or_else(Licence::unknown),
            attribution: req.attribution.unwrap_or_default(),
            homepage: req.homepage.unwrap_or_default(),
            notes: String::new(),
            tags: Vec::new(),
            size_bytes: 0,
            sha256: String::new(),
            discovery: None,
        };
        entry.size_bytes = dir_size(&path);
        // Hashing a bank is only worth it while it is quick: a big file is left unhashed (the
        // project's link then cannot tell a changed file from the original).
        if let Some(main) = self.main_path(&entry).filter(|p| {
            p.metadata()
                .is_ok_and(|m| m.is_file() && m.len() <= MAX_HASHED)
        }) {
            entry.sha256 = sha256_file(&main).unwrap_or_default();
        }
        self.put(entry.clone())?;
        Ok(entry)
    }

    /// Adds a bank the user can download from `url`: nothing is fetched until `download`.
    pub fn add_remote(
        &self,
        url: &str,
        name: &str,
        format: Format,
        file: &str,
        licence: Licence,
        attribution: &str,
        family: Option<&str>,
    ) -> Result<Entry, String> {
        crate::download::check_url(url)?;
        if name.trim().is_empty() {
            return Err("a soundbank needs a name".into());
        }
        let archive = Archive::from_name(url)
            .ok_or("the URL must end in .sf2, .sfz, .zip, .tar, .tar.gz or .tar.xz")?;
        if archive == Archive::None && format == Format::WavFolder {
            return Err("a WAV folder must come as an archive".into());
        }
        if !file.is_empty() {
            join_inside(Path::new("x"), file)?;
        }
        let file = if archive == Archive::None && file.is_empty() {
            url.split(['?', '#'])
                .next()
                .unwrap_or(url)
                .rsplit('/')
                .next()
                .unwrap_or("")
                .to_string()
        } else {
            file.to_string()
        };
        let entry = Entry {
            id: self.free_id(name),
            name: name.trim().to_string(),
            family: family.unwrap_or("Other").to_string(),
            format,
            file,
            origin: Origin::Catalog,
            source: Some(Source {
                url: url.into(),
                sha256: String::new(),
                size: 0,
                archive,
            }),
            licence,
            attribution: attribution.into(),
            homepage: String::new(),
            notes: String::new(),
            tags: Vec::new(),
            size_bytes: 0,
            sha256: String::new(),
            discovery: None,
        };
        // Kept in the library file as `catalog` (not on disk yet) until `download` fills it.
        self.put(entry.clone())?;
        Ok(entry)
    }

    /// Merges the banks one discovery run found at `source` into the library file, in one locked
    /// edit. The same bank (same id) is not added twice; a candidate whose page changed is
    /// updated (keeping when it was first found); a bank the user kept (downloaded or linked) is
    /// left alone. A bank whose download is already in the shipped catalog or the library under
    /// another entry, and one the user removed before, is skipped. With `prune`, candidates of
    /// this source that were not found again are removed.
    pub fn merge_discovered(
        &self,
        source: &str,
        found: Vec<Entry>,
        prune: bool,
    ) -> Result<Merge, String> {
        let catalog = catalog::entries();
        let catalog_ids: Vec<&str> = catalog.iter().map(|e| e.id.as_str()).collect();
        let catalog_urls: Vec<&str> = catalog
            .iter()
            .filter_map(|e| e.source.as_ref().map(|s| s.url.as_str()))
            .collect();
        self.edit_file(|f| {
            let mut m = Merge::default();
            let mut kept: Vec<String> = Vec::new();
            for mut e in found {
                // A catalog entry is vetted and pinned: a candidate never takes its id.
                if f.dismissed.contains(&e.id) || catalog_ids.contains(&e.id.as_str()) {
                    m.skipped += 1;
                    continue;
                }
                let url = e.source.as_ref().map(|s| s.url.clone());
                let known_elsewhere = url.as_ref().is_some_and(|u| {
                    catalog_urls.contains(&u.as_str())
                        || f.entries
                            .iter()
                            .any(|o| o.id != e.id && o.source.as_ref().is_some_and(|s| &s.url == u))
                });
                if known_elsewhere {
                    m.skipped += 1;
                    continue;
                }
                kept.push(e.id.clone());
                match f.entries.iter_mut().find(|o| o.id == e.id) {
                    None => {
                        f.entries.push(e);
                        m.added += 1;
                    }
                    // The user's own (downloaded, linked, added by hand): not the scraper's to change.
                    Some(old) if old.origin != Origin::Catalog || old.discovery.is_none() => {
                        m.unchanged += 1
                    }
                    Some(old) => {
                        if let (Some(od), Some(nd)) = (&old.discovery, &mut e.discovery) {
                            nd.found_at = od.found_at;
                        }
                        let mut same = old.clone();
                        if let (Some(sd), Some(nd)) = (&mut same.discovery, &e.discovery) {
                            sd.last_seen = nd.last_seen;
                        }
                        if same == e {
                            m.unchanged += 1;
                        } else {
                            m.updated += 1;
                        }
                        *old = e;
                    }
                }
            }
            if prune {
                let n = f.entries.len();
                f.entries.retain(|e| {
                    e.origin != Origin::Catalog
                        || e.discovery.as_ref().is_none_or(|d| d.source != source)
                        || kept.contains(&e.id)
                });
                m.removed = (n - f.entries.len()) as u32;
            }
            Ok(m)
        })
    }

    /// Removes an entry. A downloaded bank's files are deleted; a linked bank's files are not
    /// touched. Returns whether the entry existed.
    pub fn remove(&self, id: &str) -> Result<bool, String> {
        if !valid_id(id) {
            return Err(format!("`{id}` is not a valid soundbank id"));
        }
        let removed = self.edit_file(|f| {
            let n = f.entries.len();
            let gone: Vec<Entry> = f.entries.iter().filter(|e| e.id == id).cloned().collect();
            f.entries.retain(|e| e.id != id);
            // A candidate the user threw away stays away when discovery runs again.
            if gone.iter().any(|e| e.discovery.is_some()) && !f.dismissed.iter().any(|d| d == id) {
                f.dismissed.push(id.to_string());
            }
            Ok((n != f.entries.len(), gone))
        })?;
        for e in &removed.1 {
            if e.origin == Origin::Downloaded {
                let _ = fs::remove_dir_all(self.banks_dir().join(&e.id));
            }
        }
        if !removed.0 && self.bundled_entry(id).is_some() {
            return Err(format!("`{id}` ships with the app and cannot be removed"));
        }
        Ok(removed.0)
    }

    /// The presets (programs) of a bank: a SoundFont's presets by name, else one `Default`.
    pub fn programs(&self, id: &str) -> Result<Vec<String>, String> {
        let entry = self.get(id).ok_or_else(|| format!("no soundbank `{id}`"))?;
        let path = self
            .main_path(&entry)
            .filter(|p| p.exists())
            .ok_or_else(|| format!("soundbank `{id}` is not on disk"))?;
        Ok(match entry.format {
            Format::Sf2 => studio_synths::sf2::presets(&path)?
                .into_iter()
                .map(|p| p.name)
                .collect(),
            _ => vec!["Default".into()],
        })
    }
}

/// A readable bank name from a file name: its stem with underscores, hyphens and repeated
/// spaces turned into single spaces (for example `Pokemon_DPP.sf2` → `Pokemon DPP`).
pub fn readable_name(file: &str) -> String {
    let stem = Path::new(file)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| file.to_string());
    let mut out = String::new();
    let mut space = false;
    for c in stem.chars() {
        if c == '_' || c == '-' || c.is_whitespace() {
            if !out.is_empty() {
                space = true;
            }
        } else {
            if space {
                out.push(' ');
                space = false;
            }
            out.push(c);
        }
    }
    if out.is_empty() {
        "SoundFont".into()
    } else {
        out
    }
}

/// Joins a relative path to `base` if it stays inside it.
pub fn join_inside(base: &Path, rel: &str) -> Result<PathBuf, String> {
    if rel.contains('\\') || rel.contains('\0') {
        return Err(format!("`{rel}`: not a path inside the bank"));
    }
    let mut out = base.to_path_buf();
    for c in Path::new(rel).components() {
        match c {
            Component::Normal(n) => out.push(n),
            Component::CurDir => {}
            _ => return Err(format!("`{rel}` leaves the bank's folder")),
        }
    }
    Ok(out)
}

/// What a path on disk is as a bank: its format and its main file relative to its folder.
pub fn detect(path: &Path) -> Result<(Format, String), String> {
    if path.is_file() {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .unwrap_or_default();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        return match ext.as_str() {
            "sf2" => Ok((Format::Sf2, name)),
            "sfz" => Ok((Format::Sfz, name)),
            _ => Err("a soundbank file is an .sf2 or .sfz (or a folder of samples)".into()),
        };
    }
    if !path.is_dir() {
        return Err(format!("`{}` does not exist", path.display()));
    }
    if let Some(main) = find_main(path)? {
        return Ok(main);
    }
    let has_audio = fs::read_dir(path)
        .map_err(|e| e.to_string())?
        .flatten()
        .any(|e| {
            matches!(
                e.path()
                    .extension()
                    .and_then(|x| x.to_str())
                    .map(str::to_ascii_lowercase)
                    .as_deref(),
                Some("wav" | "flac")
            )
        });
    if has_audio {
        Ok((Format::WavFolder, String::new()))
    } else {
        Err("no .sf2, .sfz or WAV/FLAC samples in that folder".into())
    }
}

/// The one `.sf2`/`.sfz` of a folder tree (shallowest first), `None` if there is none. Several
/// at the same depth is an error: the caller must say which.
pub fn find_main(dir: &Path) -> Result<Option<(Format, String)>, String> {
    let mut level = vec![dir.to_path_buf()];
    for _ in 0..4 {
        let mut found: Vec<(Format, PathBuf)> = Vec::new();
        let mut next = Vec::new();
        for d in &level {
            let Ok(rd) = fs::read_dir(d) else { continue };
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() {
                    next.push(p);
                } else if let Some(ext) = p.extension().and_then(|x| x.to_str()) {
                    match ext.to_ascii_lowercase().as_str() {
                        "sf2" => found.push((Format::Sf2, p)),
                        "sfz" => found.push((Format::Sfz, p)),
                        _ => {}
                    }
                }
            }
        }
        if found.len() == 1 {
            let (f, p) = found.remove(0);
            let rel = p.strip_prefix(dir).unwrap_or(&p);
            let rel = rel
                .components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/");
            return Ok(Some((f, rel)));
        }
        if found.len() > 1 {
            let names: Vec<_> = found
                .iter()
                .map(|(_, p)| p.file_name().unwrap().to_string_lossy().into_owned())
                .collect();
            return Err(format!(
                "several banks in there ({}): say which file is the bank",
                names.join(", ")
            ));
        }
        level = next;
    }
    Ok(None)
}

/// Total size of a file or folder tree.
pub fn dir_size(path: &Path) -> u64 {
    let Ok(md) = fs::symlink_metadata(path) else {
        return 0;
    };
    if md.is_file() {
        return md.len();
    }
    if !md.is_dir() {
        return 0;
    }
    fs::read_dir(path)
        .map(|rd| rd.flatten().map(|e| dir_size(&e.path())).sum())
        .unwrap_or(0)
}

/// SHA-256 of a file, as hex.
pub fn sha256_file(path: &Path) -> Result<String, String> {
    let mut f = fs::File::open(path).map_err(|e| e.to_string())?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = f.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(hex(&h.finalize()))
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The studio's data dir as a plugin in another host finds it: `NERVESS_DATA_DIR`, else the
/// studio's default (`%APPDATA%\nervess-studio` on Windows, `~/Library/Application
/// Support/nervess-studio` on macOS, `$XDG_DATA_HOME/nervess-studio` or
/// `~/.local/share/nervess-studio` elsewhere).
pub fn default_data_dir() -> PathBuf {
    let var = |k: &str| {
        std::env::var_os(k)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    if let Some(d) = var("NERVESS_DATA_DIR") {
        return d;
    }
    let dir = if cfg!(windows) {
        var("APPDATA").or_else(|| var("USERPROFILE").map(|h| h.join("AppData").join("Roaming")))
    } else if cfg!(target_os = "macos") {
        var("HOME").map(|h| h.join("Library/Application Support"))
    } else {
        var("XDG_DATA_HOME").or_else(|| var("HOME").map(|h| h.join(".local/share")))
    };
    dir.map_or_else(
        || PathBuf::from(".nervess-studio"),
        |d| d.join("nervess-studio"),
    )
}
