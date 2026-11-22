//! Discovery against saved copies of the source pages (`fixtures/`): no network.

use super::client::{Page, Pages};
use super::sources;
use super::*;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

fn fixture(name: &str) -> String {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("src/scrape/fixtures")
        .join(name);
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

/// Serves saved pages by address; anything else is a 404. Counts requests.
struct Saved {
    pages: Mutex<HashMap<String, String>>,
    hits: AtomicUsize,
}

impl Saved {
    fn new(pages: &[(&str, String)]) -> Arc<Saved> {
        Arc::new(Saved {
            pages: Mutex::new(
                pages
                    .iter()
                    .map(|(u, b)| (u.to_string(), b.clone()))
                    .collect(),
            ),
            hits: AtomicUsize::new(0),
        })
    }

    fn set(&self, url: &str, body: String) {
        self.pages.lock().unwrap().insert(url.into(), body);
    }

    fn remove(&self, url: &str) {
        self.pages.lock().unwrap().remove(url);
    }
}

impl Pages for Saved {
    fn get(&self, url: &str) -> Result<Page, String> {
        self.hits.fetch_add(1, Ordering::SeqCst);
        self.pages
            .lock()
            .unwrap()
            .get(url)
            .map(|b| Page {
                body: b.clone(),
                cached: false,
            })
            .ok_or_else(|| format!("{url}: the server answered 404"))
    }
}

const FP: &str = "https://freepats.zenvoid.org";
const SFZ: &str = "https://sfzinstruments.github.io";
const MA: &str = "https://musical-artifacts.com/artifacts.json";

fn adapter(id: &str) -> Box<dyn Adapter> {
    sources::select(&[id.to_string()]).unwrap().remove(0)
}

fn entries(a: &dyn Adapter, url: &str, body: &str) -> (Parsed, Vec<Entry>) {
    let p = a.parse(url, body).unwrap();
    let es = p
        .candidates
        .iter()
        .map(|c| entry_for(a.id(), c, 1000))
        .collect();
    (p, es)
}

fn find<'a>(es: &'a [Entry], needle: &str) -> &'a Entry {
    es.iter()
        .find(|e| e.name.contains(needle))
        .unwrap_or_else(|| {
            panic!(
                "no candidate `{needle}` in {:?}",
                es.iter().map(|e| &e.name).collect::<Vec<_>>()
            )
        })
}

fn class(e: &Entry) -> LicenceClass {
    e.discovery.as_ref().unwrap().class
}

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("sb-scrape-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn freepats_front_page_lists_the_instrument_pages() {
    let a = adapter("freepats");
    let p = a
        .parse(&format!("{FP}/index.html"), &fixture("freepats-index.html"))
        .unwrap();
    assert!(p.candidates.is_empty());
    assert!(p.follow.len() > 20, "{} pages", p.follow.len());
    assert!(p
        .follow
        .contains(&format!("{FP}/ChromaticPercussion/xylophone.html")));
    assert!(p.follow.iter().all(|u| u.starts_with(&format!("{FP}/"))));
}

#[test]
fn freepats_banks_come_with_licence_evidence_and_direct_links() {
    let a = adapter("freepats");
    let url = format!("{FP}/ChromaticPercussion/xylophone.html");
    let (_, es) = entries(a.as_ref(), &url, &fixture("freepats-xylophone.html"));
    assert_eq!(es.len(), 3, "SFZ+FLAC, SFZ+WAV and SF2");
    let sfz = find(&es, "SFZ FLAC");
    assert_eq!(sfz.format, Format::Sfz);
    assert_eq!(sfz.family, "Chromatic Percussion");
    assert_eq!(sfz.licence.id, "CC0-1.0");
    assert_eq!(class(sfz), LicenceClass::Open);
    let src = sfz
        .source
        .as_ref()
        .expect("an open licence and a direct archive");
    assert_eq!(
        src.url,
        format!(
            "{FP}/ChromaticPercussion/Xylophone1/Xylophone-MediumMallets-SFZ+FLAC-20200706.tar.gz"
        )
    );
    assert_eq!(src.archive, Archive::TarGz);
    assert!((2_400_000..2_500_000).contains(&src.size), "{}", src.size);
    let d = sfz.discovery.as_ref().unwrap();
    assert_eq!(d.page, url);
    assert_eq!(d.evidence.page, url);
    assert!(
        d.evidence.line.contains("Published under the terms"),
        "{}",
        d.evidence.line
    );
    assert!(d
        .evidence
        .line
        .contains("creativecommons.org/publicdomain/zero"));
    assert_eq!(find(&es, "SF2").format, Format::Sf2);
    assert!(es
        .iter()
        .all(|e| e.origin == Origin::Catalog && e.homepage == url));
}

#[test]
fn freepats_banks_in_formats_the_studio_cannot_unpack_are_links_only() {
    let a = adapter("freepats");
    let url = format!("{FP}/Piano/acoustic-grand-piano.html");
    let (_, es) = entries(
        a.as_ref(),
        &url,
        &fixture("freepats-acoustic-grand-piano.html"),
    );
    let upright = find(
        &es,
        "Upright Piano KW (Best quality. Stereo. 2 velocity layers), SF2",
    );
    // Open, but a .7z: the studio does not unpack it, so no download is offered.
    assert_eq!(class(upright), LicenceClass::Open);
    assert!(upright.source.is_none());
    assert!(upright
        .discovery
        .as_ref()
        .unwrap()
        .download_url
        .ends_with(".7z"));
    let v = Library::open(&tmp("7z")).view(upright.clone());
    assert!(!v.downloadable);
    // One page, several banks: each with its own heading.
    assert!(es.iter().any(|e| e.name.starts_with("Upright Piano KW")));
}

#[test]
fn a_page_that_changes_its_licence_is_judged_again() {
    let a = adapter("freepats");
    let url = format!("{FP}/ChromaticPercussion/xylophone.html");
    let body = fixture("freepats-xylophone.html").replace(
        "Published under the terms of the <a href=\"http://creativecommons.org/publicdomain/zero/1.0/\">Creative Commons CC0 1.0</a> public domain dedication.",
        "Free to use, but for non-commercial use only.",
    );
    let (_, es) = entries(a.as_ref(), &url, &body);
    assert!(es
        .iter()
        .all(|e| class(e) == LicenceClass::Restricted && e.source.is_none()));
    assert!(es.iter().all(|e| !e.licence.redistributable()));
    // The page now says CC-BY: attribution is needed, and the credit is written.
    let body = fixture("freepats-xylophone.html").replace(
        "Published under the terms of the <a href=\"http://creativecommons.org/publicdomain/zero/1.0/\">Creative Commons CC0 1.0</a> public domain dedication.",
        "Published under the terms of the <a href=\"https://creativecommons.org/licenses/by/4.0/\">Creative Commons Attribution 4.0</a> license.",
    );
    let (_, es) = entries(a.as_ref(), &url, &body);
    let e = find(&es, "SF2");
    assert_eq!(
        (e.licence.id.as_str(), class(e)),
        ("CC-BY-4.0", LicenceClass::Open)
    );
    assert!(
        e.attribution.contains("FreePats") && e.attribution.contains("Attribution"),
        "{}",
        e.attribution
    );
    assert!(e.source.is_some());
}

#[test]
fn sfz_instruments_rows_are_classified_and_paid_ones_left_out() {
    let a = adapter("sfz-instruments");
    let p = a
        .parse(&format!("{SFZ}/"), &fixture("sfz-instruments-index.html"))
        .unwrap();
    assert_eq!(p.follow.len(), 16);
    assert!(p.follow.contains(&format!("{SFZ}/pianos/")));
    let url = format!("{SFZ}/pianos/");
    let (p, es) = entries(a.as_ref(), &url, &fixture("sfz-instruments-pianos.html"));
    assert!(p.skipped >= 8, "paid products are skipped: {}", p.skipped);
    assert!(!es.iter().any(|e| e.name == "CFX Concert Grand"));
    let h = find(&es, "Headroom Piano");
    assert_eq!(
        (h.licence.id.as_str(), class(h)),
        ("CC-BY-4.0", LicenceClass::Open)
    );
    assert_eq!(h.family, "Pianos");
    assert_eq!(h.homepage, format!("{SFZ}/pianos/headroom_piano"));
    assert_eq!(h.size_bytes, 156_200_000);
    assert_eq!(
        h.discovery.as_ref().unwrap().evidence.line,
        "License: CC-BY-4.0"
    );
    assert_eq!(h.discovery.as_ref().unwrap().evidence.page, url);
    assert!(
        h.source.is_none(),
        "the catalogue links pages, not files: get it from the source"
    );
    assert_eq!(find(&es, "Salamander Grand").licence.id, "CC-BY-3.0");
    assert_eq!(find(&es, "Scarypiano").licence.id, "CC0-1.0");
    assert_eq!(find(&es, "Splendid").licence.id, "Public-Domain");
    // Non-commercial licences, however they are worded, are restricted.
    assert_eq!(class(find(&es, "jRhodes3c")), LicenceClass::Restricted);
    assert_eq!(class(find(&es, "jRhodes3d")), LicenceClass::Restricted);
    // Custom or empty terms are unclear, with no line to show.
    assert_eq!(class(find(&es, "Maestro")), LicenceClass::Unclear);
    let church = find(&es, "Church Steinway");
    assert_eq!(class(church), LicenceClass::Unclear);
    assert_eq!(church.discovery.as_ref().unwrap().evidence.line, "");
    assert!(es
        .iter()
        .all(|e| !e.licence.redistributable() || class(e) == LicenceClass::Open));
}

#[test]
fn musical_artifacts_api_gives_licences_as_links() {
    let a = adapter("musical-artifacts");
    let url = format!("{MA}?formats=sf2&page=1");
    let (_, es) = entries(a.as_ref(), &url, &fixture("musical-artifacts-sf2.json"));
    assert_eq!(es.len(), 5);
    let hip = find(&es, "Danger Hiptop");
    assert_eq!(
        (hip.licence.id.as_str(), class(hip)),
        ("Public-Domain", LicenceClass::Open)
    );
    // The file host challenges automated clients: a link to the page, not a download.
    assert!(hip.source.is_none() && hip.file.is_empty());
    assert_eq!(hip.format, Format::Sf2);
    assert!(!Library::open(&tmp("ma")).view(hip.clone()).downloadable);
    assert_eq!(
        hip.homepage,
        "https://musical-artifacts.com/artifacts/10457"
    );
    let d = hip.discovery.as_ref().unwrap();
    assert_eq!(d.evidence.page, url);
    assert!(
        d.evidence.line.contains("\"public\""),
        "{}",
        d.evidence.line
    );
    let nc = find(&es, "MK8D");
    assert_eq!(
        (class(nc), nc.licence.id.as_str()),
        (LicenceClass::Restricted, "CC-BY-NC")
    );
    assert!(nc.source.is_none());

    assert_eq!(class(find(&es, "Brass")), LicenceClass::Restricted);
    assert_eq!(class(find(&es, "Sonic Adventure")), LicenceClass::Unclear);
    assert_eq!(find(&es, "Screenshot").licence.id, "WTFPL");

    let (_, es) = entries(
        a.as_ref(),
        &format!("{MA}?formats=sfz&page=1"),
        &fixture("musical-artifacts-sfz.json"),
    );
    let cc = es
        .iter()
        .find(|e| e.discovery.as_ref().unwrap().page.ends_with("/8766"))
        .unwrap();
    assert_eq!(cc.licence.id, "CC-BY-3.0");
    assert!(
        cc.attribution.contains("Creative Commons Attribution"),
        "{}",
        cc.attribution
    );
    assert!(cc.source.is_none());
    let no_file = es
        .iter()
        .find(|e| e.discovery.as_ref().unwrap().page.ends_with("/8622"))
        .unwrap();
    assert!(no_file.source.is_none() && class(no_file) == LicenceClass::Open);
    let by = es
        .iter()
        .find(|e| e.discovery.as_ref().unwrap().page.ends_with("/8368"))
        .unwrap();
    assert_eq!(by.licence.id, "CC-BY");
    assert!(by.licence.redistributable());
    assert!(es
        .iter()
        .any(|e| class(e) == LicenceClass::Restricted && e.licence.id == "GPL"));
    assert!(es
        .iter()
        .any(|e| class(e) == LicenceClass::Restricted && e.licence.id == "CC-BY-ND"));
}

#[test]
fn musical_artifacts_reads_the_next_page_only_when_this_one_was_full() {
    let a = adapter("musical-artifacts");
    let full: Vec<serde_json::Value> = (0..20)
        .map(|i| serde_json::json!({"id": i + 1, "name": format!("B{i}"), "license": "public", "formats": ["sf2"]}))
        .collect();
    let body = serde_json::to_string(&full).unwrap();
    let p = a.parse(&format!("{MA}?formats=sf2&page=1"), &body).unwrap();
    assert_eq!(p.follow, vec![format!("{MA}?formats=sf2&page=2")]);
    assert!(a
        .parse(&format!("{MA}?formats=sf2&page=3"), &body)
        .unwrap()
        .follow
        .is_empty());
    assert!(a
        .parse(&format!("{MA}?formats=sf2&page=1"), "[]")
        .unwrap()
        .follow
        .is_empty());
    assert!(a
        .parse(&format!("{MA}?formats=sf2&page=1"), "<html>")
        .is_err());
}

#[test]
fn adapters_survive_pages_that_are_not_what_they_expect() {
    for a in sources::all() {
        for body in [
            "",
            "<html></html>",
            "{}",
            "[1,2,3]",
            "<table><tr><td>x</td></tr></table>",
            "\u{0}\u{1}",
        ] {
            if let Ok(p) = a.parse(&a.seeds()[0], body) {
                assert!(p.candidates.is_empty(), "{}: {body:?}", a.id());
            }
        }
    }
}

fn saved_all() -> Arc<Saved> {
    Saved::new(&[
        (&format!("{FP}/index.html"), fixture("freepats-index.html")),
        (
            &format!("{FP}/ChromaticPercussion/xylophone.html"),
            fixture("freepats-xylophone.html"),
        ),
        (
            &format!("{FP}/Organ/pipe-organ.html"),
            fixture("freepats-pipe-organ.html"),
        ),
        (&format!("{SFZ}/"), fixture("sfz-instruments-index.html")),
        (
            &format!("{SFZ}/pianos/"),
            fixture("sfz-instruments-pianos.html"),
        ),
        (
            &format!("{MA}?formats=sf2&page=1"),
            fixture("musical-artifacts-sf2.json"),
        ),
        (
            &format!("{MA}?formats=sfz&page=1"),
            fixture("musical-artifacts-sfz.json"),
        ),
    ])
}

fn run(lib: &Library, pages: &Saved, ids: &[&str]) -> Vec<SourceReport> {
    let ids: Vec<String> = ids.iter().map(|s| s.to_string()).collect();
    discover(
        lib,
        &sources::select(&ids).unwrap(),
        pages,
        5000,
        &|_, _, _| {},
    )
}

#[test]
fn a_run_adds_candidates_and_a_second_run_adds_none() {
    let dir = tmp("rerun");
    let lib = Library::open(&dir);
    let pages = saved_all();
    let r1 = run(&lib, &pages, &[]);
    assert_eq!(r1.len(), 3);
    for r in &r1 {
        assert!(r.found > 0, "{}: {:?}", r.source, r.errors);
        assert!(r.added > 0);
    }
    // The shipped catalog already has FreePats' xylophone SFZ: not offered twice.
    let fp = &r1[0];
    assert!(fp.skipped >= 1, "{fp:?}");
    let all = lib.entries();
    let n = all.len();
    let ids: std::collections::HashSet<_> = all.iter().map(|e| e.id.clone()).collect();
    assert_eq!(ids.len(), n, "no duplicate ids");
    assert!(all
        .iter()
        .all(|e| valid_id(&e.id) && e.discovery.is_some() && e.origin == Origin::Catalog));
    assert!(!all
        .iter()
        .any(|e| e.id == "freepats-xylophone-mediummallets-sfz-flac"));

    let r2 = run(&lib, &pages, &[]);
    for (a, b) in r1.iter().zip(&r2) {
        assert_eq!((b.added, b.updated, b.removed), (0, 0, 0), "{}", b.source);
        assert_eq!(b.unchanged, a.added, "{}", b.source);
        assert_eq!(a.found, b.found);
    }
    assert_eq!(lib.entries().len(), n);
    // Nothing was downloaded: no bank on disk, every entry a candidate.
    assert!(!lib.banks_dir().exists());
    let views = lib.search("", None, None, None, Some(true));
    assert_eq!(views.len(), n);
    assert!(views.iter().all(|v| v.state == State::Available));
    assert!(lib
        .search("", None, None, None, Some(false))
        .iter()
        .all(|v| v.entry.discovery.is_none()));
    // The report is kept for the browsers.
    assert_eq!(last_reports(&lib).len(), 3);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn only_open_candidates_with_a_link_can_be_downloaded() {
    let dir = tmp("dl");
    let lib = Library::open(&dir);
    run(&lib, &saved_all(), &[]);
    let views = lib.search("", None, None, None, Some(true));
    let mut offered = 0;
    for v in &views {
        let d = v.entry.discovery.as_ref().unwrap();
        let can = crate::download::check(&lib, &v.entry.id).is_ok();
        assert_eq!(can, v.downloadable, "{}", v.entry.id);
        if v.downloadable {
            offered += 1;
            assert_eq!(d.class, LicenceClass::Open);
            assert!(v.entry.licence.redistributable());
        }
        if d.class != LicenceClass::Open {
            assert!(
                !can,
                "{} ({:?}) must not be downloadable",
                v.entry.id, d.class
            );
            assert!(v.entry.source.is_none());
        }
    }
    assert!(offered >= 2, "{offered}");
    assert!(views.iter().any(
        |v| !v.downloadable && v.entry.discovery.as_ref().unwrap().class == LicenceClass::Open
    ));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_changed_page_updates_the_candidate_and_keeps_when_it_was_found() {
    let dir = tmp("changed");
    let lib = Library::open(&dir);
    let pages = saved_all();
    run(&lib, &pages, &["freepats"]);
    let id = "freepats-xylophone-mediummallets-sfz";
    let before = lib.get(id).unwrap();
    assert_eq!(before.discovery.as_ref().unwrap().found_at, 5000);
    assert!(before.source.is_some());
    pages.set(
        &format!("{FP}/ChromaticPercussion/xylophone.html"),
        fixture("freepats-xylophone.html").replace(
            "Published under the terms of",
            "Not for redistribution; published under the terms of",
        ),
    );
    let r = discover(
        &lib,
        &sources::select(&["freepats".into()]).unwrap(),
        pages.as_ref(),
        9000,
        &|_, _, _| {},
    );
    assert!(r[0].updated >= 1, "{:?}", r[0]);
    let after = lib.get(id).unwrap();
    let d = after.discovery.as_ref().unwrap();
    assert_eq!(
        (d.found_at, d.last_seen, d.class),
        (5000, 9000, LicenceClass::Restricted)
    );
    assert!(after.source.is_none(), "now a link only");
    assert!(crate::download::check(&lib, id).is_err());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_source_that_fails_leaves_the_library_and_the_other_sources_alone() {
    let dir = tmp("down");
    let lib = Library::open(&dir);
    let pages = saved_all();
    run(&lib, &pages, &[]);
    let before = lib.entries();
    // Musical Artifacts disappears; FreePats loses one page; SFZ Instruments answers garbage.
    pages.remove(&format!("{MA}?formats=sf2&page=1"));
    pages.remove(&format!("{MA}?formats=sfz&page=1"));
    pages.set(&format!("{SFZ}/"), "<html>moved</html>".into());
    let r = run(&lib, &pages, &[]);
    let by = |s: &str| r.iter().find(|x| x.source == s).unwrap();
    assert_eq!(by("musical-artifacts").status, "failed");
    assert!(by("musical-artifacts").errors[0].contains("404"));
    assert_eq!(by("sfz-instruments").status, "ok");
    assert_eq!(by("sfz-instruments").found, 0);
    assert_eq!(
        by("sfz-instruments").removed,
        0,
        "an empty reading removes nothing"
    );
    // FreePats still lists its other pages (404 here): partial, so nothing is removed either.
    assert_eq!(by("freepats").status, "partial");
    assert_eq!(by("freepats").removed, 0);
    assert_eq!(lib.entries().len(), before.len());
    assert!(!by("freepats").errors.is_empty());
    let _ = std::fs::remove_dir_all(dir);
}

/// A source whose listing the test controls.
struct Listing(Mutex<Vec<(String, &'static str)>>);

impl Adapter for Arc<Listing> {
    fn id(&self) -> &'static str {
        "test"
    }
    fn name(&self) -> &'static str {
        "Test"
    }
    fn site(&self) -> &'static str {
        "https://t.example/"
    }
    fn about(&self) -> &'static str {
        "test"
    }
    fn seeds(&self) -> Vec<String> {
        vec!["https://t.example/list".into()]
    }
    fn max_pages(&self) -> usize {
        1
    }
    fn parse(&self, _url: &str, _body: &str) -> Result<Parsed, String> {
        let mut p = Parsed::default();
        for (name, lic) in self.0.lock().unwrap().iter() {
            let mut c = Candidate::new(
                name,
                name,
                &format!("https://t.example/{name}"),
                Format::Sfz,
            );
            c.licence_lines = vec![lic.to_string()];
            c.download_url = Some(format!("https://t.example/{name}.sf2"));
            c.format = Format::Sf2;
            p.candidates.push(c);
        }
        Ok(p)
    }
}

fn run_test(lib: &Library, l: &Arc<Listing>) -> SourceReport {
    let pages = Saved::new(&[("https://t.example/list", "x".into())]);
    let adapters: Vec<Box<dyn Adapter>> = vec![Box::new(l.clone())];
    discover(lib, &adapters, pages.as_ref(), 1, &|_, _, _| {}).remove(0)
}

#[test]
fn what_a_site_stops_listing_goes_unless_the_user_kept_it_or_it_was_removed() {
    let dir = tmp("prune");
    let lib = Library::open(&dir);
    let l = Arc::new(Listing(Mutex::new(vec![
        ("a".into(), "CC0"),
        ("b".into(), "CC-BY-4.0"),
        ("c".into(), "CC0"),
    ])));
    let r = run_test(&lib, &l);
    assert_eq!((r.added, r.open, r.downloadable), (3, 3, 3));
    // The user keeps `b` (it is downloaded) and removes `c`.
    let mut b = lib.get("test-b").unwrap();
    b.origin = Origin::Downloaded;
    lib.put(b).unwrap();
    assert!(lib.remove("test-c").unwrap());
    // The site drops `a` and `b`, and lists `c` again.
    *l.0.lock().unwrap() = vec![("c".into(), "CC0"), ("d".into(), "CC0")];
    let r = run_test(&lib, &l);
    assert_eq!((r.added, r.removed, r.skipped), (1, 1, 1), "{r:?}");
    let ids: Vec<_> = lib.entries().into_iter().map(|e| e.id).collect();
    assert_eq!(
        ids,
        ["test-b", "test-d"],
        "a is gone, b was kept, c stays removed"
    );
    assert_eq!(lib.get("test-b").unwrap().origin, Origin::Downloaded);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn hostile_page_text_is_cleaned_before_it_reaches_the_library() {
    let dir = tmp("hostile");
    let lib = Library::open(&dir);
    let l = Arc::new(Listing(Mutex::new(vec![(
        "../../etc/passwd\u{7}".into(),
        "CC0",
    )])));
    run_test(&lib, &l);
    let e = &lib.entries()[0];
    assert!(valid_id(&e.id), "{}", e.id);
    assert!(!e.name.chars().any(char::is_control));
    // A link that is not https, or points at a private address, is never offered.
    let mut c = Candidate::new("x", "X", "https://t.example/x", Format::Sf2);
    c.licence_lines = vec!["CC0".into()];
    for bad in [
        "http://t.example/x.sf2",
        "https://10.0.0.1/x.sf2",
        "file:///etc/x.sf2",
        "https://t.example/x.exe",
    ] {
        c.download_url = Some(bad.into());
        assert!(entry_for("t", &c, 1).source.is_none(), "{bad}");
    }
    c.download_url = Some("https://t.example/x.sf2".into());
    assert!(entry_for("t", &c, 1).source.is_some());
    // A SoundFont is decoded whole into memory: a big one is a link to its source, not a download.
    c.size = MAX_SF2_DOWNLOAD + 1;
    let e = entry_for("t", &c, 1);
    assert!(
        e.source.is_none() && e.notes.contains("Too big"),
        "{}",
        e.notes
    );
    assert_eq!(e.discovery.as_ref().unwrap().class, LicenceClass::Open);
    c.size = MAX_SF2_DOWNLOAD;
    assert!(entry_for("t", &c, 1).source.is_some());
    c.size = 0;
    // Links that are shown to the user and opened are web links or nothing.
    c.page = "javascript://x%0aalert(1)".into();
    c.licence_page = "data:text/html,x".into();
    let e = entry_for("t", &c, 1);
    let d = e.discovery.unwrap();
    assert_eq!(
        (
            e.homepage.as_str(),
            d.page.as_str(),
            d.evidence.page.as_str()
        ),
        ("", "", "")
    );
    assert_eq!(
        web_url("https://a.example/p?q=1"),
        "https://a.example/p?q=1"
    );
    assert_eq!(web_url("https://a.example/ p"), "");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_run_on_its_own_thread_reports_when_done_and_refuses_a_second_at_once() {
    let dir = tmp("thread");
    let lib = Library::open(&dir);
    let scrapes = Scrapes::new();
    assert!(scrapes.start(&lib, &["nope".into()], saved_all()).is_err());
    assert!(scrapes.progress().is_none());
    scrapes
        .start(&lib, &["musical-artifacts".into()], saved_all())
        .unwrap();
    match scrapes.wait(20) {
        Some(ScrapeProgress::Done(r)) => {
            assert_eq!(r.len(), 1);
            assert!(r[0].added > 0, "{:?}", r[0]);
        }
        other => panic!("{other:?}"),
    }
    assert!(lib.entries().iter().all(|e| e
        .discovery
        .as_ref()
        .is_some_and(|d| d.source == "musical-artifacts")));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_candidate_never_takes_the_id_of_a_catalog_entry() {
    let dir = tmp("catalog-id");
    let lib = Library::open(&dir);
    let kalimba = crate::catalog::entries()
        .into_iter()
        .find(|e| e.id == "freepats-kalimba-sf2")
        .expect("the shipped kalimba");
    // A newer dated file of the same bank gets the catalog's id (the date is not part of the key).
    let mut c = Candidate::new(
        "Kalimba-SF2",
        "Kalimba",
        "https://freepats.zenvoid.org/x.html",
        Format::Sf2,
    );
    c.licence_lines = vec!["CC0".into()];
    c.download_url =
        Some("https://freepats.zenvoid.org/Kalimba/Kalimba-SF2-20250101.tar.xz".into());
    let e = entry_for("freepats", &c, 1);
    assert_eq!(e.id, kalimba.id);
    let m = lib.merge_discovered("freepats", vec![e], false).unwrap();
    assert_eq!((m.added, m.skipped), (0, 1));
    let got = lib.get(&kalimba.id).unwrap();
    assert_eq!(
        got.source, kalimba.source,
        "the pinned entry is still the catalog's"
    );
    assert!(got.discovery.is_none());
    let _ = std::fs::remove_dir_all(dir);
}
