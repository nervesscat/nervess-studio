//! The controller scripts the studio knows: the built-in ones (in `crates/studio-io/controllers/`)
//! and the user's own (`*.json` in a folder), and picking one for a port by its name.

use super::profile::{ControllerProfile, ProfileSummary};
use std::path::Path;

/// The scripts that ship with the studio.
const BUILTIN: &[(&str, &str)] = &[
    (
        "generic.json",
        include_str!("../../controllers/generic.json"),
    ),
    (
        "akai-mpk-mini.json",
        include_str!("../../controllers/akai-mpk-mini.json"),
    ),
    (
        "arturia-minilab.json",
        include_str!("../../controllers/arturia-minilab.json"),
    ),
    (
        "arturia-keylab.json",
        include_str!("../../controllers/arturia-keylab.json"),
    ),
    (
        "novation-launchkey.json",
        include_str!("../../controllers/novation-launchkey.json"),
    ),
    (
        "korg-nanokontrol2.json",
        include_str!("../../controllers/korg-nanokontrol2.json"),
    ),
    (
        "mackie-extender.json",
        include_str!("../../controllers/mackie-extender.json"),
    ),
    (
        "mackie-hui.json",
        include_str!("../../controllers/mackie-hui.json"),
    ),
    (
        "mackie-control.json",
        include_str!("../../controllers/mackie-control.json"),
    ),
    (
        "m-audio-oxygen.json",
        include_str!("../../controllers/m-audio-oxygen.json"),
    ),
];

/// The id of the script any keyboard without its own gets.
pub const GENERIC: &str = "generic";

/// The built-in scripts. They are checked by the tests, so this cannot fail.
pub fn builtin() -> Vec<ControllerProfile> {
    BUILTIN
        .iter()
        .filter_map(|(file, json)| match ControllerProfile::from_json(json) {
            Ok(p) => Some(p),
            Err(e) => {
                debug_assert!(false, "{file}: {e}");
                None
            }
        })
        .collect()
}

/// A set of scripts: built-ins plus the user's, which replace built-ins with the same id.
#[derive(Debug, Clone)]
pub struct Library {
    profiles: Vec<ControllerProfile>,
}

impl Default for Library {
    fn default() -> Self {
        Self {
            profiles: builtin(),
        }
    }
}

impl Library {
    /// Adds (or replaces, by id) a script.
    pub fn add(&mut self, p: ControllerProfile) {
        match self.profiles.iter_mut().find(|q| q.id == p.id) {
            Some(q) => *q = p,
            None => self.profiles.push(p),
        }
    }

    /// Adds every `*.json` script in `dir`; returns what could not be read, file by file. A
    /// missing folder is not an error (the user has no scripts yet).
    pub fn load_dir(&mut self, dir: &Path) -> Vec<String> {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return Vec::new();
        };
        let mut files: Vec<_> = entries
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "json"))
            .collect();
        files.sort();
        let mut errors = Vec::new();
        for f in files {
            let read = std::fs::read_to_string(&f).map_err(|e| e.to_string());
            match read.and_then(|s| ControllerProfile::from_json(&s)) {
                Ok(p) => self.add(p),
                Err(e) => errors.push(format!("{}: {e}", f.display())),
            }
        }
        errors
    }

    pub fn all(&self) -> &[ControllerProfile] {
        &self.profiles
    }

    pub fn get(&self, id: &str) -> Option<&ControllerProfile> {
        self.profiles.iter().find(|p| p.id == id)
    }

    pub fn summaries(&self) -> Vec<ProfileSummary> {
        self.profiles.iter().map(|p| p.summary()).collect()
    }

    /// The script for a port, by its name: the best match, else the generic keyboard.
    pub fn detect(&self, port: &str) -> Option<&ControllerProfile> {
        self.profiles
            .iter()
            .filter_map(|p| Some((p.match_score(port)?, p)))
            .max_by_key(|(score, _)| *score)
            .map(|(_, p)| p)
            .or_else(|| self.get(GENERIC))
    }
}
