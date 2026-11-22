//! The sources discovery reads. One file each; add a source by writing its [`Adapter`] and
//! listing it in [`all`].
//!
//! Each adapter reads what a site already publishes for programs rather than guessing at its
//! pages: Musical Artifacts has a JSON API, FreePats and the SFZ Instruments catalogue have
//! plain, regular pages. None of them is asked for more than a few pages per run (see each
//! adapter's `max_pages`), through the polite client.

mod freepats;
mod musical_artifacts;
mod sfz_instruments;

use super::Adapter;

/// Every source, in the order a run reads them.
pub fn all() -> Vec<Box<dyn Adapter>> {
    vec![
        Box::new(freepats::FreePats),
        Box::new(sfz_instruments::SfzInstruments),
        Box::new(musical_artifacts::MusicalArtifacts),
    ]
}

/// The sources with these ids (all of them when `ids` is empty).
pub fn select(ids: &[String]) -> Result<Vec<Box<dyn Adapter>>, String> {
    let mut all = all();
    if ids.is_empty() {
        return Ok(all);
    }
    for id in ids {
        if !all.iter().any(|a| a.id() == id) {
            let known: Vec<_> = all.iter().map(|a| a.id()).collect();
            return Err(format!(
                "no discovery source `{id}`; the sources are: {}",
                known.join(", ")
            ));
        }
    }
    all.retain(|a| ids.iter().any(|i| i == a.id()));
    Ok(all)
}

/// `2.3MiB`, `156.2 MB`, `394+ MB`, `1.6 GB`: a size in bytes (0 when there is none).
pub(crate) fn parse_size(text: &str) -> u64 {
    let t = text.trim();
    let num: String = t
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    let Ok(n) = num.parse::<f64>() else { return 0 };
    let unit = t[num.len()..]
        .trim_start_matches(['+', ' ', '~'])
        .to_ascii_lowercase();
    let mult: f64 = match unit.as_str() {
        "b" => 1.0,
        "kb" => 1e3,
        "kib" => 1024.0,
        "mb" => 1e6,
        "mib" => 1048576.0,
        "gb" => 1e9,
        "gib" => 1073741824.0,
        _ => return 0,
    };
    (n * mult) as u64
}

/// `ChromaticPercussion` → `Chromatic Percussion`.
pub(crate) fn split_camel(s: &str) -> String {
    let mut out = String::new();
    let mut prev_lower = false;
    for c in s.chars() {
        if c.is_ascii_uppercase() && prev_lower {
            out.push(' ');
        }
        prev_lower = c.is_ascii_lowercase() || c.is_ascii_digit();
        out.push(c);
    }
    out
}

/// A family for a bank from its name and tags (`Other` when nothing says).
pub(crate) fn guess_family(text: &str) -> &'static str {
    let t = text.to_ascii_lowercase();
    let words: Vec<&str> = t
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let has = |ws: &[&str]| ws.iter().any(|w| words.contains(w));
    if has(&[
        "piano",
        "pianos",
        "rhodes",
        "wurlitzer",
        "clavinet",
        "harpsichord",
    ]) {
        "Piano"
    } else if has(&[
        "drum",
        "drums",
        "kick",
        "snare",
        "hihat",
        "percussion",
        "cymbal",
        "tom",
    ]) {
        "Drums"
    } else if has(&["organ", "accordion", "harmonium"]) {
        "Organ"
    } else if has(&["guitar", "ukulele", "banjo", "mandolin", "sitar"]) {
        "Guitar"
    } else if has(&["bass"]) {
        "Bass"
    } else if has(&[
        "violin",
        "viola",
        "cello",
        "strings",
        "harp",
        "orchestra",
        "orchestral",
    ]) {
        "Strings"
    } else if has(&["trumpet", "trombone", "horn", "brass", "tuba"]) {
        "Brass"
    } else if has(&[
        "flute",
        "clarinet",
        "oboe",
        "sax",
        "saxophone",
        "recorder",
        "ocarina",
    ]) {
        "Winds"
    } else if has(&[
        "xylophone",
        "marimba",
        "vibraphone",
        "glockenspiel",
        "bells",
        "bell",
        "kalimba",
    ]) {
        "Mallets"
    } else if has(&["choir", "voice", "vocal", "vocals", "voices"]) {
        "Vocals"
    } else if has(&["synth", "synthesizer", "lead", "pad"]) {
        "Synth"
    } else if has(&["gm", "general", "soundfont"]) {
        "General MIDI"
    } else {
        "Other"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_and_names() {
        assert_eq!(parse_size("2.3MiB"), 2_411_724);
        assert_eq!(parse_size("156.2 MB"), 156_200_000);
        assert_eq!(parse_size("394+ MB"), 394_000_000);
        assert_eq!(parse_size("1.6 GB"), 1_600_000_000);
        assert_eq!(parse_size(""), 0);
        assert_eq!(parse_size("lots"), 0);
        assert_eq!(split_camel("ChromaticPercussion"), "Chromatic Percussion");
        assert_eq!(guess_family("Church Steinway Grand Piano"), "Piano");
        assert_eq!(guess_family("MK8D Wild Woods Bass"), "Bass");
        assert_eq!(guess_family("zzz"), "Other");
    }

    #[test]
    fn select_knows_its_sources() {
        assert_eq!(select(&[]).unwrap().len(), all().len());
        assert!(all().len() >= 3);
        assert_eq!(select(&["freepats".into()]).unwrap().len(), 1);
        assert!(select(&["nope".into()]).err().unwrap().contains("freepats"));
        let mut ids: Vec<_> = all().iter().map(|a| a.id()).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), all().len(), "source ids are unique");
    }
}
