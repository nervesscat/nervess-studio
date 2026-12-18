use super::*;
use crate::download::{check, check_url, download};
use std::io::{Cursor, Read, Write};
use std::path::PathBuf;
use std::sync::Arc;
use studio_device::Instrument as _;
use studio_synths::sf2::tests_support::tiny_sf2;

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("sb-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Serves fixed bytes for any URL, as a download would.
struct Fake {
    body: Vec<u8>,
    declared: Option<u64>,
}

impl Fetch for Fake {
    fn open(&self, _url: &str) -> Result<(Box<dyn Read + Send>, Option<u64>), String> {
        Ok((Box::new(Cursor::new(self.body.clone())), self.declared))
    }
}

fn zip_of(files: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let o = zip::write::SimpleFileOptions::default();
    for (n, d) in files {
        z.start_file(*n, o).unwrap();
        z.write_all(d).unwrap();
    }
    z.finish().unwrap().into_inner()
}

fn sha(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    library::hex(&Sha256::digest(bytes))
}

fn cc0() -> Licence {
    Licence {
        id: "CC0-1.0".into(),
        name: "CC0".into(),
        url: "https://creativecommons.org/publicdomain/zero/1.0/".into(),
    }
}

fn remote(lib: &Library, name: &str, licence: Licence) -> Entry {
    lib.add_remote(
        "https://example.org/banks/tiny.zip",
        name,
        Format::Sf2,
        "",
        licence,
        "Tiny by Test",
        Some("Mallets"),
    )
    .unwrap()
}

#[test]
fn importing_a_soundfont_copies_it_once_and_names_entries() {
    let d = tmp("import-sf2");
    let lib = Library::open(&d);
    let sources = d.join("sources");
    std::fs::create_dir_all(&sources).unwrap();
    let bytes = studio_synths::sf2::tests_support::multi_preset_sf2();
    let src = sources.join("Pokemon_DPP.sf2");
    std::fs::write(&src, &bytes).unwrap();

    let first = lib.import_sf2(&src).unwrap();
    assert!(!first.reused);
    let e = &first.entry;
    assert_eq!(
        (e.id.as_str(), e.name.as_str(), e.file.as_str()),
        ("pokemon-dpp", "Pokemon DPP", "Pokemon_DPP.sf2")
    );
    assert_eq!(e.format, Format::Sf2);
    assert_eq!(e.origin, Origin::Downloaded);
    assert!(e.source.is_none());
    assert_eq!(e.licence.id, "unknown");
    assert_eq!(e.sha256, sha(&bytes));
    assert_eq!(e.size_bytes, bytes.len() as u64);
    let copy = d
        .join("soundbanks")
        .join("banks")
        .join("pokemon-dpp")
        .join("Pokemon_DPP.sf2");
    assert_eq!(lib.main_path(e).unwrap(), copy);
    assert_eq!(std::fs::read(&copy).unwrap(), bytes);
    assert_eq!(
        std::fs::read(&src).unwrap(),
        bytes,
        "the original is untouched"
    );
    let view = lib.view(e.clone());
    assert_eq!((view.state, view.downloadable), (State::Downloaded, false));

    // The same content at another path and under another filename reuses the entry and copy.
    let again = sources.join("Other_Name.sf2");
    std::fs::write(&again, &bytes).unwrap();
    let reused = lib.import_sf2(&again).unwrap();
    assert!(reused.reused);
    assert_eq!(reused.entry.id, "pokemon-dpp");
    assert_eq!(reused.entry.sha256, e.sha256);
    assert_eq!(lib.entries().len(), 1);
    assert_eq!(
        std::fs::read_dir(d.join("soundbanks").join("banks"))
            .unwrap()
            .flatten()
            .count(),
        1
    );

    // A different file with the same name gets its own entry, folder and hash.
    let mut different = bytes.clone();
    different[200] ^= 0x01;
    let other_dir = d.join("sources2");
    std::fs::create_dir_all(&other_dir).unwrap();
    let other = other_dir.join("Pokemon_DPP.sf2");
    std::fs::write(&other, &different).unwrap();
    let second = lib.import_sf2(&other).unwrap();
    assert!(!second.reused);
    assert_eq!(
        (second.entry.id.as_str(), second.entry.name.as_str()),
        ("pokemon-dpp-2", "Pokemon DPP 2")
    );
    assert_ne!(second.entry.sha256, e.sha256);
    assert_eq!(lib.entries().len(), 2);
    assert!(lib.path_of("pokemon-dpp", "").is_some());
    assert!(lib.path_of("pokemon-dpp-2", "").is_some());
    assert_eq!(
        std::fs::read(lib.main_path(&second.entry).unwrap()).unwrap(),
        different
    );

    // A file that is not a SoundFont leaves neither an entry nor a folder behind.
    let bad = sources.join("bad.sf2");
    std::fs::write(&bad, b"not a soundfont").unwrap();
    let err = lib.import_sf2(&bad).unwrap_err();
    assert!(err.contains("bad.sf2"), "{err}");
    assert_eq!(lib.entries().len(), 2);
    assert_eq!(
        std::fs::read_dir(d.join("soundbanks").join("banks"))
            .unwrap()
            .flatten()
            .count(),
        2
    );

    // Removing the entry deletes its copy.
    assert!(lib.remove("pokemon-dpp").unwrap());
    assert!(!copy.exists());
    assert!(lib.path_of("pokemon-dpp", "").is_none());
    assert!(lib.path_of("pokemon-dpp-2", "").is_some());
}

#[test]
fn a_file_name_with_a_backslash_is_refused_before_writing() {
    let d = tmp("import-backslash");
    let lib = Library::open(&d);
    let sources = d.join("sources");
    std::fs::create_dir_all(&sources).unwrap();
    let src = sources.join("Foo\\Bar.sf2");
    std::fs::write(&src, tiny_sf2()).unwrap();
    for _ in 0..2 {
        let err = lib.import_sf2(&src).unwrap_err();
        assert!(err.contains("Foo\\Bar.sf2"), "{err}");
        assert!(err.contains("backslash"), "{err}");
        assert!(lib.entries().is_empty(), "{:?}", lib.entries());
        assert!(!d.join("soundbanks").join("banks").exists());
    }
    // The original file is left untouched.
    assert!(src.is_file());
}

#[test]
fn an_import_does_not_reuse_a_linked_file() {
    // A linked entry points at the user's file; only a library copy keeps playing when that
    // file is deleted, so the same content gets its own copy.
    let d = tmp("import-link");
    let lib = Library::open(&d);
    let src = d.join("x.sf2");
    std::fs::write(&src, tiny_sf2()).unwrap();
    let linked = lib.add_link(&src, LinkRequest::default()).unwrap();
    assert!(matches!(linked.origin, Origin::Linked { .. }));
    let imported = lib.import_sf2(&src).unwrap();
    assert!(!imported.reused);
    assert_eq!(imported.entry.origin, Origin::Downloaded);
    assert_ne!(imported.entry.id, linked.id);
    let copy = lib.main_path(&imported.entry).unwrap();
    assert!(copy.starts_with(lib.banks_dir()));
    assert_eq!(std::fs::read(&copy).unwrap(), tiny_sf2());
    std::fs::remove_file(&src).unwrap();
    assert!(lib.path_of(&imported.entry.id, "").is_some());
}

#[test]
fn readable_names_come_from_file_stems() {
    assert_eq!(readable_name("Pokemon_DPP.sf2"), "Pokemon DPP");
    assert_eq!(readable_name("My-Bank__v2 .sf2"), "My Bank v2");
    assert_eq!(readable_name("_.sf2"), "SoundFont");
}

#[test]
fn a_very_long_bank_name_is_shortened_to_fit_its_link() {
    let d = tmp("import-long-name");
    let lib = Library::open(&d);
    let sources = d.join("sources");
    std::fs::create_dir_all(&sources).unwrap();

    // A readable stem longer than the 200-byte link name limit still imports and links.
    let mut bytes = tiny_sf2();
    let long = format!("{}.sf2", "a".repeat(220));
    let src = sources.join(&long);
    std::fs::write(&src, &bytes).unwrap();
    let imported = lib.import_sf2(&src).unwrap();
    let link = link_for(&imported.entry);
    assert!(link.name.len() <= 200, "{} bytes", link.name.len());
    assert!(!link.name.is_empty());
    assert!(studio_core::apply(
        &mut studio_core::Project::default(),
        &studio_core::Command::LinkSoundbank { link }
    )
    .is_ok());

    // A multibyte stem that crosses the limit is shortened on a character boundary.
    bytes[200] ^= 0x01;
    let wide = format!("{}.sf2", "é".repeat(120)); // 240 UTF-8 bytes before ".sf2"
    let src2 = sources.join(&wide);
    std::fs::write(&src2, &bytes).unwrap();
    let imported2 = lib.import_sf2(&src2).unwrap();
    assert!(
        imported2.entry.name.len() <= 190,
        "{} bytes",
        imported2.entry.name.len()
    );
    assert!(imported2
        .entry
        .name
        .is_char_boundary(imported2.entry.name.len()));
    assert!(imported2.entry.name.chars().all(|c| c == 'é'));
    let link2 = link_for(&imported2.entry);
    assert!(link2.name.len() <= 200, "{} bytes", link2.name.len());
    assert!(studio_core::apply(
        &mut studio_core::Project::default(),
        &studio_core::Command::LinkSoundbank { link: link2 }
    )
    .is_ok());
}

#[test]
fn linking_a_file_records_it_without_copying() {
    let d = tmp("link");
    let lib = Library::open(&d);
    let sf2 = d.join("my bank.sf2");
    std::fs::write(&sf2, tiny_sf2()).unwrap();
    let e = lib.add_link(&sf2, LinkRequest::default()).unwrap();
    assert_eq!((e.id.as_str(), e.name.as_str()), ("my-bank", "my bank"));
    assert_eq!(e.format, Format::Sf2);
    assert_eq!(e.licence.id, "unknown");
    assert!(!e.licence.redistributable());
    assert_eq!(lib.path_of("my-bank", "").unwrap(), sf2);
    assert!(!lib.banks_dir().exists(), "linking copies nothing");
    let v = lib
        .list()
        .into_iter()
        .find(|v| v.entry.id == "my-bank")
        .unwrap();
    assert_eq!(v.state, State::Linked);
    assert!(!v.downloadable);
    // A second bank of the same name gets its own id.
    let e2 = lib
        .add_link(
            &sf2,
            LinkRequest {
                name: Some("my bank".into()),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(e2.id, "my-bank-2");
    // The library file survives a reopen; removing a link leaves the file alone.
    let again = Library::open(&d);
    assert_eq!(again.entries().len(), 2);
    assert!(again.remove("my-bank").unwrap());
    assert!(sf2.exists());
    assert!(!again.remove("my-bank").unwrap());
    // Its presets read through the library.
    assert_eq!(again.programs("my-bank-2").unwrap(), ["Test"]);
}

#[test]
fn a_linked_folder_is_detected() {
    let d = tmp("folder");
    let lib = Library::open(&d);
    let sfz = d.join("keys");
    std::fs::create_dir_all(sfz.join("s")).unwrap();
    std::fs::write(sfz.join("keys.sfz"), "<region> sample=s/a.wav").unwrap();
    let e = lib.add_link(&sfz, LinkRequest::default()).unwrap();
    assert_eq!((e.format, e.file.as_str()), (Format::Sfz, "keys.sfz"));
    assert_eq!(lib.path_of(&e.id, "").unwrap(), sfz.join("keys.sfz"));
    assert_eq!(
        lib.path_of(&e.id, "keys.sfz").unwrap(),
        sfz.join("keys.sfz")
    );
    // A path out of the bank's folder resolves to nothing.
    assert!(lib.path_of(&e.id, "../x").is_none());
    assert!(lib.path_of(&e.id, "/etc/passwd").is_none());
    let wavs = d.join("wavs");
    std::fs::create_dir_all(&wavs).unwrap();
    std::fs::write(wavs.join("C4.wav"), b"RIFF").unwrap();
    assert_eq!(
        lib.add_link(&wavs, LinkRequest::default()).unwrap().format,
        Format::WavFolder
    );
    assert!(lib
        .add_link(&d.join("nope"), LinkRequest::default())
        .is_err());
    assert!(lib
        .add_link(
            &d.join("keys").join("keys.sfz").with_extension("txt"),
            LinkRequest::default()
        )
        .is_err());
}

#[test]
fn search_filters_and_the_catalog_is_listed() {
    let d = tmp("search");
    let lib = Library::open(&d);
    let all = lib.list();
    assert!(all
        .iter()
        .all(|v| v.state == State::Available && v.downloadable));
    let x = lib.search("xylophone", None, None, None, None);
    assert_eq!(x.len(), 2);
    assert_eq!(
        lib.search("xylophone", None, Some(Format::Sf2), None, None)
            .len(),
        1
    );
    // Three pianos: the Salamander and the two Kawai uprights.
    assert_eq!(lib.search("", Some("piano"), None, None, None).len(), 3);
    // The CC-BY ones: the Salamander and the MuldjordKit.
    assert_eq!(lib.search("cc-by", None, None, None, None).len(), 2);
    assert!(lib
        .search("", None, None, Some(State::Linked), None)
        .is_empty());
    assert!(lib.get("freepats-kalimba-sf2").is_some());
    // A catalog id is never reused for a new bank.
    assert_eq!(
        lib.free_id("freepats kalimba sf2"),
        "freepats-kalimba-sf2-2"
    );
}

#[test]
fn a_download_is_unpacked_hashed_and_recorded() {
    let d = tmp("dl");
    let lib = Library::open(&d);
    let e = remote(&lib, "Tiny", cc0());
    assert_eq!(lib.view(e.clone()).state, State::Available);
    let body = zip_of(&[
        ("tiny/tiny.sf2", tiny_sf2()),
        ("tiny/LICENSE.txt", b"CC0".to_vec()),
        ("tiny/setup.sh", b"rm -rf /".to_vec()),
    ]);
    let fake = Fake {
        declared: Some(body.len() as u64),
        body,
    };
    let got = download(&lib, &e.id, &fake, &|_, _, _| {}).unwrap();
    assert_eq!(got.origin, Origin::Downloaded);
    assert_eq!(got.file, "tiny/tiny.sf2");
    assert_eq!(got.sha256, sha(&tiny_sf2()));
    let main = lib.path_of(&e.id, "").unwrap();
    assert_eq!(main, lib.banks_dir().join("tiny/tiny/tiny.sf2"));
    assert!(
        !lib.banks_dir().join("tiny/tiny/setup.sh").exists(),
        "nothing from an archive can run"
    );
    assert_eq!(lib.view(got).state, State::Downloaded);
    // No staging is left behind.
    let left: Vec<_> = std::fs::read_dir(lib.banks_dir())
        .unwrap()
        .flatten()
        .map(|e| e.file_name())
        .collect();
    assert_eq!(left, ["tiny"]);
    // Removing a downloaded bank deletes its files.
    assert!(lib.remove("tiny").unwrap());
    assert!(!lib.banks_dir().join("tiny").exists());
}

#[test]
fn a_download_is_refused_or_discarded_when_unsafe() {
    let d = tmp("unsafe");
    let lib = Library::open(&d);
    let good = zip_of(&[("a/a.sf2", tiny_sf2())]);

    // A licence that does not allow redistribution: never downloaded.
    let e = remote(&lib, "Restricted", Licence::new("CC-BY-NC-4.0"));
    let err = check(&lib, &e.id).unwrap_err();
    assert!(err.contains("does not allow redistributing"), "{err}");
    let fake = Fake {
        declared: None,
        body: good.clone(),
    };
    assert!(download(&lib, &e.id, &fake, &|_, _, _| {}).is_err());
    assert!(!lib.banks_dir().join("restricted").exists());
    // The same for one with no stated licence, and one linked from disk (no source).
    let e = remote(&lib, "Unknown", Licence::unknown());
    assert!(check(&lib, &e.id).is_err());
    let f = d.join("x.sf2");
    std::fs::write(&f, tiny_sf2()).unwrap();
    let linked = lib
        .add_link(
            &f,
            LinkRequest {
                licence: Some(cc0()),
                ..Default::default()
            },
        )
        .unwrap();
    assert!(check(&lib, &linked.id)
        .unwrap_err()
        .contains("no download source"));

    // A hash that does not match discards the download.
    let mut e = remote(&lib, "Hashed", cc0());
    e.source.as_mut().unwrap().sha256 = "0".repeat(64);
    lib.put(e.clone()).unwrap();
    let r = download(
        &lib,
        &e.id,
        &Fake {
            declared: None,
            body: good.clone(),
        },
        &|_, _, _| {},
    );
    assert!(r.unwrap_err().contains("SHA-256"));
    assert!(!lib.banks_dir().join("hashed").exists());
    // ... and the right one passes.
    e.source.as_mut().unwrap().sha256 = sha(&good);
    lib.put(e.clone()).unwrap();
    download(
        &lib,
        &e.id,
        &Fake {
            declared: None,
            body: good.clone(),
        },
        &|_, _, _| {},
    )
    .unwrap();

    // A path that escapes its folder is refused; nothing lands outside the bank.
    let e = remote(&lib, "Escape", cc0());
    let evil = zip_of(&[("../../evil.sf2", tiny_sf2())]);
    let r = download(
        &lib,
        &e.id,
        &Fake {
            declared: None,
            body: evil,
        },
        &|_, _, _| {},
    );
    assert!(r.is_err());
    assert!(!d.join("soundbanks").join("evil.sf2").exists());
    assert!(!d.join("evil.sf2").exists());
    assert!(!lib.banks_dir().join("escape").exists());

    // A body bigger than its declared size is cut; so is one that announces too much.
    let mut e = remote(&lib, "Sized", cc0());
    e.source.as_mut().unwrap().size = 1000;
    lib.put(e.clone()).unwrap();
    let big = vec![0u8; 3 << 20];
    let r = download(
        &lib,
        &e.id,
        &Fake {
            declared: None,
            body: big.clone(),
        },
        &|_, _, _| {},
    );
    assert!(r.unwrap_err().contains("size limit"));
    let r = download(
        &lib,
        &e.id,
        &Fake {
            declared: Some(big.len() as u64),
            body: big,
        },
        &|_, _, _| {},
    );
    assert!(r.unwrap_err().contains("announces"));
    // A short body is an error too.
    let e = remote(&lib, "Short", cc0());
    let r = download(
        &lib,
        &e.id,
        &Fake {
            declared: Some(99_999),
            body: good,
        },
        &|_, _, _| {},
    );
    assert!(r.unwrap_err().contains("stopped at"));
    // A zip with no sound files in it is not a bank.
    let e = remote(&lib, "Empty", cc0());
    let r = download(
        &lib,
        &e.id,
        &Fake {
            declared: None,
            body: zip_of(&[("run.exe", vec![1])]),
        },
        &|_, _, _| {},
    );
    assert!(r.is_err());
    let left: Vec<_> = std::fs::read_dir(lib.banks_dir())
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(left, ["hashed"], "failed downloads leave nothing: {left:?}");
}

#[test]
fn urls_are_checked() {
    for ok in [
        "https://freepats.zenvoid.org/a.sf2",
        "http://127.0.0.1:8080/a.sf2",
        "http://localhost/a.zip",
    ] {
        assert!(check_url(ok).is_ok(), "{ok}");
    }
    for bad in [
        "http://example.org/a.sf2",
        "ftp://example.org/a.sf2",
        "file:///etc/passwd",
        "https://user:pw@example.org/a.sf2",
        "https://10.0.0.5/a.sf2",
        "https://192.168.1.2/a.sf2",
        "https://169.254.169.254/latest",
        "https://[::1]/a.sf2",
        "https://[::ffff:10.0.0.1]/a.zip",
        "https://[::ffff:169.254.169.254]/a.zip",
        "https://[::ffff:a00:1]/a.zip",
        "https://[::ffff:127.0.0.1]/a.zip",
        "https://127.0.0.1/a.sf2",
        "https:///a.sf2",
        "example.org/a.sf2",
    ] {
        assert!(check_url(bad).is_err(), "{bad}");
    }
}

#[test]
fn http_downloads_follow_only_safe_redirects() {
    use std::net::TcpListener;
    let body = tiny_sf2();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let served = body.clone();
    std::thread::spawn(move || {
        for s in listener.incoming().flatten().take(3) {
            let mut s = s;
            let mut buf = [0u8; 2048];
            let n = s.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]).to_string();
            let path = req.split_whitespace().nth(1).unwrap_or("/").to_string();
            let resp: Vec<u8> = match path.as_str() {
                "/bank.sf2" => {
                    let mut r = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", served.len()).into_bytes();
                    r.extend_from_slice(&served);
                    r
                }
                "/hop" => b"HTTP/1.1 302 Found\r\nLocation: /bank.sf2\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
                _ => b"HTTP/1.1 302 Found\r\nLocation: http://169.254.169.254/x.sf2\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
            };
            let _ = s.write_all(&resp);
        }
    });
    let fetch = HttpFetch;
    let (mut r, len) = fetch.open(&format!("http://127.0.0.1:{port}/hop")).unwrap();
    let mut got = Vec::new();
    r.read_to_end(&mut got).unwrap();
    assert_eq!((got, len), (body.clone(), Some(body.len() as u64)));
    // A redirect to somewhere that is not allowed stops there.
    let e = fetch
        .open(&format!("http://127.0.0.1:{port}/evil"))
        .err()
        .unwrap();
    assert!(e.contains("https"), "{e}");
}

#[test]
fn a_downloads_job_reports_progress_and_one_at_a_time() {
    let d = tmp("job");
    let lib = Library::open(&d);
    let e = remote(&lib, "Job", cc0());
    let body = zip_of(&[("j.sf2", tiny_sf2())]);
    let jobs = Downloads::new();
    jobs.start(
        &lib,
        &e.id,
        Arc::new(Fake {
            declared: None,
            body,
        }),
    )
    .unwrap();
    assert_eq!(jobs.wait(&e.id, 20), Some(Progress::Done));
    assert_eq!(lib.view(lib.get(&e.id).unwrap()).state, State::Downloaded);
    // A bank that may not be downloaded never starts a job.
    let r = remote(&lib, "Nope", Licence::new("All-Rights-Reserved"));
    assert!(jobs
        .start(
            &lib,
            &r.id,
            Arc::new(Fake {
                declared: None,
                body: vec![]
            })
        )
        .is_err());
    assert!(jobs.progress(&r.id).is_none());
    // A failed one says why.
    let e2 = remote(&lib, "Broken", cc0());
    jobs.start(
        &lib,
        &e2.id,
        Arc::new(Fake {
            declared: None,
            body: b"not a zip".to_vec(),
        }),
    )
    .unwrap();
    assert!(matches!(jobs.wait(&e2.id, 20), Some(Progress::Failed(_))));
}

#[test]
fn project_links_report_missing_banks_and_credits() {
    let d = tmp("status");
    let lib = Library::open(&d);
    let e = remote(&lib, "Tiny", cc0());
    let mut p = studio_core::Project::default();
    let mut link = link_for(&e);
    link.sha256 = sha(&tiny_sf2());
    p.soundbanks.push(link.clone());
    // Not downloaded: missing, and the source allows fetching it again.
    let st = status(&p, &lib, false);
    assert_eq!(st[0].state, LinkState::Missing);
    assert!(st[0].can_fetch);
    assert!(st[0].message.contains("fetch it again"));
    // A link whose licence does not allow it says it cannot be fetched.
    let mut p2 = p.clone();
    p2.soundbanks[0].licence_id = "CC-BY-NC-4.0".into();
    assert!(!status(&p2, &lib, false)[0].can_fetch);
    // Downloaded: ok. A different file under the same id: changed (when verified).
    let body = zip_of(&[("t.sf2", tiny_sf2())]);
    download(
        &lib,
        &e.id,
        &Fake {
            declared: None,
            body,
        },
        &|_, _, _| {},
    )
    .unwrap();
    assert_eq!(status(&p, &lib, true)[0].state, LinkState::Ok);
    let main = lib.path_of(&e.id, "").unwrap();
    std::fs::write(&main, b"other").unwrap();
    assert_eq!(status(&p, &lib, false)[0].state, LinkState::Ok);
    assert_eq!(status(&p, &lib, true)[0].state, LinkState::Changed);
    // Credits carry the attribution and licence of every linked bank.
    let c = credits(&p);
    assert_eq!(c.len(), 1);
    assert_eq!(c[0].attribution, "Tiny by Test");
    assert!(!c[0].required, "CC0 asks for no credit");
    let text = credits_text(&p);
    assert!(
        text.contains("Tiny by Test") && text.contains("CC0"),
        "{text}"
    );
}

#[test]
fn a_link_for_a_missing_bank_can_be_fetched_again() {
    let d = tmp("refetch");
    let lib = Library::open(&d);
    let e = remote(&lib, "Back", cc0());
    let link = link_for(&e);
    // On a machine whose library lacks the bank, the link rebuilds the entry from its source.
    let other = Library::open(&tmp("refetch-other"));
    let rebuilt = entry_for_link(&link).unwrap();
    other.put(rebuilt.clone()).unwrap();
    let body = zip_of(&[("b.sf2", tiny_sf2())]);
    download(
        &other,
        &rebuilt.id,
        &Fake {
            declared: None,
            body,
        },
        &|_, _, _| {},
    )
    .unwrap();
    assert!(other.path_of(&link.id, "").is_some());
}

#[test]
fn an_assigned_bank_plays_through_the_multisampler() {
    use studio_core::{Actor, Command, Project, Session, Source};
    let d = tmp("assign");
    let lib = Library::open(&d);
    let f = d.join("tiny.sf2");
    std::fs::write(&f, tiny_sf2()).unwrap();
    let e = lib
        .add_link(
            &f,
            LinkRequest {
                name: Some("Tiny".into()),
                licence: Some(cc0()),
                ..Default::default()
            },
        )
        .unwrap();
    lib.install_resolver();

    let mut s = Session::new(Project::default());
    let h = Actor::human();
    let out = s
        .execute(
            &h,
            Source::Ui,
            Command::AddTrack {
                name: "Keys".into(),
                kind: studio_core::TrackKind::Instrument,
                color: None,
                index: None,
            },
        )
        .unwrap();
    let track = out.created[0];
    s.execute(
        &h,
        Source::Ui,
        Command::SetInstrument {
            track,
            kind: "synth.multisampler".into(),
            name: None,
        },
    )
    .unwrap();
    let device = s.project().tracks[0].instrument.as_ref().unwrap().id;
    s.execute_batch(&h, Source::Ui, assign_commands(&e, device, Some("Test")))
        .unwrap();
    let sf2 = s.project().device(device).unwrap().data.get("sf2").cloned();
    assert_eq!(sf2.as_deref(), Some("soundbank:tiny/tiny.sf2"));
    assert_eq!(s.project().soundbanks[0].id, "tiny");
    // One undo step undoes the link and the data together.
    assert!(s.undo(&h, Source::Ui));
    assert!(s.project().soundbanks.is_empty());
    assert!(s
        .project()
        .device(device)
        .unwrap()
        .data
        .get("sf2")
        .is_none());
    assert!(s.redo(&h, Source::Ui));

    // The multisampler reads that data through the library and makes sound.
    let mut ms = studio_synths::multisampler::Multisampler::new(48_000.0);
    ms.set_data("sf2", "soundbank:tiny/tiny.sf2");
    ms.set_data("sf2_preset", "Test");
    ms.note_on(60, 0.8);
    let (mut l, mut r) = (vec![0.0f32; 4096], vec![0.0f32; 4096]);
    ms.render(&mut l, &mut r);
    let peak = l.iter().chain(&r).fold(0.0f32, |m, x| m.max(x.abs()));
    assert!(peak > 0.01 && peak < 1.0, "peak {peak}");
    // A bank that is not in the library stays silent instead of failing.
    let mut ms = studio_synths::multisampler::Multisampler::new(48_000.0);
    ms.set_data("sf2", "soundbank:missing/x.sf2");
    ms.note_on(60, 0.8);
    let (mut l, mut r) = (vec![0.0f32; 512], vec![0.0f32; 512]);
    ms.render(&mut l, &mut r);
}

/// Downloads catalog banks for real (network): `SB_REAL=id1,id2 cargo test -p studio-soundbank
/// -- --ignored real_catalog`. Checks the pinned hashes and that each bank loads and sounds.
#[test]
#[ignore]
fn real_catalog_downloads_load_and_sound() {
    let ids = std::env::var("SB_REAL")
        .unwrap_or_else(|_| "freepats-xylophone-sfz,freepats-xylophone-sf2".into());
    let d = tmp("real");
    let lib = Library::open(&d);
    lib.install_resolver();
    for id in ids.split(',') {
        let t = std::time::Instant::now();
        let e =
            download(&lib, id, &HttpFetch, &|_, _, _| {}).unwrap_or_else(|e| panic!("{id}: {e}"));
        eprintln!(
            "{id}: {} bytes on disk in {:?}, main {}",
            e.size_bytes,
            t.elapsed(),
            e.file
        );
        let mut ms = studio_synths::multisampler::Multisampler::new(48_000.0);
        let path = format!("soundbank:{id}/{}", e.file);
        ms.set_data(e.format.data_key(), &path);
        ms.note_on(72, 0.8);
        let (mut l, mut r) = (vec![0.0f32; 8192], vec![0.0f32; 8192]);
        ms.render(&mut l, &mut r);
        let peak = l.iter().chain(&r).fold(0.0f32, |m, x| m.max(x.abs()));
        eprintln!("{id}: peak {peak}");
        assert!(peak > 0.001, "{id} is silent");
    }
}

#[test]
fn a_redirect_from_https_never_leads_to_plain_http() {
    use crate::download::hop_allowed;
    assert!(hop_allowed(
        "https://example.org/a.zip",
        "https://cdn.example.org/a.zip"
    ));
    assert!(!hop_allowed(
        "https://example.org/a.zip",
        "http://127.0.0.1:8080/a.zip"
    ));
    assert!(!hop_allowed(
        "https://example.org/a.zip",
        "http://localhost/a.zip"
    ));
    // A download that began at a local test server may stay on it.
    assert!(hop_allowed("http://127.0.0.1:1/a", "http://127.0.0.1:1/b"));
}

#[test]
fn a_tar_xz_bomb_is_cut_at_the_cap_not_decoded_into_memory() {
    // A stream of zeros that unpacks to far more than the cap would hold: the decoder is read
    // as a stream, and the write stops with an error. (Scaled: the cap is checked per read, so
    // a small `left` stands in for 6 GiB.)
    use std::io::Read;
    let mut lim = crate::archive::tests_limited(std::io::repeat(0).take(10_000), 1_000);
    let mut sink = Vec::new();
    assert!(std::io::copy(&mut lim, &mut sink).is_err());
    assert!(sink.len() <= 1_000 + 8192);
}

#[test]
fn a_server_that_never_answers_does_not_hold_a_request_for_ever() {
    use std::io::Read;
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    // Accepts, reads the request, never answers.
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            let mut s = s;
            let mut buf = [0u8; 1024];
            let _ = s.read(&mut buf);
            std::thread::sleep(std::time::Duration::from_secs(20));
        }
    });
    let t = std::time::Instant::now();
    let r = crate::download::http_open_with(
        &format!("http://127.0.0.1:{port}/page"),
        std::time::Duration::from_secs(30),
        std::time::Duration::from_millis(700),
        &|_| Ok(()),
    );
    assert!(r.is_err());
    assert!(
        t.elapsed() < std::time::Duration::from_secs(10),
        "{:?}",
        t.elapsed()
    );
}

/// Serves downloads from a folder of already fetched archives (by file name) and falls back to
/// the network, so a proof run does not fetch hundreds of megabytes twice.
struct LocalFirst(std::path::PathBuf);

impl Fetch for LocalFirst {
    fn open(&self, url: &str) -> Result<(Box<dyn std::io::Read + Send>, Option<u64>), String> {
        let name = url.rsplit('/').next().unwrap_or("");
        let f = self.0.join(name);
        match std::fs::File::open(&f) {
            Ok(file) => {
                let len = file.metadata().ok().map(|m| m.len());
                Ok((Box::new(file), len))
            }
            Err(_) => HttpFetch.open(url),
        }
    }
}

/// The fundamental of `x` near `hint` Hz by autocorrelation, searched from a fifth of the hint
/// to three times it so a bank mapped an octave off is seen as such.
fn fundamental(x: &[f32], sr: f32, hint: f32) -> Option<f32> {
    let lo = (sr / (hint * 3.0)) as usize;
    let hi = (sr / (hint / 2.0)) as usize;
    let n = x.len().checked_sub(hi + 1)?;
    let energy: f32 = x[..n].iter().map(|v| v * v).sum();
    if energy < 1e-9 {
        return None;
    }
    let ac = |lag: usize| -> f32 { (0..n).map(|i| x[i] * x[i + lag]).sum::<f32>() / energy };
    let scores: Vec<f32> = (lo..=hi).map(ac).collect();
    let best = scores.iter().cloned().fold(f32::MIN, f32::max);
    // The first peak (a local maximum) that is nearly as good as the best: not a sub-harmonic.
    let k = (1..scores.len().saturating_sub(1)).find(|&i| {
        scores[i] >= best * 0.9 && scores[i] >= scores[i - 1] && scores[i] >= scores[i + 1]
    })?;
    // Parabolic refinement.
    let (a, b, c) = (
        scores.get(k.wrapping_sub(1)).copied().unwrap_or(scores[k]),
        scores[k],
        scores.get(k + 1).copied().unwrap_or(scores[k]),
    );
    let d = a - 2.0 * b + c;
    let off = if d.abs() > 1e-9 {
        0.5 * (a - c) / d
    } else {
        0.0
    };
    Some(sr / ((lo + k) as f32 + off))
}

fn write_wav(path: &std::path::Path, l: &[f32], r: &[f32], sr: u32) {
    let mut b = Vec::new();
    let data = (l.len() * 4) as u32;
    b.extend(b"RIFF");
    b.extend((36 + data).to_le_bytes());
    b.extend(b"WAVEfmt ");
    b.extend(16u32.to_le_bytes());
    b.extend(1u16.to_le_bytes());
    b.extend(2u16.to_le_bytes());
    b.extend(sr.to_le_bytes());
    b.extend((sr * 4).to_le_bytes());
    b.extend(4u16.to_le_bytes());
    b.extend(16u16.to_le_bytes());
    b.extend(b"data");
    b.extend(data.to_le_bytes());
    for (a, c) in l.iter().zip(r) {
        for v in [a, c] {
            b.extend(((v.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
        }
    }
    std::fs::write(path, b).unwrap();
}

/// What the proof measures on a phrase's notes.
#[derive(Clone, Copy, PartialEq)]
enum Pitch {
    /// Nothing (drums, bells: no single pitch).
    None,
    /// The note's own pitch.
    Exact,
    /// The pitch class: the set sounds in more than one octave (an organ's ranks) or by design
    /// an octave above the key (a xylophone).
    AnyOctave,
}

/// What a family's proof plays: the notes of a short phrase and what to measure on them.
const PHRASE: &[(&str, &[u8], Pitch)] = &[
    (
        "freepats-upright-piano-kw-sfz",
        &[60, 64, 67, 72],
        Pitch::Exact,
    ),
    (
        "freepats-upright-piano-kw-small-sfz",
        &[60, 64, 67, 72],
        Pitch::Exact,
    ),
    ("freepats-concert-harp-sfz", &[60, 64, 67, 72], Pitch::Exact),
    ("dsmolken-double-bass-sfz", &[36, 40, 43, 48], Pitch::Exact),
    ("freepats-clarinet-sfz", &[62, 65, 69, 72], Pitch::Exact),
    (
        "freepats-tenor-sax-small-sfz",
        &[55, 59, 62, 67],
        Pitch::Exact,
    ),
    ("karoryfer-war-tuba-sfz", &[36, 40, 43, 48], Pitch::Exact),
    (
        "freepats-spanish-guitar-sfz",
        &[55, 59, 62, 67],
        Pitch::Exact,
    ),
    ("freepats-ukulele-sfz", &[67, 71, 74, 79], Pitch::Exact),
    (
        "freepats-xylophone-sfz",
        &[72, 76, 79, 84],
        Pitch::AnyOctave,
    ),
    ("freepats-kalimba-sf2", &[67, 71, 74, 79], Pitch::Exact),
    (
        "freepats-church-organ-sf2",
        &[48, 52, 55, 60],
        Pitch::AnyOctave,
    ),
    ("freepats-tubular-bells-sfz", &[60, 64, 67, 72], Pitch::None),
    ("freepats-timpani-sfz", &[45, 48, 52, 45], Pitch::None),
    // The kit's own keys: kick, snare, closed hat, snare.
    ("freepats-muldjordkit-sfz", &[48, 50, 52, 50], Pitch::None),
];

#[test]
fn every_catalog_set_has_a_phrase_to_prove_it_but_the_huge_one() {
    for e in crate::catalog::entries() {
        let has = PHRASE.iter().any(|(id, _, _)| *id == e.id);
        // The xylophone SoundFont is the same set as its SFZ.
        let skipped = ["salamander-grand-piano-sfz", "freepats-xylophone-sf2"];
        assert!(
            has || skipped.contains(&e.id.as_str()),
            "{} has no phrase",
            e.id
        );
    }
    for (id, _, _) in PHRASE {
        assert!(
            crate::catalog::entries().iter().any(|e| e.id == *id),
            "{id} is not in the catalog"
        );
    }
}

/// Proves a set loads and plays in the multisampler: downloads it (from `SB_LOCAL` when the
/// archive is there), plays a four-note phrase offline and prints peak, rms, clipped samples and
/// the measured pitch of each note. `SB_REAL=id1,id2` picks the sets (default: every one in
/// the table), `SB_WAV_DIR` keeps the renders:
/// `cargo test -p studio-soundbank -- --ignored --nocapture real_sets_play_a_phrase`.
#[test]
#[ignore]
fn real_sets_play_a_phrase() {
    const SR: f32 = 48_000.0;
    let want = std::env::var("SB_REAL").ok();
    let local = std::env::var("SB_LOCAL").unwrap_or_default();
    let wavs = std::env::var("SB_WAV_DIR")
        .ok()
        .map(std::path::PathBuf::from);
    let d = tmp("phrase");
    let lib = Library::open(&d);
    lib.install_resolver();
    let mut bad = Vec::new();
    for (id, notes, pitch) in PHRASE {
        if want
            .as_deref()
            .is_some_and(|w| !w.split(',').any(|x| x == *id))
        {
            continue;
        }
        let t = std::time::Instant::now();
        let e = download(&lib, id, &LocalFirst(local.clone().into()), &|_, _, _| {})
            .unwrap_or_else(|e| panic!("{id}: {e}"));
        let fetched = t.elapsed();
        let mut ms = studio_synths::multisampler::Multisampler::new(SR);
        // Everything in memory: a streamed sample is read by a background thread that an offline
        // render outruns, so its renders differ from run to run.
        ms.set_data("stream_over", "off");
        let t = std::time::Instant::now();
        ms.set_data(e.format.data_key(), &format!("soundbank:{id}/{}", e.file));
        let loaded = t.elapsed();
        let (mut l, mut r): (Vec<f32>, Vec<f32>) = (Vec::new(), Vec::new());
        let note_len = (SR * 1.0) as usize;
        let mut windows = Vec::new();
        for n in notes.iter() {
            ms.note_on(*n, 0.8);
            let (mut bl, mut br) = (vec![0.0f32; note_len], vec![0.0f32; note_len]);
            for (cl, cr) in bl.chunks_mut(512).zip(br.chunks_mut(512)) {
                ms.render(cl, cr);
            }
            windows.push(l.len());
            l.extend(&bl);
            r.extend(&br);
            ms.note_off(*n);
        }
        let peak = l.iter().chain(&r).fold(0.0f32, |m, x| m.max(x.abs()));
        let rms = (l.iter().chain(&r).map(|x| x * x).sum::<f32>() / (2 * l.len()) as f32).sqrt();
        let clipped = l.iter().chain(&r).filter(|x| x.abs() >= 0.999).count();
        let db = |v: f32| 20.0 * v.max(1e-9).log10();
        let mut pitches = Vec::new();
        for (n, w) in notes.iter().zip(&windows) {
            let hz = 440.0 * 2f32.powf((*n as f32 - 69.0) / 12.0);
            // 0.15 s to 0.55 s into the note, mono.
            let a = w + (SR * 0.15) as usize;
            let seg: Vec<f32> = (a..a + (SR * 0.4) as usize)
                .map(|i| 0.5 * (l[i] + r[i]))
                .collect();
            let got = if *pitch != Pitch::None {
                fundamental(&seg, SR, hz)
            } else {
                None
            };
            pitches.push(match got {
                Some(g) => {
                    let c = 1200.0 * (g / hz).log2();
                    // The pitch class: the nearest octave of the measured one.
                    let c = if *pitch == Pitch::AnyOctave {
                        c - 1200.0 * (c / 1200.0).round()
                    } else {
                        c
                    };
                    (g, c)
                }
                None => (0.0, f32::NAN),
            });
        }
        let cents: Vec<String> = pitches
            .iter()
            .zip(notes.iter())
            .map(|((g, c), n)| {
                if c.is_nan() {
                    format!("{n}:-")
                } else {
                    format!("{n}:{g:.1}Hz({c:+.0}c)")
                }
            })
            .collect();
        eprintln!(
            "PROOF {id}: {} MB on disk, {} zones ({} streamed), fetch+unpack {fetched:.1?}, load {loaded:.1?}, peak {:.1} dBFS, rms {:.1} dBFS, clipped {clipped}, pitch {}",
            e.size_bytes / 1_000_000,
            ms.zone_count(),
            ms.streamed_zones(),
            db(peak),
            db(rms),
            cents.join(" ")
        );
        if let Some(dir) = &wavs {
            std::fs::create_dir_all(dir).unwrap();
            write_wav(&dir.join(format!("{id}.wav")), &l, &r, SR as u32);
        }
        if peak < 0.01 {
            bad.push(format!("{id} is silent"));
        }
        if clipped > 0 {
            bad.push(format!("{id} clips ({clipped})"));
        }
        if *pitch != Pitch::None {
            // A pitch within 50 cents (the detector is within a few cents; real instruments are
            // not quite in tune: the worst of the sets here is 34), or the note is not where it says: a mapping a semitone off is 100.
            for ((_, c), n) in pitches.iter().zip(notes.iter()) {
                if !(c.abs() <= 50.0) {
                    bad.push(format!("{id}: note {n} measured {c:+.0} cents"));
                }
            }
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

// ---- the sets that ship with the app ----

/// Fails like a build machine with no network.
struct Offline;

impl Fetch for Offline {
    fn open(&self, _url: &str) -> Result<(Box<dyn Read + Send>, Option<u64>), String> {
        Err("could not resolve host".into())
    }
}

const NO_PROGRESS: &dyn Fn(&str, u64, Option<u64>, &str) = &|_, _, _, _| {};

/// A starter set's catalog entry, pointed at a small local archive (so the fixture's hash is
/// the pin) instead of the real download.
fn starter_fixture(archive: &[u8]) -> Entry {
    let mut e = bundle::starter_entries()
        .into_iter()
        .find(|e| e.id == "freepats-ukulele-sfz")
        .unwrap();
    let src = e.source.as_mut().unwrap();
    src.sha256 = sha(archive);
    src.size = archive.len() as u64;
    src.archive = Archive::Zip;
    e.file = String::new();
    e
}

fn ukulele_zip() -> Vec<u8> {
    zip_of(&[
        ("uke/uke.sfz", b"<region> sample=a.wav key=60".to_vec()),
        ("uke/a.wav", vec![0; 64]),
        ("uke/LICENSE.txt", b"CC0".to_vec()),
    ])
}

fn serves(body: Vec<u8>) -> Fake {
    Fake {
        declared: Some(body.len() as u64),
        body,
    }
}

#[test]
fn the_starter_sets_are_catalog_sets_that_may_be_redistributed() {
    let all = catalog::entries();
    let mut total = 0;
    for id in bundle::STARTER_IDS {
        let e = all.iter().find(|e| e.id == *id).expect(id);
        assert!(e.licence.redistributable(), "{id}");
        assert_eq!(e.format, Format::Sfz, "{id}");
        total += e.source.as_ref().unwrap().size;
    }
    assert_eq!(bundle::starter_entries().len(), bundle::STARTER_IDS.len());
    // About 30 MB: the starter set is what the installer carries.
    assert!(total < 40 << 20, "{total} bytes");
}

#[test]
fn the_bundling_step_fetches_checks_and_leaves_a_notice() {
    let out = tmp("bundle-ok").join("soundbanks");
    let archive = ukulele_zip();
    let e = starter_fixture(&archive);
    let report = bundle::build(&[e.clone()], &out, &serves(archive), NO_PROGRESS).unwrap();
    assert!(matches!(report.sets[0].1, bundle::Outcome::Fetched { .. }));
    assert_eq!(report.bundled(), 1);
    assert!(report.mismatches().is_empty() && report.unavailable().is_empty());
    let dir = out.join(&e.id);
    assert!(dir.join("uke/uke.sfz").is_file());
    assert!(!out.join(".work").exists(), "no scratch is left behind");
    let notice = std::fs::read_to_string(dir.join(bundle::NOTICE)).unwrap();
    assert!(notice.contains(&e.licence.url) && notice.contains(&e.attribution));
    let all = std::fs::read_to_string(out.join(bundle::ATTRIBUTIONS)).unwrap();
    assert!(
        all.contains(&e.name) && all.contains(&e.attribution),
        "{all}"
    );

    // A second run keeps what is there (same pin) and fetches nothing.
    let again = bundle::build(&[e], &out, &Offline, NO_PROGRESS).unwrap();
    assert_eq!(again.sets[0].1, bundle::Outcome::Kept);
}

#[test]
fn the_bundling_step_discards_a_download_that_does_not_match_its_pin() {
    let out = tmp("bundle-bad").join("soundbanks");
    let archive = ukulele_zip();
    let e = starter_fixture(&archive);
    // The server now serves something else than what the catalog pinned.
    let tampered = zip_of(&[("uke/uke.sfz", b"<region> sample=evil.wav".to_vec())]);
    let report = bundle::build(&[e.clone()], &out, &serves(tampered), NO_PROGRESS).unwrap();
    assert_eq!(report.mismatches(), [e.id.as_str()]);
    assert_eq!(report.bundled(), 0);
    assert!(!out.join(&e.id).exists(), "nothing of it is kept");
    let all = std::fs::read_to_string(out.join(bundle::ATTRIBUTIONS)).unwrap();
    assert!(all.contains("No sample sets are bundled"), "{all}");
}

#[test]
fn the_bundling_step_without_a_network_still_makes_a_usable_folder() {
    let out = tmp("bundle-offline").join("soundbanks");
    let e = starter_fixture(&ukulele_zip());
    let report = bundle::build(&[e.clone()], &out, &Offline, NO_PROGRESS).unwrap();
    assert_eq!(report.unavailable(), [e.id.as_str()]);
    assert!(report.mismatches().is_empty());
    assert!(out.is_dir() && out.join(bundle::ATTRIBUTIONS).is_file());
    assert!(!out.join(&e.id).exists());
    // The library then lists the set as a download, not as installed.
    let lib = Library::open(&tmp("bundle-offline-data")).with_bundled(&out);
    let v = lib.list().into_iter().find(|v| v.entry.id == e.id).unwrap();
    assert_eq!(v.state, State::Available);
    assert!(v.downloadable);
}

#[test]
fn a_bundled_set_is_listed_as_installed_and_loads_without_a_network() {
    let out = tmp("bundle-lib").join("soundbanks");
    let archive = ukulele_zip();
    let e = starter_fixture(&archive);
    bundle::build(&[e.clone()], &out, &serves(archive), NO_PROGRESS).unwrap();

    // The shipped catalog entry of that id, with the bundle next to the app.
    let lib = Library::open(&tmp("bundle-lib-data")).with_bundled(&out);
    let v = lib.list().into_iter().find(|v| v.entry.id == e.id).unwrap();
    assert_eq!(v.state, State::Downloaded);
    assert_eq!(v.entry.origin, Origin::Bundled);
    assert_eq!(v.entry.file, "uke/uke.sfz");
    assert!(!v.downloadable, "there is nothing left to download");
    let main = lib.path_of(&e.id, "").expect("resolves with no network");
    assert_eq!(main, out.join(&e.id).join("uke/uke.sfz"));
    assert_eq!(
        lib.path_of(&e.id, "uke/a.wav").unwrap(),
        out.join(&e.id).join("uke/a.wav")
    );
    assert!(lib.path_of(&e.id, "../escape").is_none());
    // The library file is untouched: bundled sets are not stored there.
    assert!(lib.entries().is_empty());

    // It is not removed or fetched again; the other sets are still just available.
    assert!(lib
        .remove(&e.id)
        .unwrap_err()
        .contains("ships with the app"));
    assert!(check(&lib, &e.id)
        .unwrap_err()
        .contains("already installed"));
    let others: Vec<_> = lib
        .list()
        .into_iter()
        .filter(|v| v.entry.id != e.id)
        .collect();
    assert!(others.iter().all(|v| v.state == State::Available));

    // Without the bundle the same set is only available.
    let bare = Library::open(&tmp("bundle-lib-bare")).with_bundled(&tmp("bundle-lib-none"));
    assert_eq!(bare.get(&e.id).unwrap().origin, Origin::Catalog);

    // A copy the user downloaded themselves wins over the bundled one.
    let mut mine = e.clone();
    mine.origin = Origin::Downloaded;
    lib.put(mine).unwrap();
    assert_eq!(lib.get(&e.id).unwrap().origin, Origin::Downloaded);
}

#[test]
fn a_damaged_or_foreign_marker_does_not_make_a_set_installed() {
    let out = tmp("bundle-marker").join("soundbanks");
    let archive = ukulele_zip();
    let e = starter_fixture(&archive);
    bundle::build(&[e.clone()], &out, &serves(archive), NO_PROGRESS).unwrap();
    let lib = Library::open(&tmp("bundle-marker-data")).with_bundled(&out);
    assert_eq!(lib.get(&e.id).unwrap().origin, Origin::Bundled);
    let marker = out.join(&e.id).join(bundle::MARKER);
    std::fs::write(&marker, "not json").unwrap();
    assert_eq!(lib.get(&e.id).unwrap().origin, Origin::Catalog);
    std::fs::write(
        &marker,
        r#"{"id":"someone-else","file":"uke/uke.sfz","archive_sha256":"","sha256":"","size_bytes":1}"#,
    )
    .unwrap();
    assert_eq!(lib.get(&e.id).unwrap().origin, Origin::Catalog);
}

/// The bundled sets as an installed app has them: listed as installed, loaded and played with no
/// download. Needs `build/soundbanks` (`make bundle-banks`); run it with the network off to
/// prove it: `unshare -rn cargo test -p studio-soundbank -- --ignored --nocapture bundled_sets`.
#[test]
#[ignore]
fn bundled_sets_play_with_no_network() {
    const SR: f32 = 48_000.0;
    let bundle = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../build/soundbanks");
    let t = std::time::Instant::now();
    let lib = Library::open(&tmp("bundled-play")).with_bundled(&bundle);
    let views = lib.list();
    println!(
        "first start: listing {} banks took {:?}",
        views.len(),
        t.elapsed()
    );
    lib.install_resolver();
    for id in bundle::STARTER_IDS {
        let v = views.iter().find(|v| v.entry.id == *id).unwrap();
        assert_eq!(v.entry.origin, Origin::Bundled, "{id}");
        assert_eq!(v.state, State::Downloaded, "{id}");
        let (_, notes, _) = PHRASE.iter().find(|(p, _, _)| p == id).unwrap();
        let t = std::time::Instant::now();
        let mut ms = studio_synths::multisampler::Multisampler::new(SR);
        ms.set_data("sfz", &format!("soundbank:{id}/{}", v.entry.file));
        let loaded = t.elapsed();
        let mut peak = 0.0f32;
        for n in notes.iter() {
            ms.note_on(*n, 0.8);
            let (mut l, mut r) = (vec![0.0f32; 24_000], vec![0.0f32; 24_000]);
            for (cl, cr) in l.chunks_mut(512).zip(r.chunks_mut(512)) {
                ms.render(cl, cr);
            }
            peak = l.iter().chain(&r).fold(peak, |p, s| p.max(s.abs()));
        }
        println!("{id}: loaded in {loaded:?}, peak {peak:.3}");
        assert!(peak > 0.01, "{id} is silent");
    }
}

#[test]
fn a_subset_run_into_a_full_folder_keeps_every_sets_credit() {
    let out = tmp("bundle-subset").join("soundbanks");
    let archive = ukulele_zip();
    let uke = starter_fixture(&archive);
    // Another set already in the folder from an earlier run (its marker is what lists it).
    let mut harp = bundle::starter_entries()
        .into_iter()
        .find(|e| e.id == "freepats-concert-harp-sfz")
        .unwrap();
    let harp_zip = zip_of(&[
        ("h/h.sfz", b"<region> sample=a.wav key=60".to_vec()),
        ("h/a.wav", vec![0; 64]),
    ]);
    let src = harp.source.as_mut().unwrap();
    src.sha256 = sha(&harp_zip);
    src.archive = Archive::Zip;
    harp.file = String::new();
    bundle::build(&[harp.clone()], &out, &serves(harp_zip), NO_PROGRESS).unwrap();
    // Now only the ukulele is asked for, into the same folder.
    bundle::build(&[uke.clone()], &out, &serves(archive), NO_PROGRESS).unwrap();
    let all = std::fs::read_to_string(out.join(bundle::ATTRIBUTIONS)).unwrap();
    assert!(all.contains(&uke.name) && all.contains(&harp.name), "{all}");
}
