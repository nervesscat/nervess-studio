//! The starter sets that ship inside the app.
//!
//! No sample data is in git. A release or package build runs the `bundle-banks` tool
//! ([`build`]), which fetches each starter set from the catalog's pinned URL with the library's
//! own checked download (https rules, size cap, SHA-256, safe unpacking) into a folder
//! `<out>/<id>/`, next to a `NOTICE.txt` with the licence and credit and a `bundled.json` marker.
//! The folder then goes into the app's resources (a Tauri resource, or embedded in the single
//! binary and unpacked on first start) and [`Library`] lists every set found in it as installed
//! ([`Origin::Bundled`]): read in place, no network.
//!
//! A build without a network still works: the sets that could not be fetched are reported and
//! left out, and the app lists them as downloadable like any other catalog entry.

use crate::download::{self, Fetch};
use crate::library::{self, Library};
use crate::model::*;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::RwLock;

/// The catalog ids that ship with the app: about 30 MB, one small set per family a first
/// session reaches for (piano, harp, clarinet, sax, nylon guitar, ukulele, xylophone).
pub const STARTER_IDS: &[&str] = &[
    "freepats-upright-piano-kw-small-sfz",
    "freepats-concert-harp-sfz",
    "freepats-clarinet-sfz",
    "freepats-tenor-sax-small-sfz",
    "freepats-spanish-guitar-sfz",
    "freepats-ukulele-sfz",
    "freepats-xylophone-sfz",
];

/// The file in a set's folder that says it was fetched and checked.
pub const MARKER: &str = "bundled.json";
/// The licence and credit of a set, in the set's folder.
pub const NOTICE: &str = "NOTICE.txt";
/// Every bundled set's credit, in one file at the root of the bundle.
pub const ATTRIBUTIONS: &str = "ATTRIBUTIONS.txt";

static DIR: RwLock<Option<PathBuf>> = RwLock::new(None);

/// Tells the library where the app's bundled sets are (the desktop shell's resource folder).
pub fn set_dir(dir: PathBuf) {
    *DIR.write().unwrap_or_else(|e| e.into_inner()) = Some(dir);
}

/// Where the bundled sets are: [`set_dir`], else `NERVESS_SOUNDBANKS_DIR`, else a `soundbanks`
/// folder next to the executable, else `../lib/nervess-studio/soundbanks` (where the Linux
/// packages put the desktop app's resources, so the headless `nervess-studio` finds them too).
pub fn dir() -> Option<PathBuf> {
    if let Some(d) = DIR.read().unwrap_or_else(|e| e.into_inner()).clone() {
        return Some(d);
    }
    if let Some(d) = std::env::var_os("NERVESS_SOUNDBANKS_DIR").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(d));
    }
    static FOUND: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    FOUND
        .get_or_init(|| {
            let exe = std::env::current_exe().ok()?;
            let bin = exe.parent()?;
            [
                bin.join("soundbanks"),
                bin.join("../lib/nervess-studio/soundbanks"),
            ]
            .into_iter()
            .find(|d| d.is_dir())
        })
        .clone()
}

/// What a set's `bundled.json` marker records.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Marker {
    pub id: String,
    /// The main file, relative to the set's folder (what the sampler loads).
    pub file: String,
    /// SHA-256 of the download the set came from (the catalog's pin).
    pub archive_sha256: String,
    /// SHA-256 of the main file.
    pub sha256: String,
    pub size_bytes: u64,
}

/// The entry for a set found in `root`, built from its catalog `entry`: origin `Bundled`, the
/// main file the build found and its real size. `None` when the set is not there (or its
/// marker is damaged or for another set, or its main file is gone).
pub fn entry_in(root: &Path, entry: &Entry) -> Option<Entry> {
    if !valid_id(&entry.id) {
        return None;
    }
    let dir = root.join(&entry.id);
    let text = fs::read_to_string(dir.join(MARKER)).ok()?;
    let m: Marker = serde_json::from_str(&text).ok()?;
    if m.id != entry.id {
        return None;
    }
    let main = if m.file.is_empty() {
        dir.clone()
    } else {
        library::join_inside(&dir, &m.file).ok()?
    };
    if !main.exists() {
        return None;
    }
    let mut e = entry.clone();
    e.origin = Origin::Bundled;
    e.file = m.file;
    e.sha256 = m.sha256;
    e.size_bytes = m.size_bytes;
    Some(e)
}

/// What [`build`] did with one set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Fetched, hash-checked and unpacked.
    Fetched { bytes: u64 },
    /// Already in the output folder from an earlier run, with the same pinned hash.
    Kept,
    /// The download's SHA-256 is not the catalog's pin: nothing was kept. A build must fail.
    HashMismatch(String),
    /// The set could not be fetched (no network, the server said no, a damaged archive): left
    /// out, and the app lists it as downloadable instead.
    Unavailable(String),
}

/// The result of [`build`].
#[derive(Debug, Clone)]
pub struct Report {
    pub sets: Vec<(String, Outcome)>,
}

impl Report {
    pub fn mismatches(&self) -> Vec<&str> {
        self.of(|o| matches!(o, Outcome::HashMismatch(_)))
    }

    pub fn unavailable(&self) -> Vec<&str> {
        self.of(|o| matches!(o, Outcome::Unavailable(_)))
    }

    pub fn bundled(&self) -> usize {
        self.sets
            .iter()
            .filter(|(_, o)| matches!(o, Outcome::Fetched { .. } | Outcome::Kept))
            .count()
    }

    fn of(&self, f: impl Fn(&Outcome) -> bool) -> Vec<&str> {
        self.sets
            .iter()
            .filter(|(_, o)| f(o))
            .map(|(id, _)| id.as_str())
            .collect()
    }
}

/// Fetches `entries` into `out/<id>/` (see the module docs). `out` always exists afterwards and
/// holds an `ATTRIBUTIONS.txt` for the sets in it, even when none could be fetched, so a build
/// that bundles the folder works offline. A set already in `out` with the same pinned hash is
/// kept. Only a hash mismatch or a local I/O failure is an `Err`; a set that could not be
/// fetched is an [`Outcome::Unavailable`].
pub fn build(
    entries: &[Entry],
    out: &Path,
    fetch: &dyn Fetch,
    progress: &dyn Fn(&str, u64, Option<u64>, &str),
) -> Result<Report, String> {
    fs::create_dir_all(out).map_err(|e| format!("{}: {e}", out.display()))?;
    let work = out.join(".work");
    let _ = fs::remove_dir_all(&work);
    let mut report = Report { sets: Vec::new() };
    for entry in entries {
        let id = entry.id.clone();
        let outcome = one(entry, out, &work, fetch, &|b, t, s| progress(&id, b, t, s))?;
        report.sets.push((id, outcome));
    }
    let _ = fs::remove_dir_all(&work);
    write_attributions(out, entries)?;
    Ok(report)
}

fn pin(entry: &Entry) -> &str {
    entry.source.as_ref().map_or("", |s| s.sha256.as_str())
}

fn one(
    entry: &Entry,
    out: &Path,
    work: &Path,
    fetch: &dyn Fetch,
    progress: &dyn Fn(u64, Option<u64>, &str),
) -> Result<Outcome, String> {
    if !valid_id(&entry.id) {
        return Err(format!("`{}` is not a valid soundbank id", entry.id));
    }
    let dest = out.join(&entry.id);
    if entry_in(out, entry).is_some() {
        let marker = fs::read_to_string(dest.join(MARKER)).unwrap_or_default();
        if serde_json::from_str::<Marker>(&marker)
            .is_ok_and(|m| !pin(entry).is_empty() && m.archive_sha256 == pin(entry))
        {
            return Ok(Outcome::Kept);
        }
    }
    // The library's own checked download, in a scratch library: it refuses a licence that does
    // not allow redistribution, a private address, an over-size or hash-mismatched stream.
    let scratch = Library::open(work);
    let mut catalog_entry = entry.clone();
    catalog_entry.origin = Origin::Catalog;
    scratch.put(catalog_entry)?;
    let got = match download::download(&scratch, &entry.id, fetch, progress) {
        Ok(g) => g,
        Err(e) if download::is_hash_mismatch(&e) => {
            let _ = fs::remove_dir_all(&dest);
            return Ok(Outcome::HashMismatch(e));
        }
        Err(e) => return Ok(Outcome::Unavailable(e)),
    };
    let from = scratch.banks_dir().join(&entry.id);
    let _ = fs::remove_dir_all(&dest);
    if fs::rename(&from, &dest).is_err() {
        // Another filesystem: copy.
        copy_dir(&from, &dest)?;
    }
    let marker = Marker {
        id: entry.id.clone(),
        file: got.file.clone(),
        archive_sha256: pin(entry).to_string(),
        sha256: got.sha256.clone(),
        size_bytes: got.size_bytes,
    };
    fs::write(dest.join(NOTICE), notice(entry)).map_err(|e| e.to_string())?;
    // The marker goes last: a set without one is not listed.
    fs::write(
        dest.join(MARKER),
        serde_json::to_string_pretty(&marker).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    let _ = fs::remove_dir_all(scratch.root());
    Ok(Outcome::Fetched {
        bytes: got.size_bytes,
    })
}

fn copy_dir(from: &Path, to: &Path) -> Result<(), String> {
    fs::create_dir_all(to).map_err(|e| e.to_string())?;
    for e in fs::read_dir(from).map_err(|e| e.to_string())?.flatten() {
        let (src, dst) = (e.path(), to.join(e.file_name()));
        if src.is_dir() {
            copy_dir(&src, &dst)?;
        } else {
            fs::copy(&src, &dst).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

/// The licence and credit of one set, as text.
pub fn notice(e: &Entry) -> String {
    let mut s = format!(
        "{}\n{}\n\n",
        e.name,
        "=".repeat(e.name.chars().count().max(3))
    );
    s += &format!("Licence: {} ({})\n", e.licence.name_or_id(), e.licence.url);
    if !e.attribution.is_empty() {
        s += &format!("Credit: {}\n", e.attribution);
    }
    if !e.homepage.is_empty() {
        s += &format!("Source page: {}\n", e.homepage);
    }
    if let Some(src) = &e.source {
        s += &format!(
            "Fetched from: {}\nSHA-256 of the download: {}\n",
            src.url, src.sha256
        );
    }
    s += "\nThe licence's own text, if the set's authors shipped one, is among this folder's files.\n";
    s
}

/// `ATTRIBUTIONS.txt`: the credit of every set that is in `out`: those of `entries` (this run),
/// then any other catalog set an earlier run left there (a subset run into a folder that
/// already holds a full bundle must not drop the others' credits: they still ship).
fn write_attributions(out: &Path, entries: &[Entry]) -> Result<(), String> {
    let mut entries = entries.to_vec();
    for e in crate::catalog::entries() {
        if !entries.iter().any(|x| x.id == e.id) {
            entries.push(e);
        }
    }
    let mut text = String::from(
        "Sample sets that ship with nervess studio\n\
         ==========================================\n\n\
         Each set is used under the licence named below, which lets it be redistributed with the\n\
         app and used in music without limits. Credit where the licence asks for it.\n\n",
    );
    let mut n = 0;
    for e in &entries {
        if entry_in(out, e).is_some() {
            n += 1;
            text += &notice(e);
            text += "\n";
        }
    }
    if n == 0 {
        text += "No sample sets are bundled in this build (they could not be fetched when it was\n\
                 made). The studio lists them as downloads in its Banks tab instead.\n";
    }
    fs::write(out.join(ATTRIBUTIONS), text).map_err(|e| e.to_string())
}

impl Licence {
    fn name_or_id(&self) -> &str {
        if self.name.is_empty() {
            &self.id
        } else {
            &self.name
        }
    }
}

/// The catalog entries of [`STARTER_IDS`].
pub fn starter_entries() -> Vec<Entry> {
    let all = crate::catalog::entries();
    STARTER_IDS
        .iter()
        .filter_map(|id| all.iter().find(|e| e.id == *id).cloned())
        .collect()
}
