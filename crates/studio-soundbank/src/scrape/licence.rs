//! Judging a licence from what a source page says.
//!
//! The scraper does not trust a page: it reads the lines that mention a licence and sorts the bank
//! into [`LicenceClass::Open`] (public domain, CC-BY, MIT-style: may be offered as a download),
//! [`LicenceClass::Restricted`] (a restriction is stated: non-commercial, no redistribution,
//! copyleft, paid) or [`LicenceClass::Unclear`] (nothing found, or terms that are not standard).
//! Any restriction found anywhere wins over an open licence found elsewhere on the page: a bank
//! described as "CC0, but the samples are CC-BY-NC" is restricted. The line that decided is kept
//! with the page it came from.

use crate::model::{Evidence, Licence, LicenceClass};

/// The longest evidence line kept.
const MAX_LINE: usize = 300;

#[derive(Debug, Clone, PartialEq)]
pub struct Judgement {
    pub class: LicenceClass,
    pub licence: Licence,
    pub evidence: Evidence,
}

/// Judges the licence of a bank from the lines of `page` that talk about it.
pub fn classify(page: &str, lines: &[String]) -> Judgement {
    let mut open: Option<(Licence, &String)> = None;
    let mut other: Option<(Licence, &String)> = None;
    for line in lines {
        match scan(line) {
            Some((LicenceClass::Restricted, l)) => {
                return judgement(LicenceClass::Restricted, l, page, line)
            }
            Some((LicenceClass::Open, l)) => {
                open.get_or_insert((l, line));
            }
            Some((LicenceClass::Unclear, l)) => {
                other.get_or_insert((l, line));
            }
            None => {}
        }
    }
    if let Some((l, line)) = open {
        return judgement(LicenceClass::Open, l, page, line);
    }
    if let Some((l, line)) = other {
        return judgement(LicenceClass::Unclear, l, page, line);
    }
    Judgement {
        class: LicenceClass::Unclear,
        licence: Licence::unknown(),
        evidence: Evidence {
            page: page.into(),
            line: String::new(),
        },
    }
}

fn judgement(class: LicenceClass, licence: Licence, page: &str, line: &str) -> Judgement {
    Judgement {
        class,
        licence,
        evidence: Evidence {
            page: page.into(),
            line: clip(line, MAX_LINE),
        },
    }
}

/// `s` cut to at most `max` characters, with an ellipsis when cut.
pub fn clip(s: &str, max: usize) -> String {
    let s: String = s.chars().filter(|c| !c.is_control()).collect();
    let s = s.trim();
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

fn lic(id: &str, name: &str, url: &str) -> Licence {
    Licence {
        id: id.into(),
        name: name.into(),
        url: url.into(),
    }
}

/// The class and licence a single line states, if it states one.
pub fn scan(line: &str) -> Option<(LicenceClass, Licence)> {
    // Typographic dashes are hyphens; a version stuck to its letters (`nc4.0`) is its own word.
    let l: String = line
        .to_ascii_lowercase()
        .chars()
        .map(|c| match c {
            '\u{2010}'..='\u{2015}' | '\u{2212}' => '-',
            c => c,
        })
        .collect();
    let mut spaced = String::with_capacity(l.len() + 8);
    let mut prev: Option<char> = None;
    for c in l.chars() {
        if prev.is_some_and(|p| {
            p.is_ascii_alphabetic() != c.is_ascii_alphabetic()
                && p.is_ascii_alphanumeric()
                && c.is_ascii_alphanumeric()
        }) {
            spaced.push(' ');
        }
        spaced.push(c);
        prev = Some(c);
    }
    let tokens: Vec<&str> = spaced
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|t| !t.is_empty())
        .collect();
    let has = |t: &str| tokens.contains(&t);
    let any = |needles: &[&str]| needles.iter().any(|n| l.contains(n));
    // Two words next to each other (`cc by`, not "recorded by Sarah" or "since samples").
    let pair = |a: &str, b: &str| tokens.windows(2).any(|w| w[0] == a && w[1] == b);
    let page_url = find_url(line, "creativecommons.org");

    // Restrictions first.
    let nc = any(&[
        "non-commercial",
        "noncommercial",
        "non commercial",
        "by-nc",
        "cc-nc",
        "not for commercial",
        "no commercial",
        "not licensed for commercial",
        "commercial use is prohibited",
        "commercial use is not",
        "commercial use requires",
        "commercial use only with",
        "not be used commercially",
        "personal use only",
        "non-profit use only",
    ]);
    if nc || pair("by", "nc") {
        let sa = any(&[
            "nc-sa",
            "noncommercial-sharealike",
            "non-commercial-sharealike",
        ]) || pair("nc", "sa");
        let nd = any(&["nc-nd"]) || pair("nc", "nd");
        let id = format!(
            "CC-BY-NC{}{}",
            if sa {
                "-SA"
            } else if nd {
                "-ND"
            } else {
                ""
            },
            version_near(&l)
        );
        return Some((
            LicenceClass::Restricted,
            lic(&id, "Creative Commons, non-commercial", &page_url),
        ));
    }
    if any(&["by-nd", "noderiv", "no derivative", "no-derivative"]) || pair("by", "nd") {
        return Some((
            LicenceClass::Restricted,
            lic("CC-BY-ND", "Creative Commons, no derivatives", &page_url),
        ));
    }
    let says_no_redistribution = l.contains("redistribut")
        && any(&[
            "prohibit",
            "forbidden",
            "not permitted",
            "not allowed",
            "not granted",
        ]);
    if says_no_redistribution
        || any(&[
            "no redistribution",
            "not redistribute",
            "not be redistributed",
            "no-redistribution",
            "redistribution is not",
            "redistribution is prohibited",
            "all rights reserved",
            "not for redistribution",
            "may not be shared",
            "do not share",
            "do not redistribute",
            "don't redistribute",
            "not redistributable",
            "not be sold",
            "not for resale",
            "not for sale",
            "no resale",
        ])
    {
        return Some((
            LicenceClass::Restricted,
            lic("all-rights-reserved", "Redistribution not allowed", ""),
        ));
    }
    if any(&["general public license"]) || has("gpl") || has("lgpl") || has("agpl") {
        let id = if has("lgpl") {
            "LGPL"
        } else if has("agpl") {
            "AGPL"
        } else {
            "GPL"
        };
        return Some((
            LicenceClass::Restricted,
            lic(id, "Copyleft licence", &page_url),
        ));
    }
    if l.trim() == "commercial"
        || any(&["commercial product", "for sale", "purchase required"])
        || has("paid")
        || has("proprietary")
        || has("freeware")
        || l.trim() == "copyright"
    {
        return Some((
            LicenceClass::Restricted,
            lic("proprietary", "Free or paid, but not redistributable", ""),
        ));
    }

    // Open licences.
    if any(&["publicdomain/zero", "cc0", "cc-0", "creative commons zero"]) || pair("cc", "0") {
        return Some((
            LicenceClass::Open,
            lic(
                "CC0-1.0",
                "Creative Commons CC0 1.0 Universal",
                "https://creativecommons.org/publicdomain/zero/1.0/",
            ),
        ));
    }
    if any(&["public domain", "publicdomain", "public-domain"]) || l.trim() == "public" {
        return Some((
            LicenceClass::Open,
            lic("Public-Domain", "Public domain", &page_url),
        ));
    }
    let sa =
        any(&["by-sa", "attribution-sharealike", "attribution sharealike"]) || pair("by", "sa");
    if sa || any(&["cc-by", "licenses/by/", "creative commons attribution"]) || pair("cc", "by") {
        let v = version_near(&l);
        let id = format!("CC-BY{}{v}", if sa { "-SA" } else { "" });
        let url = if page_url.is_empty() {
            let slug = if sa { "by-sa" } else { "by" };
            match v.strip_prefix('-') {
                Some(n) => format!("https://creativecommons.org/licenses/{slug}/{n}/"),
                None => String::new(),
            }
        } else {
            page_url
        };
        let name = if sa {
            "Creative Commons Attribution-ShareAlike"
        } else {
            "Creative Commons Attribution"
        };
        return Some((LicenceClass::Open, lic(&id, name, &url)));
    }
    if has("wtfpl") {
        return Some((LicenceClass::Open, lic("WTFPL", "WTFPL", "")));
    }
    if has("unlicense") {
        return Some((LicenceClass::Open, lic("Unlicense", "The Unlicense", "")));
    }
    if has("mit") && (has("license") || has("licence") || l.trim() == "mit") {
        return Some((LicenceClass::Open, lic("MIT", "MIT License", "")));
    }
    if has("bsd") {
        return Some((LicenceClass::Open, lic("BSD-3-Clause", "BSD License", "")));
    }
    if has("apache") {
        return Some((
            LicenceClass::Open,
            lic("Apache-2.0", "Apache License 2.0", ""),
        ));
    }
    // A statement that is plainly about terms but not a standard one.
    if matches!(l.trim(), "custom" | "other" | "gray" | "grey" | "unknown")
        || any(&[
            "gray area",
            "own license",
            "own licence",
            "custom license",
            "custom licence",
        ])
    {
        return Some((
            LicenceClass::Unclear,
            lic("unknown", "Terms not standard or not stated", ""),
        ));
    }
    None
}

/// `-4.0` when a Creative Commons version stands close after the licence's name in `l`, else
/// an empty string.
fn version_near(l: &str) -> String {
    let at = [
        "attribution",
        "cc-by",
        "cc by",
        "licenses/by",
        "by-sa",
        "by-nc",
        "by nc",
        "noncommercial",
        "non-commercial",
    ]
    .iter()
    .filter_map(|m| l.find(m))
    .min()
    .unwrap_or(0);
    let tail = &l[at..];
    for v in ["4.0", "3.0", "2.5", "2.0"] {
        // Only a version close to the licence name, not a number later in a sentence.
        if tail.find(v).is_some_and(|p| p <= 40) {
            return format!("-{v}");
        }
    }
    String::new()
}

/// The first `http(s)://` URL in `text` that contains `host_part`, without trailing punctuation.
fn find_url(text: &str, host_part: &str) -> String {
    for w in text.split(|c: char| c.is_whitespace() || matches!(c, '(' | ')' | '"' | '<' | '>')) {
        if (w.starts_with("http://") || w.starts_with("https://")) && w.contains(host_part) {
            let u = w.trim_end_matches(['.', ',', ';']);
            return u.replacen("http://", "https://", 1);
        }
    }
    String::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(text: &str) -> (LicenceClass, String) {
        let j = classify("https://example.org/p", &[text.to_string()]);
        (j.class, j.licence.id)
    }

    #[test]
    fn open_licences_are_recognised_with_their_version() {
        for (text, id) in [
            ("Published under the terms of the Creative Commons CC0 1.0 public domain dedication (http://creativecommons.org/publicdomain/zero/1.0/)", "CC0-1.0"),
            ("CC-BY-4.0", "CC-BY-4.0"),
            ("CC-BY-3.0", "CC-BY-3.0"),
            ("Licensed under Creative Commons Attribution 3.0 (https://creativecommons.org/licenses/by/3.0/)", "CC-BY-3.0"),
            ("CC-BY-SA-4.0", "CC-BY-SA-4.0"),
            ("CC-BY", "CC-BY"),
            ("Public Domain", "Public-Domain"),
            ("public", "Public-Domain"),
            ("Released under the MIT License", "MIT"),
            ("wtfpl", "WTFPL"),
        ] {
            let (class, got) = one(text);
            assert_eq!((class, got.as_str()), (LicenceClass::Open, id), "{text}");
        }
    }

    #[test]
    fn restrictions_are_found_and_win_over_an_open_line() {
        for text in [
            "CC-BY-NC-4.0",
            "CC-BY-NC-SA-4.0",
            "License for samples: CC-BY-NC License for everything else: CC0",
            "Free for non-commercial use only",
            "No redistribution of the samples",
            "Commercial",
            "Copyright",
            "All rights reserved",
            "GNU General Public License v3",
            "CC BY-ND 4.0",
        ] {
            assert_eq!(one(text).0, LicenceClass::Restricted, "{text}");
        }
        let j = classify(
            "https://example.org/p",
            &[
                "Made with CC0 samples.".into(),
                "Not for commercial use.".into(),
            ],
        );
        assert_eq!(j.class, LicenceClass::Restricted);
        assert_eq!(j.evidence.line, "Not for commercial use.");
        assert_eq!(one("CC-BY-NC-SA-4.0").1, "CC-BY-NC-SA-4.0");
        assert!(!lic_of("CC-BY-NC-4.0").redistributable());
    }

    fn lic_of(text: &str) -> Licence {
        classify("p", &[text.into()]).licence
    }

    #[test]
    fn words_that_only_look_like_a_licence_are_not_one() {
        for text in [
            "Samples recorded by Samuel Jones",
            "Made by Sarah.",
            "Thanks to Gary, recorded since samples were free",
            "A piano by NCC or by NDR",
            "Roland TR cc 8",
        ] {
            assert_eq!(
                classify("p", &[text.into()]).class,
                LicenceClass::Unclear,
                "{text}"
            );
        }
        // The real wordings still read.
        assert_eq!(one("CC BY SA 4.0").1, "CC-BY-SA-4.0");
        assert_eq!(one("licensed cc by 4.0").1, "CC-BY-4.0");
        assert_eq!(one("CC 0").1, "CC0-1.0");
        assert_eq!(one("CC BY NC SA 4.0").0, LicenceClass::Restricted);
        assert_eq!(one("CC BY ND").0, LicenceClass::Restricted);
    }

    #[test]
    fn spellings_with_the_version_stuck_on_and_plain_english_restrictions() {
        assert_eq!(one("CC BY NC4.0").0, LicenceClass::Restricted);
        assert_eq!(one("CC BY NC4.0").1, "CC-BY-NC-4.0");
        assert_eq!(one("CC BY SA4.0").1, "CC-BY-SA-4.0");
        assert_eq!(one("CC BY4.0").1, "CC-BY-4.0");
        assert_eq!(one("CC0").1, "CC0-1.0");
        assert_eq!(
            one("Non\u{2011}commercial projects only").0,
            LicenceClass::Restricted
        );
        for text in [
            "Published under CC-BY 4.0. Commercial use is prohibited.",
            "Redistribution of these files is prohibited.",
            "Please don't redistribute this bank.",
            "These samples are not redistributable.",
            "Not licensed for commercial use.",
            "Commercial use requires written permission.",
            "This bank may not be sold or redistributed.",
            "Not for resale.",
        ] {
            assert_eq!(one(text).0, LicenceClass::Restricted, "{text}");
        }
    }

    #[test]
    fn nothing_found_or_nonstandard_terms_are_unclear_with_the_page_as_evidence() {
        let j = classify("https://example.org/p", &["A nice grand piano.".into()]);
        assert_eq!(j.class, LicenceClass::Unclear);
        assert_eq!(j.licence.id, "unknown");
        assert!(!j.licence.redistributable());
        assert_eq!(
            j.evidence,
            Evidence {
                page: "https://example.org/p".into(),
                line: String::new()
            }
        );
        assert_eq!(one("Custom").0, LicenceClass::Unclear);
        assert_eq!(one("gray area").0, LicenceClass::Unclear);
        assert_eq!(classify("p", &[]).class, LicenceClass::Unclear);
    }

    #[test]
    fn only_open_licences_can_be_redistributed() {
        for (text, ok) in [
            ("CC0", true),
            ("CC-BY-4.0", true),
            ("CC-BY-SA-3.0", true),
            ("MIT License", true),
            ("CC-BY-NC", false),
            ("Commercial", false),
            ("GPL", false),
            ("nothing", false),
        ] {
            assert_eq!(lic_of(text).redistributable(), ok, "{text}");
        }
    }

    #[test]
    fn a_long_line_is_clipped_and_stripped_of_control_characters() {
        let long = format!("CC0 {}", "x".repeat(1000));
        let j = classify("p", &[long]);
        assert!(j.evidence.line.chars().count() <= MAX_LINE);
        assert!(j.evidence.line.ends_with('…'));
        assert_eq!(clip("a\u{7}b\nc", 10), "abc");
    }
}
