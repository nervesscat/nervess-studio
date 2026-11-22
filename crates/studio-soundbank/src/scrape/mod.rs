//! Discovery: a scraper that finds open-source and free soundbanks on public sources and turns
//! them into **candidates** of the library.
//!
//! - A *source* is a small adapter ([`Adapter`]): it names the pages to start from and reads one
//!   page into candidates and further pages of the same site. Adding a source is one file under
//!   `sources/` and one line in [`sources::all`].
//! - Pages come through [`client::Polite`]: robots.txt, rate limit, cache, generic client name.
//! - Each candidate's licence is judged by [`licence::classify`] from the lines the adapter read,
//!   and stored with its evidence: the page and the line.
//! - The result is merged into the library file ([`Library::merge_discovered`]): the same bank
//!   found again is the same entry (no duplicates); a changed page updates it; a bank the site
//!   no longer lists goes, unless the user kept it. Banks the user removed stay removed.
//! - Nothing is downloaded: a candidate with an open licence and a direct link can be downloaded
//!   with the library's explicit, safe download; every other candidate is a link to its page.

pub mod client;
pub mod html;
pub mod licence;
pub mod robots;
pub mod sources;

#[cfg(test)]
mod tests;

use crate::download::check_url;
use crate::library::Library;
use crate::model::*;
use client::{now_secs, Pages};
use licence::{classify, clip};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};

/// The largest SoundFont the studio offers to download: the multisampler decodes a whole
/// SoundFont into memory (the Salamander piano's, 310 MB packed, needs about 5 GB), where an SFZ
/// streams its samples. Larger SoundFonts stay links to their source.
pub const MAX_SF2_DOWNLOAD: u64 = 150 << 20;

/// What an adapter found about one bank, before the licence is judged.
#[derive(Debug, Clone)]
pub struct Candidate {
    /// Identifies the bank within its source (stable across runs): a file name, an artifact id.
    pub key: String,
    pub name: String,
    pub family: String,
    pub format: Format,
    /// The page that describes the bank.
    pub page: String,
    pub download_url: Option<String>,
    pub sha256: Option<String>,
    pub size: u64,
    /// The lines of the page that state the licence (any text that may: labels, sentences).
    pub licence_lines: Vec<String>,
    /// The page those lines were read from (`page` when empty).
    pub licence_page: String,
    pub author: String,
    pub notes: String,
    pub tags: Vec<String>,
}

impl Candidate {
    /// A candidate with the fields every adapter has; the rest start empty.
    pub fn new(key: &str, name: &str, page: &str, format: Format) -> Candidate {
        Candidate {
            key: key.into(),
            name: name.into(),
            family: String::new(),
            format,
            page: page.into(),
            download_url: None,
            sha256: None,
            size: 0,
            licence_lines: Vec::new(),
            licence_page: String::new(),
            author: String::new(),
            notes: String::new(),
            tags: Vec::new(),
        }
    }
}

/// What reading one page gave.
#[derive(Debug, Default)]
pub struct Parsed {
    pub candidates: Vec<Candidate>,
    /// More pages of the same site to read.
    pub follow: Vec<String>,
    /// Entries the page lists that are not candidates (paid products, no way to load them).
    pub skipped: u32,
}

/// One source of soundbanks.
pub trait Adapter: Send + Sync {
    /// A short id: `freepats`. Part of every candidate's id.
    fn id(&self) -> &'static str;
    fn name(&self) -> &'static str;
    /// The source's front page, shown with its candidates.
    fn site(&self) -> &'static str;
    /// What the source offers and how this adapter reads it (one line).
    fn about(&self) -> &'static str;
    /// The pages a run starts from. Prefer an API, feed or index over page crawling.
    fn seeds(&self) -> Vec<String>;
    /// The most pages one run reads from this source.
    fn max_pages(&self) -> usize;
    /// Reads one fetched page (`body`), whose address is `url`.
    fn parse(&self, url: &str, body: &str) -> Result<Parsed, String>;
}

/// The result of one source in one run.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceReport {
    pub source: String,
    pub name: String,
    /// `ok`, `partial` (some pages failed: nothing was removed) or `failed`.
    pub status: String,
    pub pages: u32,
    /// Pages served from the cache (the site was not asked).
    pub from_cache: u32,
    /// Candidates the source listed.
    pub found: u32,
    pub added: u32,
    pub updated: u32,
    pub unchanged: u32,
    /// No longer listed by the source (and not kept): taken out.
    pub removed: u32,
    /// Listed but not a candidate, or already known (the shipped catalog), or dismissed.
    pub skipped: u32,
    pub open: u32,
    pub restricted: u32,
    pub unclear: u32,
    /// Candidates the studio can download (open licence and a direct link).
    pub downloadable: u32,
    pub errors: Vec<String>,
    /// Unix seconds.
    pub at: u64,
}

/// The library entry for a candidate: licence judged, fields cleaned, download offered only for
/// an open licence with a direct, acceptable link and a known format.
pub fn entry_for(source: &str, c: &Candidate, now: u64) -> Entry {
    let page = web_url(&c.page);
    let page_of_lines = match web_url(&c.licence_page) {
        p if p.is_empty() => page.clone(),
        p => p,
    };
    let mut j = classify(&page_of_lines, &c.licence_lines);
    j.licence.url = web_url(&j.licence.url);
    let name = clip(&c.name, 120);
    let family = match clip(&c.family, 40) {
        f if f.is_empty() => "Other".to_string(),
        f => f,
    };
    let url = c
        .download_url
        .as_deref()
        .filter(|u| check_url(u).is_ok() && Archive::from_name(u).is_some());
    let format = c.format;
    let too_big = format == Format::Sf2 && c.size > MAX_SF2_DOWNLOAD;
    let offered = j.class == LicenceClass::Open && j.licence.redistributable() && !too_big;
    let src = match url {
        Some(u) if offered => {
            let f = format;
            let archive = Archive::from_name(u).unwrap_or_default();
            // A bare WAV folder cannot be told from the page; a single sf2/sfz file is.
            (!(archive == Archive::None && f == Format::WavFolder)).then(|| Source {
                url: u.to_string(),
                sha256: c
                    .sha256
                    .as_deref()
                    .map(str::to_ascii_lowercase)
                    .filter(|h| h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit()))
                    .unwrap_or_default(),
                size: c.size,
                archive,
            })
        }
        _ => None,
    };
    let file = match &src {
        Some(s) if s.archive == Archive::None => s
            .url
            .split(['?', '#'])
            .next()
            .unwrap_or("")
            .rsplit('/')
            .next()
            .unwrap_or("")
            .to_string(),
        _ => String::new(),
    };
    let attribution = if j.licence.needs_attribution() && j.class == LicenceClass::Open {
        let by = if c.author.trim().is_empty() {
            String::new()
        } else {
            format!(" by {}", clip(&c.author, 120))
        };
        let lname = if j.licence.name.is_empty() {
            &j.licence.id
        } else {
            &j.licence.name
        };
        format!("{name}{by}, {lname} ({page}).")
    } else {
        String::new()
    };
    let mut tags: Vec<String> = c.tags.iter().map(|t| clip(t, 30)).collect();
    tags.retain(|t| !t.is_empty());
    tags.truncate(8);
    Entry {
        id: candidate_id(source, &c.key),
        name,
        family,
        format,
        file,
        origin: Origin::Catalog,
        source: src,
        licence: j.licence,
        attribution,
        homepage: page.clone(),
        notes: if too_big {
            clip(
                &format!(
                    "{} Too big to offer as a download: a SoundFont is loaded into memory whole.",
                    c.notes
                ),
                400,
            )
        } else {
            clip(&c.notes, 400)
        },
        tags,
        size_bytes: c.size,
        sha256: String::new(),
        discovery: Some(Discovery {
            source: source.into(),
            page,
            class: j.class,
            evidence: j.evidence,
            download_url: web_url(c.download_url.as_deref().unwrap_or("")),
            found_at: now,
            last_seen: now,
        }),
    }
}

/// `s` if it is an http(s) address without whitespace or control characters, else empty: the
/// links a candidate carries are shown to the user and opened, so nothing else gets through
/// (`javascript:`, `data:`, ...).
pub fn web_url(s: &str) -> String {
    let s = s.trim();
    let lower = s.to_ascii_lowercase();
    let ok = (lower.starts_with("https://") || lower.starts_with("http://"))
        && s.len() <= 500
        && !s.chars().any(|c| c.is_whitespace() || c.is_control());
    if ok {
        s.to_string()
    } else {
        String::new()
    }
}

/// The id a candidate gets: stable for the same bank of the same source.
pub fn candidate_id(source: &str, key: &str) -> String {
    format!("{source}-{}", slug(key))
}

/// Reads one source: its pages (starting from the seeds, at most `max_pages`, only on the
/// seeds' hosts), and the candidates they list. A page that fails is reported and skipped.
pub fn crawl(a: &dyn Adapter, pages: &dyn Pages) -> (Vec<Candidate>, SourceReport) {
    let mut report = SourceReport {
        source: a.id().into(),
        name: a.name().into(),
        ..SourceReport::default()
    };
    let seeds = a.seeds();
    let hosts: HashSet<String> = seeds.iter().filter_map(|s| host_of(s)).collect();
    let mut queue: std::collections::VecDeque<String> = seeds.into();
    let mut seen: HashSet<String> = queue.iter().cloned().collect();
    let mut found: Vec<Candidate> = Vec::new();
    while let Some(url) = queue.pop_front() {
        if report.pages as usize >= a.max_pages() {
            break;
        }
        let page = match pages.get(&url) {
            Ok(p) => p,
            Err(e) => {
                report.errors.push(clip(&e, 300));
                continue;
            }
        };
        report.pages += 1;
        if page.cached {
            report.from_cache += 1;
        }
        match a.parse(&url, &page.body) {
            Ok(p) => {
                report.skipped += p.skipped;
                found.extend(p.candidates);
                for f in p.follow {
                    let f = f.split('#').next().unwrap_or("").to_string();
                    if !f.is_empty()
                        && host_of(&f).is_some_and(|h| hosts.contains(&h))
                        && seen.insert(f.clone())
                    {
                        queue.push_back(f);
                    }
                }
            }
            Err(e) => report
                .errors
                .push(clip(&format!("{url}: could not read the page: {e}"), 300)),
        }
    }
    report.errors.truncate(10);
    // One entry per bank, the latest reading wins.
    let mut by_id: HashMap<String, usize> = HashMap::new();
    let mut unique: Vec<Candidate> = Vec::new();
    for c in found {
        let id = candidate_id(a.id(), &c.key);
        match by_id.get(&id) {
            Some(&i) => unique[i] = c,
            None => {
                by_id.insert(id, unique.len());
                unique.push(c);
            }
        }
    }
    report.found = unique.len() as u32;
    report.status = if report.pages == 0 {
        "failed"
    } else if report.errors.is_empty() {
        "ok"
    } else {
        "partial"
    }
    .into();
    (unique, report)
}

fn host_of(url: &str) -> Option<String> {
    let rest = url.split_once("://")?.1;
    Some(rest.split(['/', '?', '#']).next()?.to_ascii_lowercase())
}

/// Runs discovery for the given adapters against `pages` and merges the candidates into `lib`.
/// A source that fails leaves the library as it was and does not stop the others.
pub fn discover(
    lib: &Library,
    adapters: &[Box<dyn Adapter>],
    pages: &dyn Pages,
    now: u64,
    progress: &dyn Fn(&str, usize, usize),
) -> Vec<SourceReport> {
    let mut reports = Vec::new();
    for (i, a) in adapters.iter().enumerate() {
        progress(a.name(), i, adapters.len());
        let (found, mut report) = crawl(a.as_ref(), pages);
        report.at = now;
        let entries: Vec<Entry> = found.iter().map(|c| entry_for(a.id(), c, now)).collect();
        for e in &entries {
            match e.discovery.as_ref().map(|d| d.class) {
                Some(LicenceClass::Open) => report.open += 1,
                Some(LicenceClass::Restricted) => report.restricted += 1,
                _ => report.unclear += 1,
            }
            if e.source.is_some() {
                report.downloadable += 1;
            }
        }
        if report.status != "failed" {
            // A source that was read completely and listed something is the whole truth about
            // itself: what it no longer lists goes. A partial read removes nothing.
            let prune = report.status == "ok" && !entries.is_empty();
            match lib.merge_discovered(a.id(), entries, prune) {
                Ok(m) => {
                    report.added = m.added;
                    report.updated = m.updated;
                    report.unchanged = m.unchanged;
                    report.removed = m.removed;
                    report.skipped += m.skipped;
                }
                Err(e) => {
                    report.status = "failed".into();
                    report.errors.push(clip(&e, 300));
                }
            }
        }
        reports.push(report);
    }
    progress("", adapters.len(), adapters.len());
    let _ = save_reports(lib, &reports);
    reports
}

const REPORTS_FILE: &str = "discovery.json";

/// The latest report of each source, newest run last in the file.
pub fn last_reports(lib: &Library) -> Vec<SourceReport> {
    std::fs::read_to_string(lib.root().join(REPORTS_FILE))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

fn save_reports(lib: &Library, now: &[SourceReport]) -> std::io::Result<()> {
    let mut all = last_reports(lib);
    all.retain(|r| !now.iter().any(|n| n.source == r.source));
    all.extend(now.iter().cloned());
    std::fs::create_dir_all(lib.root())?;
    let tmp = lib.root().join("discovery.json.tmp");
    std::fs::write(&tmp, serde_json::to_string_pretty(&all).unwrap_or_default())?;
    std::fs::rename(tmp, lib.root().join(REPORTS_FILE))
}

/// Where a discovery run is.
#[derive(Debug, Clone, PartialEq)]
pub enum ScrapeProgress {
    Running {
        /// The source being read.
        source: String,
        done: usize,
        total: usize,
    },
    Done(Vec<SourceReport>),
    Failed(String),
}

/// The discovery run of this process (one at a time), on its own thread.
#[derive(Default)]
pub struct Scrapes {
    state: Mutex<Option<ScrapeProgress>>,
}

static GLOBAL: OnceLock<Arc<Scrapes>> = OnceLock::new();

impl Scrapes {
    pub fn global() -> Arc<Scrapes> {
        GLOBAL.get_or_init(|| Arc::new(Scrapes::default())).clone()
    }

    pub fn new() -> Arc<Scrapes> {
        Arc::new(Scrapes::default())
    }

    pub fn progress(&self) -> Option<ScrapeProgress> {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn set(&self, p: ScrapeProgress) {
        *self.state.lock().unwrap_or_else(|e| e.into_inner()) = Some(p);
    }

    /// Starts a run over `sources` (ids; empty = every source) on a thread. Refused at once for
    /// an unknown source and while another run is going.
    pub fn start(
        self: &Arc<Self>,
        lib: &Library,
        sources: &[String],
        pages: Arc<dyn Pages>,
    ) -> Result<(), String> {
        let adapters = sources::select(sources)?;
        {
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if matches!(*st, Some(ScrapeProgress::Running { .. })) {
                return Err("a discovery run is already going".into());
            }
            *st = Some(ScrapeProgress::Running {
                source: String::new(),
                done: 0,
                total: adapters.len(),
            });
        }
        let me = self.clone();
        let lib = lib.clone();
        std::thread::Builder::new()
            .name("soundbank-discovery".into())
            .spawn(move || {
                let me2 = me.clone();
                let reports = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    discover(
                        &lib,
                        &adapters,
                        pages.as_ref(),
                        now_secs(),
                        &move |s, d, t| {
                            me2.set(ScrapeProgress::Running {
                                source: s.into(),
                                done: d,
                                total: t,
                            })
                        },
                    )
                }));
                me.set(match reports {
                    Ok(r) => ScrapeProgress::Done(r),
                    Err(_) => ScrapeProgress::Failed("discovery stopped unexpectedly".into()),
                });
            })
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Waits (up to `secs`) for the run to end.
    pub fn wait(&self, secs: u64) -> Option<ScrapeProgress> {
        let end = std::time::Instant::now() + std::time::Duration::from_secs(secs);
        loop {
            let p = self.progress();
            if !matches!(p, Some(ScrapeProgress::Running { .. }))
                || std::time::Instant::now() >= end
            {
                return p;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }
}

/// The fetcher a real run uses: the library's page cache, the generic client name. `force` asks
/// the sources again if the cache is older than an hour (otherwise a day).
pub fn polite_for(lib: &Library, force: bool) -> client::Polite {
    let ttl = if force { 3600 } else { 24 * 3600 };
    client::Polite::new(
        lib.root().join("cache"),
        client::Options {
            ttl: std::time::Duration::from_secs(ttl),
            ..client::Options::default()
        },
    )
}
