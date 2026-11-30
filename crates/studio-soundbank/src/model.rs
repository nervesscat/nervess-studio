//! What the library knows about a bank.

use serde::{Deserialize, Serialize};

/// How a bank is laid out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Format {
    Sf2,
    Sfz,
    /// A folder of WAV/FLAC samples the multisampler maps by file name.
    WavFolder,
}

impl Format {
    pub fn as_str(self) -> &'static str {
        match self {
            Format::Sf2 => "sf2",
            Format::Sfz => "sfz",
            Format::WavFolder => "wav_folder",
        }
    }

    /// The multisampler data key that loads this format.
    pub fn data_key(self) -> &'static str {
        match self {
            Format::Sf2 => "sf2",
            Format::Sfz => "sfz",
            Format::WavFolder => "folder",
        }
    }
}

/// How a download is packaged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Archive {
    /// The file itself (an `.sf2`).
    #[default]
    None,
    Zip,
    Tar,
    TarGz,
    TarXz,
    SevenZ,
}

impl Archive {
    /// Guesses the packaging from a URL or file name.
    pub fn from_name(name: &str) -> Option<Archive> {
        let n = name
            .split(['?', '#'])
            .next()
            .unwrap_or(name)
            .to_ascii_lowercase();
        Some(if n.ends_with(".zip") {
            Archive::Zip
        } else if n.ends_with(".tar.gz") || n.ends_with(".tgz") {
            Archive::TarGz
        } else if n.ends_with(".tar.xz") || n.ends_with(".txz") {
            Archive::TarXz
        } else if n.ends_with(".7z") {
            Archive::SevenZ
        } else if n.ends_with(".tar") {
            Archive::Tar
        } else if n.ends_with(".sf2") || n.ends_with(".sfz") {
            Archive::None
        } else {
            return None;
        })
    }
}

/// Where a bank comes from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Origin {
    /// Listed (by the shipped catalog, or added by URL); nothing on disk yet.
    Catalog,
    /// Downloaded by the studio into its data dir.
    Downloaded,
    /// A bank the user keeps elsewhere on disk.
    Linked { path: String },
    /// A starter set that ships inside the app (`crate::bundle`): read in place, never
    /// stored in the library file, and neither removed nor downloaded again.
    Bundled,
}

/// Where a bank can be downloaded from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Source {
    pub url: String,
    /// SHA-256 of the download (hex), checked when present.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub sha256: String,
    /// The download's size in bytes, when the source says.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub size: u64,
    #[serde(default)]
    pub archive: Archive,
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

/// A licence: an SPDX id where there is one, and its page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Licence {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub url: String,
}

/// Licences that allow redistributing the samples and using them in music without limits
/// (public domain, and permissive with attribution). Anything else can be linked from the user's
/// disk, but is never downloaded or catalogued. A Creative Commons id without a version
/// (`CC-BY`) is a source that did not say which: every version of these allows the same.
const REDISTRIBUTABLE: &[&str] = &[
    "CC0-1.0",
    "CC-BY",
    "CC-BY-2.0",
    "CC-BY-2.5",
    "CC-BY-3.0",
    "CC-BY-4.0",
    "CC-BY-SA",
    "CC-BY-SA-3.0",
    "CC-BY-SA-4.0",
    "MIT",
    "BSD-2-Clause",
    "BSD-3-Clause",
    "Apache-2.0",
    "ISC",
    "Zlib",
    "WTFPL",
    "Unlicense",
    "Public-Domain",
];

impl Licence {
    pub fn new(id: &str) -> Licence {
        Licence {
            id: id.into(),
            name: String::new(),
            url: String::new(),
        }
    }

    /// The licence of a bank whose terms are not known.
    pub fn unknown() -> Licence {
        Licence::new("unknown")
    }

    /// Whether the studio may offer a download of a bank under this licence.
    pub fn redistributable(&self) -> bool {
        REDISTRIBUTABLE
            .iter()
            .any(|l| l.eq_ignore_ascii_case(self.id.trim()))
    }

    /// Whether the licence asks for a credit.
    pub fn needs_attribution(&self) -> bool {
        !matches!(
            self.id.as_str(),
            "CC0-1.0" | "Unlicense" | "Public-Domain" | "WTFPL"
        )
    }
}

/// One soundbank of the library.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    /// Letters, digits, `-`, `_` and `.`: a folder name and the project link's id.
    pub id: String,
    pub name: String,
    /// "Piano", "Mallets", "Organ", "Strings", "Guitar", "Drums", "General MIDI", ...
    pub family: String,
    pub format: Format,
    /// The main file (`.sf2`, `.sfz`) or folder, relative to the bank's folder, `/`-separated.
    /// Empty when the bank's folder itself is the bank (a WAV folder).
    #[serde(default)]
    pub file: String,
    pub origin: Origin,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<Source>,
    pub licence: Licence,
    /// The credit the licence asks for.
    #[serde(default)]
    pub attribution: String,
    /// Where the bank is described (its page).
    #[serde(default)]
    pub homepage: String,
    /// What the bank is made of: layers, round robins, loops, sample rate (free text).
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub tags: Vec<String>,
    /// On disk: the bank's size. Catalog: the download's size.
    #[serde(default)]
    pub size_bytes: u64,
    /// SHA-256 of the main file once the bank is on disk (hex).
    #[serde(default)]
    pub sha256: String,
    /// Set on a bank the scraper found: where, and how its licence was judged. Such a bank is a
    /// candidate until someone downloads it (or links its file).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub discovery: Option<Discovery>,
}

/// How the scraper judged a licence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LicenceClass {
    /// Public domain or permissive (CC0, CC-BY, MIT-style): may be offered as a download.
    Open,
    /// Free to use but not to redistribute, or non-commercial, copyleft, paid: get it from the
    /// source; the studio never downloads it.
    Restricted,
    /// Nothing found that says.
    Unclear,
}

/// The page and the line a licence was judged from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Evidence {
    pub page: String,
    /// The text found there (empty when nothing about a licence was).
    pub line: String,
}

/// What the scraper knows about a candidate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Discovery {
    /// The adapter's id (`freepats`, `musical-artifacts`, ...).
    pub source: String,
    /// The page that describes the bank.
    pub page: String,
    pub class: LicenceClass,
    pub evidence: Evidence,
    /// The download link the source gave, kept even when the studio will not offer it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub download_url: String,
    /// Unix seconds: first and latest time a run saw it.
    pub found_at: u64,
    pub last_seen: u64,
}

/// Whether a bank can be used right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// In the catalog, not downloaded: `download` fetches it.
    Available,
    Downloaded,
    Linked,
    /// Known, but its file is gone (a linked folder moved, a download deleted).
    Missing,
}

/// An entry with its state, as the browsers list it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct View {
    #[serde(flatten)]
    pub entry: Entry,
    pub state: State,
    /// Whether `download` may be asked for this bank (a redistributable licence and a source).
    pub downloadable: bool,
}

/// A valid id, `[A-Za-z0-9._-]{1,80}` not starting with a dot.
pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 80
        && !id.starts_with('.')
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// A folder-safe id made from a name.
pub fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    let out = out.trim_matches('-');
    let out: String = out.chars().take(60).collect();
    if out.is_empty() {
        "bank".into()
    } else {
        out
    }
}
