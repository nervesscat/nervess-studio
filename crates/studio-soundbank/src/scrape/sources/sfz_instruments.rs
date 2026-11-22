//! The SFZ Instruments catalogue (sfzinstruments.github.io): a curated list of SFZ instruments,
//! by category, each row naming the licence and the download's size.
//!
//! The catalogue links to each instrument's own page or repository rather than to a file, so its
//! candidates are listed with their licence and a link, and the studio does not download them:
//! "get it from the source". Paid products the catalogue also lists are left out.

use super::super::html::Doc;
use super::super::{Adapter, Candidate, Parsed};
use super::parse_size;
use crate::download::resolve_location;
use crate::model::Format;

pub struct SfzInstruments;

const HOME: &str = "https://sfzinstruments.github.io/";

impl Adapter for SfzInstruments {
    fn id(&self) -> &'static str {
        "sfz-instruments"
    }

    fn name(&self) -> &'static str {
        "SFZ Instruments"
    }

    fn site(&self) -> &'static str {
        HOME
    }

    fn about(&self) -> &'static str {
        "The SFZ Instruments catalogue: free SFZ instruments by category with their licences; links to each instrument's page."
    }

    fn seeds(&self) -> Vec<String> {
        vec![HOME.into()]
    }

    fn max_pages(&self) -> usize {
        24
    }

    fn parse(&self, url: &str, body: &str) -> Result<Parsed, String> {
        let doc = Doc::parse(body);
        let mut out = Parsed::default();
        let Some(table) = doc
            .find_all(0, "table")
            .into_iter()
            .find(|&t| doc.attr(t, "id") == Some("table-instruments"))
        else {
            // The front page: its category links are the `h4` headings.
            for h in doc.find_all(0, "h4") {
                if let Some(a) = doc.find(h, "a").and_then(|a| doc.attr(a, "href")) {
                    if !a.contains("://") && !a.starts_with(['#', '/']) && !a.contains('/') {
                        out.follow.push(resolve_location(url, &format!("{a}/")));
                    }
                }
            }
            return Ok(out);
        };
        // "Instruments | Pianos": the part after the bar is the category.
        let family = doc
            .find(0, "h1")
            .map(|h| doc.text(h))
            .and_then(|t| t.rsplit_once('|').map(|(_, c)| c.trim().to_string()))
            .filter(|c| !c.is_empty())
            .unwrap_or_else(|| "Other".into());
        for row in doc.find_all(table, "tr") {
            let cells = doc.find_all(row, "td");
            if cells.len() < 6 {
                continue; // the header
            }
            let Some(link) = doc.find(cells[0], "a").and_then(|a| doc.attr(a, "href")) else {
                continue;
            };
            let name = doc.text(cells[0]);
            let licence = doc.text(cells[2]);
            if name.is_empty() {
                continue;
            }
            if licence.eq_ignore_ascii_case("commercial") {
                out.skipped += 1;
                continue;
            }
            let page = resolve_location(url, link);
            let mut c = Candidate::new(&key_of(&page), &name, &page, Format::Sfz);
            c.family = family.clone();
            c.author = doc.text(cells[1]);
            c.size = parse_size(&doc.text(cells[5]));
            c.licence_lines = if licence.is_empty() {
                Vec::new()
            } else {
                vec![format!("License: {licence}")]
            };
            c.licence_page = url.into();
            c.notes = doc.text(cells[4]);
            c.tags = vec![
                family.to_ascii_lowercase(),
                "sfz".into(),
                "sfz-instruments".into(),
            ];
            out.candidates.push(c);
        }
        Ok(out)
    }
}

/// The bank's identity: its page without the scheme.
fn key_of(page: &str) -> String {
    page.split_once("://")
        .map_or(page, |(_, r)| r)
        .trim_end_matches('/')
        .to_string()
}
