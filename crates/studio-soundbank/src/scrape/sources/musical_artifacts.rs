//! Musical Artifacts (musical-artifacts.com): a community collection of SoundFonts and SFZ banks
//! with a JSON API. Each artifact states a licence in its own field. The API's `file_hash` is
//! not the SHA-256 of the file it serves (checked against a real download), and the file host
//! challenges automated clients (a Cloudflare check, HTTP 403) that the studio does not get around:
//! these candidates are listed with their licence and a link to their page ("get it from the
//! source"), and no download is offered.
//!
//! The API is read a few pages at a time (20 artifacts a page, newest first); robots.txt asks
//! for a five second delay between requests, which the client keeps.

use super::super::{Adapter, Candidate, Parsed};
use super::guess_family;
use crate::model::Format;
use serde_json::Value;

pub struct MusicalArtifacts;

const API: &str = "https://musical-artifacts.com/artifacts.json";
/// Pages read per format in one run: 60 of the newest artifacts of each.
const PAGES_PER_FORMAT: u32 = 3;

impl Adapter for MusicalArtifacts {
    fn id(&self) -> &'static str {
        "musical-artifacts"
    }

    fn name(&self) -> &'static str {
        "Musical Artifacts"
    }

    fn site(&self) -> &'static str {
        "https://musical-artifacts.com/"
    }

    fn about(&self) -> &'static str {
        "Community SoundFonts and SFZ banks through its JSON API; each artifact states its licence. Listed with a link: its file host does not serve automated clients."
    }

    fn seeds(&self) -> Vec<String> {
        vec![
            format!("{API}?formats=sf2&page=1"),
            format!("{API}?formats=sfz&page=1"),
        ]
    }

    fn max_pages(&self) -> usize {
        (2 * PAGES_PER_FORMAT) as usize
    }

    fn parse(&self, url: &str, body: &str) -> Result<Parsed, String> {
        let v: Value = serde_json::from_str(body).map_err(|e| format!("not JSON: {e}"))?;
        let items = v.as_array().ok_or("the API did not answer a list")?;
        let mut out = Parsed::default();
        for it in items {
            let s = |k: &str| it.get(k).and_then(Value::as_str).unwrap_or("").trim();
            let Some(id) = it.get("id").and_then(Value::as_u64) else {
                out.skipped += 1;
                continue;
            };
            let name = s("name");
            let formats: Vec<String> = it
                .get("formats")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .map(|f| f.trim_start_matches('.').to_ascii_lowercase())
                        .collect()
                })
                .unwrap_or_default();
            let format = if formats.iter().any(|f| f == "sf2") {
                Format::Sf2
            } else if formats.iter().any(|f| f == "sfz") {
                Format::Sfz
            } else {
                out.skipped += 1; // not a bank this studio loads
                continue;
            };
            if name.is_empty() {
                out.skipped += 1;
                continue;
            }
            let page = format!("https://musical-artifacts.com/artifacts/{id}");
            let mut c = Candidate::new(&id.to_string(), name, &page, format);
            let tags: Vec<String> = it
                .get("tags")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default();
            c.family = guess_family(&format!("{name} {}", tags.join(" "))).into();
            c.author = s("author").into();
            // The API gives a file address, but the file host answers automated clients with a
            // Cloudflare challenge (HTTP 403), which the studio does not try to get around: the
            // candidate is a link to its page, and the user fetches the file there.
            let label = s("license");
            // The field itself is the evidence, with its meaning spelled out so it reads on
            // its own (`by-3` is Creative Commons Attribution 3.0).
            c.licence_lines = vec![format!(
                "License field: \"{label}\" ({})",
                licence_words(label)
            )];
            c.licence_page = url.into();
            c.notes = s("description").lines().next().unwrap_or("").to_string();
            c.tags = tags;
            c.tags.push("musical-artifacts".into());
            out.candidates.push(c);
        }
        // A full page may have a next one.
        if items.len() >= 20 {
            if let Some((base, page)) = url.rsplit_once("page=") {
                if let Ok(n) = page.parse::<u32>() {
                    if n < PAGES_PER_FORMAT {
                        out.follow.push(format!("{base}page={}", n + 1));
                    }
                }
            }
        }
        Ok(out)
    }
}

/// What Musical Artifacts' `license` labels say, in words the classifier reads.
fn licence_words(label: &str) -> String {
    let l = label.trim().to_ascii_lowercase();
    match l.as_str() {
        "" => return "none given".into(),
        "public" | "cc-0" | "cc0" => return "public domain".into(),
        "copyright" => return "copyright, all rights reserved".into(),
        "gray" | "grey" => return "gray area".into(),
        "various" => return "various, mixed terms".into(),
        "wtfpl" => return "WTFPL".into(),
        _ => {}
    }
    if let Some(v) = l.strip_prefix("gpl") {
        return format!("GNU General Public License{}", v.replace('-', " "));
    }
    if l.starts_with("by") {
        let mut words = vec!["Creative Commons Attribution".to_string()];
        let mut version = String::new();
        for part in l.split('-') {
            match part {
                "by" => {}
                "sa" => words.push("ShareAlike".into()),
                "nc" => words.push("NonCommercial".into()),
                "nd" => words.push("NoDerivs".into()),
                n if n.chars().all(|c| c.is_ascii_digit()) => version = format!(" {n}.0"),
                _ => return label.to_string(),
            }
        }
        return format!("{}{version}", words.join("-"));
    }
    label.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn licence_labels_are_spelled_out() {
        assert_eq!(licence_words("by"), "Creative Commons Attribution");
        assert_eq!(licence_words("by-3"), "Creative Commons Attribution 3.0");
        assert_eq!(
            licence_words("by-nc-sa"),
            "Creative Commons Attribution-NonCommercial-ShareAlike"
        );
        assert_eq!(
            licence_words("by-nd-3"),
            "Creative Commons Attribution-NoDerivs 3.0"
        );
        assert_eq!(licence_words("public"), "public domain");
        assert_eq!(licence_words("gpl-v3"), "GNU General Public License v3");
        assert_eq!(licence_words("weird"), "weird");
    }
}
