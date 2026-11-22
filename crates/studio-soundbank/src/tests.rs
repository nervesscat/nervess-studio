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
    assert_eq!(lib.search("", Some("piano"), None, None, None).len(), 1);
    assert_eq!(lib.search("cc-by", None, None, None, None).len(), 1);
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
