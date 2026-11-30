//! The shipped catalog: sets whose licence was read at its source and allows redistribution.
//!
//! No sample data is in the repository: an entry is a name, a URL, a hash and the licence, and
//! the bank is downloaded only when someone asks for it ([`crate::download`]).

use crate::model::Entry;
use std::sync::OnceLock;

const JSON: &str = include_str!("catalog.json");

static ENTRIES: OnceLock<Vec<Entry>> = OnceLock::new();

/// Every catalog entry (origin `catalog`).
pub fn entries() -> Vec<Entry> {
    ENTRIES
        .get_or_init(|| serde_json::from_str(JSON).expect("catalog.json is valid"))
        .clone()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::*;

    #[test]
    fn every_catalog_entry_is_vetted() {
        let es = entries();
        assert!(es.len() >= 4);
        let mut ids = std::collections::HashSet::new();
        for e in &es {
            assert!(valid_id(&e.id), "{}", e.id);
            assert!(ids.insert(e.id.clone()), "duplicate {}", e.id);
            assert_eq!(e.origin, Origin::Catalog, "{}", e.id);
            // Only redistributable licences are offered, each with its page and credit.
            assert!(e.licence.redistributable(), "{}: {}", e.id, e.licence.id);
            assert!(e.licence.url.starts_with("https://"), "{}", e.id);
            if e.licence.needs_attribution() {
                assert!(!e.attribution.is_empty(), "{} needs its credit", e.id);
            }
            let s = e.source.as_ref().expect("a catalog entry has a source");
            assert!(crate::download::check_url(&s.url).is_ok(), "{}", e.id);
            assert_eq!(s.sha256.len(), 64, "{} has no hash", e.id);
            assert!(s.size > 0, "{}", e.id);
            assert_ne!(s.archive, Archive::None, "{}", e.id);
        }
        // The first families the studio wants real recordings for.
        for family in [
            "Piano", "Strings", "Winds", "Brass", "Guitar", "Drums", "Mallets",
        ] {
            assert!(es.iter().any(|e| e.family == family), "no {family}");
        }
    }
}
