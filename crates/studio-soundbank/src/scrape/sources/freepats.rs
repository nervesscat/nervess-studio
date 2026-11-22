//! FreePats (freepats.zenvoid.org): free sound banks, each page stating its licence (CC0 or
//! CC-BY) and offering direct archives in SFZ and SF2.
//!
//! The front page lists the instrument pages; an instrument page has one or more banks (`h3`),
//! each with a paragraph that says what it is published under and a download table (link,
//! format, size, comments). There is no API; the pages are regular, so they are read as pages.

use super::super::html::{squash, Doc};
use super::super::licence::scan;
use super::super::{Adapter, Candidate, Parsed};
use super::{parse_size, split_camel};
use crate::download::resolve_location;
use crate::model::{Format, LicenceClass};

pub struct FreePats;

const HOME: &str = "https://freepats.zenvoid.org/index.html";

impl Adapter for FreePats {
    fn id(&self) -> &'static str {
        "freepats"
    }

    fn name(&self) -> &'static str {
        "FreePats"
    }

    fn site(&self) -> &'static str {
        "https://freepats.zenvoid.org/"
    }

    fn about(&self) -> &'static str {
        "Free sound banks (CC0 and CC-BY) as SFZ and SF2 archives; one page per instrument states the licence."
    }

    fn seeds(&self) -> Vec<String> {
        vec![HOME.into()]
    }

    fn max_pages(&self) -> usize {
        60
    }

    fn parse(&self, url: &str, body: &str) -> Result<Parsed, String> {
        let doc = Doc::parse(body);
        let index = doc
            .find_all(0, "div")
            .into_iter()
            .find(|&d| doc.has_class(d, "mainIndex"));
        if let Some(index) = index {
            // The front page: only the links to the instrument pages.
            let follow = doc
                .find_all(index, "a")
                .into_iter()
                .filter_map(|a| doc.attr(a, "href"))
                .filter(|h| h.ends_with(".html"))
                .map(|h| resolve_location(url, h))
                .collect();
            return Ok(Parsed {
                follow,
                ..Parsed::default()
            });
        }
        // An instrument page: the folder it lives in names the family.
        let family = url
            .split_once("://")
            .and_then(|(_, r)| r.split('/').nth(1))
            .filter(|seg| !seg.contains('.'))
            .map(split_camel)
            .unwrap_or_else(|| "Other".into());
        let mut out = Parsed::default();
        for h3 in doc.find_all(0, "h3") {
            let title = doc.text(h3);
            if title.is_empty() {
                continue;
            }
            // Everything up to the next bank's heading belongs to this one.
            let mut lines: Vec<String> = Vec::new();
            let mut rows: Vec<usize> = Vec::new();
            doc.walk_after(h3, |n| {
                let node = doc.node(n);
                if node.tag == "h3" {
                    return false;
                }
                match node.tag.as_str() {
                    "p" => {
                        let t = doc.text_with_links(n);
                        if !t.is_empty() {
                            lines.push(t);
                        }
                    }
                    "tr" => rows.push(n),
                    _ => {}
                }
                true
            });
            // The sentence that says what the bank is published under decides; other
            // paragraphs count only where they state a restriction.
            let says = |l: &str| {
                let l = l.to_ascii_lowercase();
                l.contains("published under")
                    || l.contains("licensed under")
                    || l.contains("released under")
                    || l.contains("under the terms")
            };
            let mut licence_lines: Vec<String> =
                lines.iter().filter(|l| says(l)).cloned().collect();
            if licence_lines.is_empty() {
                licence_lines = lines.clone();
            } else {
                licence_lines.extend(
                    lines
                        .iter()
                        .filter(|l| !says(l))
                        .filter(|l| scan(l).is_some_and(|(c, _)| c == LicenceClass::Restricted))
                        .cloned(),
                );
            }
            for row in rows {
                let cells = doc.find_all(row, "td");
                if cells.len() < 3 {
                    continue; // the header row
                }
                let Some(href) = doc
                    .find(cells[0], "a")
                    .and_then(|a| doc.attr(a, "href"))
                    .filter(|h| !h.is_empty())
                else {
                    continue;
                };
                let spans = doc.find_all(cells[1], "span");
                let has_fmt = |c: &str| spans.iter().any(|&s| doc.has_class(s, c));
                let (format, fmt_name) = if has_fmt("formatSF2") {
                    (Format::Sf2, "SF2")
                } else if has_fmt("formatSFZ") {
                    (Format::Sfz, "SFZ")
                } else {
                    out.skipped += 1; // a format this studio does not load
                    continue;
                };
                let samples = if has_fmt("formatFLAC") {
                    " FLAC"
                } else if has_fmt("formatWAV") {
                    " WAV"
                } else {
                    ""
                };
                let comments = cells
                    .get(3)
                    .map(|&c| squash(&doc.text(c)))
                    .unwrap_or_default();
                let download = resolve_location(url, href);
                let name = if comments.is_empty() {
                    format!("{title}, {fmt_name}{samples}")
                } else {
                    format!("{title} ({comments}), {fmt_name}{samples}")
                };
                let mut c = Candidate::new(&bank_key(href), &name, url, format);
                c.family = family.clone();
                c.download_url = Some(download);
                c.size = parse_size(&doc.text(cells[2]));
                c.licence_lines = licence_lines.clone();
                c.author = "the FreePats project".into();
                c.notes = format!(
                    "{fmt_name}{samples}; {}. Version and licence on its FreePats page.",
                    doc.text(cells[2])
                );
                c.tags = vec![
                    family.to_ascii_lowercase(),
                    fmt_name.to_ascii_lowercase(),
                    "freepats".into(),
                ];
                out.candidates.push(c);
            }
        }
        Ok(out)
    }
}

/// The bank's identity across versions: its file name without the extension and the date.
fn bank_key(href: &str) -> String {
    let file = href.rsplit('/').next().unwrap_or(href);
    let stem = file
        .split_once(".tar")
        .map(|(s, _)| s)
        .or_else(|| file.rsplit_once('.').map(|(s, _)| s))
        .unwrap_or(file);
    match stem.rsplit_once('-') {
        Some((head, tail)) if tail.len() == 8 && tail.bytes().all(|b| b.is_ascii_digit()) => {
            head.to_string()
        }
        _ => stem.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bank_keeps_its_key_across_versions() {
        assert_eq!(
            bank_key("Xylophone1/Xylophone-MediumMallets-SFZ+FLAC-20200706.tar.gz"),
            "Xylophone-MediumMallets-SFZ+FLAC"
        );
        assert_eq!(bank_key("a/B-SF2-20210101.tar.xz"), "B-SF2");
        assert_eq!(bank_key("a/Plain.zip"), "Plain");
    }
}
