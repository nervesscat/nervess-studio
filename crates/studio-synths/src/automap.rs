//! Auto-mapping a folder of samples into multisampler zones from their file names, the way
//! sample libraries name them: `Piano_C4_mf_rr2.wav`, `Bass-F#2-v3.wav`, `Strings 60 rel.wav`.
//!
//! - the **note** is the last token that reads as one (`C4`, `F#2`, `Db3`, or 0..127);
//! - a **velocity layer** is a dynamic (`ppp` `pp` `p` `mp` `mf` `f` `ff` `fff`) or `v<n>` /
//!   `vel<n>` / `layer<n>`; the layers found for a note split velocities 1..127 evenly, softest
//!   first;
//! - a **round robin** take is `rr<n>` / `seq<n>` / `take<n>`;
//! - **release** samples carry `rel`, `release` or `rls` and become `trigger=release` zones.
//!
//! Each note's zones reach half-way to the neighbouring notes, so the keyboard is covered.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use crate::sampler::note_in_name;
use crate::sfz::{Region, Trigger};

const DYNAMICS: [&str; 8] = ["ppp", "pp", "p", "mp", "mf", "f", "ff", "fff"];

#[derive(Debug, Clone, PartialEq)]
struct Named {
    note: u8,
    /// Sort key of the velocity layer (lower = softer); 0 when the name has none.
    layer: u32,
    rr: u32,
    release: bool,
    path: String,
}

fn number_after<'a>(t: &'a str, prefixes: &[&str]) -> Option<u32> {
    prefixes
        .iter()
        .find_map(|p| t.strip_prefix(p))
        .filter(|rest| !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()))
        .and_then(|rest| rest.parse().ok())
}

fn parse_name(stem: &str) -> Option<(u8, u32, u32, bool)> {
    let tokens: Vec<String> = stem
        .split(['_', '-', ' ', '.'])
        .filter(|t| !t.is_empty())
        .map(|t| t.to_ascii_lowercase())
        .collect();
    let mut layer = 0;
    let mut rr = 0;
    let mut release = false;
    let mut rest = Vec::new();
    for t in &tokens {
        if let Some(i) = DYNAMICS.iter().position(|d| d == t) {
            layer = 1 + i as u32;
        } else if let Some(n) = number_after(t, &["vel", "layer", "v"]) {
            layer = 100 + n;
        } else if let Some(n) = number_after(t, &["rr", "seq", "take"]) {
            rr = n;
        } else if ["rel", "release", "rls"].contains(&t.as_str()) {
            release = true;
        } else {
            rest.push(t.as_str());
        }
    }
    let note = note_in_name(&rest.join("_"))?;
    Some((note, layer, rr, release))
}

/// Zones for every WAV in `dir` whose name holds a note.
pub fn map_folder(dir: &Path) -> Result<Vec<Region>, String> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let path = entry.map_err(|e| e.to_string())?.path();
        if !path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("wav"))
        {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        if let Some((note, layer, rr, release)) = parse_name(stem) {
            found.push(Named {
                note,
                layer,
                rr,
                release,
                path: path.to_string_lossy().into_owned(),
            });
        }
    }
    if found.is_empty() {
        return Err(format!("no note-named WAV files in {}", dir.display()));
    }
    found.sort_by(|a, b| {
        (a.note, a.release, a.layer, a.rr, &a.path)
            .cmp(&(b.note, b.release, b.layer, b.rr, &b.path))
    });
    Ok(regions(&found))
}

fn regions(found: &[Named]) -> Vec<Region> {
    let notes: Vec<u8> = found
        .iter()
        .map(|n| n.note)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let mut ranges = BTreeMap::new();
    let mut lo = 0u8;
    for (i, &n) in notes.iter().enumerate() {
        let hi = notes
            .get(i + 1)
            .map_or(127, |&next| ((n as u16 + next as u16) / 2) as u8);
        ranges.insert(n, (lo, hi));
        lo = hi.saturating_add(1);
    }
    let mut out = Vec::new();
    for &note in &notes {
        for release in [false, true] {
            let group: Vec<&Named> = found
                .iter()
                .filter(|f| f.note == note && f.release == release)
                .collect();
            let layers: Vec<u32> = group
                .iter()
                .map(|f| f.layer)
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect();
            for (li, &layer) in layers.iter().enumerate() {
                let n = layers.len() as u32;
                let lovel = 1 + (li as u32 * 127 / n) as u8;
                let hivel = ((li as u32 + 1) * 127 / n) as u8;
                let takes: Vec<&&Named> = group.iter().filter(|f| f.layer == layer).collect();
                for (ti, f) in takes.iter().enumerate() {
                    let (lokey, hikey) = ranges[&note];
                    out.push(Region {
                        sample: f.path.clone(),
                        lokey,
                        hikey,
                        lovel,
                        hivel,
                        keycenter: Some(note),
                        seq_length: takes.len().min(100) as u8,
                        seq_position: (ti + 1).min(100) as u8,
                        trigger: if release {
                            Trigger::Release
                        } else {
                            Trigger::Attack
                        },
                        ..Region::default()
                    });
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_notes_layers_takes_and_releases() {
        assert_eq!(parse_name("Piano_C4_mf_rr2"), Some((60, 5, 2, false)));
        assert_eq!(parse_name("Bass-F#2-v3"), Some((42, 103, 0, false)));
        assert_eq!(parse_name("Strings 60 rel"), Some((60, 0, 0, true)));
        assert_eq!(parse_name("kick"), None);
    }

    #[test]
    fn maps_a_folder() {
        let dir = std::env::temp_dir().join(format!("automap-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for name in [
            "P_C4_p_rr1.wav",
            "P_C4_p_rr2.wav",
            "P_C4_f.wav",
            "P_G4_p.wav",
            "P_C4_rel.wav",
            "notes.txt",
            "P_noise.wav",
        ] {
            std::fs::write(dir.join(name), b"x").unwrap();
        }
        let z = map_folder(&dir).unwrap();
        assert_eq!(z.len(), 5);
        let c4: Vec<&Region> = z.iter().filter(|r| r.keycenter == Some(60)).collect();
        assert_eq!(c4.len(), 4);
        // Soft layer: two takes on 1..63, loud layer on 64..127.
        let soft: Vec<_> = c4
            .iter()
            .filter(|r| r.trigger == Trigger::Attack && r.hivel == 63)
            .collect();
        assert_eq!(soft.len(), 2);
        assert_eq!(
            soft.iter()
                .map(|r| (r.seq_position, r.seq_length))
                .collect::<Vec<_>>(),
            [(1, 2), (2, 2)]
        );
        assert!(c4.iter().any(|r| (r.lovel, r.hivel) == (64, 127)));
        let rel = c4.iter().find(|r| r.trigger == Trigger::Release).unwrap();
        assert_eq!((rel.lovel, rel.hivel), (1, 127));
        // C4 reaches up to half-way to G4, which covers the rest.
        assert_eq!((c4[0].lokey, c4[0].hikey), (0, 63));
        let g4 = z.iter().find(|r| r.keycenter == Some(67)).unwrap();
        assert_eq!((g4.lokey, g4.hikey), (64, 127));
        std::fs::remove_dir_all(dir).ok();
        assert!(map_folder(Path::new("/nonexistent-folder")).is_err());
    }
}
