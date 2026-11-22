use crate::core::*;
use std::path::PathBuf;
use studio_soundbank::{Library, Licence, LinkRequest};
use studio_synths::sf2::tests_support::tiny_sf2;

fn data_dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("sb-plugin-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// A data dir whose library links a tiny generated SoundFont as `tiny` (licence CC0).
fn with_bank(name: &str) -> PathBuf {
    let d = data_dir(name);
    let f = d.join("tiny.sf2");
    std::fs::write(&f, tiny_sf2()).unwrap();
    let lib = Library::open(&d);
    lib.add_link(
        &f,
        LinkRequest {
            name: Some("Tiny".into()),
            licence: Some(Licence {
                id: "CC0-1.0".into(),
                name: "CC0".into(),
                url: String::new(),
            }),
            ..Default::default()
        },
    )
    .unwrap();
    d
}

fn render(e: &mut Engine, blocks: usize, notes: &[(usize, u8, bool)]) -> Vec<f32> {
    let mut out = Vec::new();
    e.poll();
    for b in 0..blocks {
        for (at, key, on) in notes.iter().filter(|n| n.0 == b) {
            let _ = at;
            if *on {
                e.note_on(*key, 0.8);
            } else {
                e.note_off(*key);
            }
        }
        let (mut l, mut r) = (vec![0.0f32; 256], vec![0.0f32; 256]);
        e.render(&mut l, &mut r);
        out.extend(l);
        out.extend(r);
    }
    out
}

fn peak(v: &[f32]) -> f32 {
    v.iter().fold(0.0, |m, x| m.max(x.abs()))
}

#[test]
fn the_parameter_table_follows_the_multisampler() {
    let s = specs();
    assert_eq!(
        &s[..3].iter().map(|p| p.name).collect::<Vec<_>>(),
        &["Bank", "Program", "Fetch"]
    );
    assert_eq!(s.len(), 3 + studio_synths::multisampler::INFO.params.len());
    assert!(s.iter().any(|p| p.key == "gain"));
    let mut ids: Vec<_> = s.iter().map(|p| p.id).collect();
    ids.dedup();
    assert_eq!(ids.len(), s.len());
}

#[test]
fn it_plays_the_linked_bank_from_the_first_block() {
    let d = with_bank("plays");
    let core = Core::new(Some(&d));
    let mut e = core.engine(48_000.0);
    // The bank is built when the engine is made, so an offline render needs no waiting.
    let out = render(&mut e, 8, &[(0, 69, true)]);
    let p = peak(&out);
    assert!(p > 0.01 && p < 1.0, "peak {p}");
    assert!(out.iter().all(|x| x.is_finite()));
    // The host sees what is selected: the bank, its licence and its preset.
    assert_eq!(core.shared.selected_id(), "tiny");
    let banks = core.shared.banks();
    assert!(banks.iter().any(|b| b.id == "tiny"));
    assert_eq!(core.shared.selected_label(), "Tiny · CC0-1.0");
    assert_eq!(core.shared.selected_program(), "Test");
    // The parameters say "as saved" until a host moves them.
    assert_eq!(core.shared.text(PARAM_BANK, 0.0), "As saved");
    let at = banks.iter().position(|b| b.id == "tiny").unwrap();
    assert_eq!(
        core.shared.text(PARAM_BANK, (at + 1) as f64),
        "Tiny · CC0-1.0"
    );
    assert_eq!(core.shared.text(PARAM_PROGRAM, 1.0), "Test");
    // Notes off: it rings out and stops.
    let mut e = core.engine(48_000.0);
    let tail = render(&mut e, 400, &[(0, 69, true), (2, 69, false)]);
    assert!(
        peak(&tail[tail.len() - 512..]) < 1e-3,
        "a released note ends"
    );
}

#[test]
fn the_same_notes_render_the_same_samples() {
    let d = with_bank("repeat");
    let core = Core::new(Some(&d));
    let notes = [(0, 60, true), (1, 67, true), (6, 60, false), (9, 67, false)];
    let a = render(&mut core.engine(48_000.0), 24, &notes);
    let b = render(&mut core.engine(48_000.0), 24, &notes);
    assert!(peak(&a) > 0.01);
    let first = a.iter().zip(&b).position(|(x, y)| x != y);
    assert!(
        first.is_none(),
        "differs at {first:?}: {:?} vs {:?}",
        first.map(|i| a[i]),
        first.map(|i| b[i])
    );
    let core2 = Core::new(Some(&d));
    let c = render(&mut core2.engine(48_000.0), 24, &notes);
    assert_eq!(a, c);
}

#[test]
fn a_parameter_change_reaches_the_sound() {
    let d = with_bank("gain");
    let core = Core::new(Some(&d));
    let mut e = core.engine(48_000.0);
    e.poll();
    let gain = specs().iter().find(|s| s.key == "gain").unwrap().id;
    e.set_param(gain, -30.0);
    let quiet = peak(&render(&mut e, 6, &[(0, 69, true)]));
    let mut e = core.engine(48_000.0);
    e.set_param(gain, 0.0);
    let loud = peak(&render(&mut e, 6, &[(0, 69, true)]));
    assert!(loud > quiet * 10.0, "{loud} vs {quiet}");
    // Values are clamped to their range and stepped ones round.
    core.shared.set_value(gain, 99.0);
    assert_eq!(core.shared.value(gain), Some(12.0));
    core.shared.set_value(PARAM_BANK, 0.4);
    assert_eq!(core.shared.value(PARAM_BANK), Some(0.0));
    core.shared.set_value(PARAM_BANK, 1e9);
    assert_eq!(core.shared.value(PARAM_BANK), Some(BANK_SLOTS as f64));
    core.shared.set_value(PARAM_BANK, 0.0);
}

#[test]
fn a_bank_that_is_not_on_disk_is_silent_and_says_how_to_get_it() {
    let d = data_dir("missing");
    let core = Core::new(Some(&d));
    // Only the catalog is there: select its first bank by the Bank parameter.
    let banks = core.shared.banks();
    assert!(banks.len() >= 4);
    let kalimba = banks
        .iter()
        .position(|b| b.id == "freepats-kalimba-sf2")
        .unwrap();
    core.shared.set_value(PARAM_BANK, (kalimba + 1) as f64);
    let mut e = core.engine(48_000.0);
    let out = render(&mut e, 6, &[(0, 69, true)]);
    assert_eq!(peak(&out), 0.0);
    let status = core.shared.status();
    assert!(
        status.contains("not on disk") && status.contains("Fetch"),
        "{status}"
    );
    assert!(core
        .shared
        .text(PARAM_BANK, (kalimba + 1) as f64)
        .contains("CC0-1.0 (not downloaded)"));
    // Nothing downloaded: the library has no files.
    assert!(!Library::open(&d).banks_dir().exists());
}

#[test]
fn fetch_downloads_only_a_bank_the_licence_allows() {
    let d = data_dir("fetch");
    let lib = Library::open(&d);
    // A bank with a licence that forbids redistribution, with a source.
    lib.add_remote(
        "https://example.org/x.sf2",
        "Locked",
        studio_soundbank::Format::Sf2,
        "",
        Licence::new("CC-BY-NC-4.0"),
        "",
        None,
    )
    .unwrap();
    let core = Core::new(Some(&d));
    let i = core
        .shared
        .banks()
        .iter()
        .position(|b| b.id == "locked")
        .unwrap();
    core.shared.set_value(PARAM_BANK, (i + 1) as f64);
    let _e = core.engine(48_000.0);
    core.shared.set_value(PARAM_FETCH, 1.0);
    assert!(core.wait_idle(5_000));
    std::thread::sleep(std::time::Duration::from_millis(400));
    assert!(
        core.shared
            .status()
            .contains("does not allow redistributing"),
        "{}",
        core.shared.status()
    );
    assert!(!lib.banks_dir().exists(), "nothing was downloaded");
}

#[test]
fn state_round_trips_and_a_missing_bank_can_be_fetched_again() {
    let d = with_bank("state");
    let core = Core::new(Some(&d));
    let gain = specs().iter().find(|s| s.key == "gain").unwrap().id;
    core.shared.set_value(gain, -20.0);
    let _e = core.engine(48_000.0);
    let state = core.save_state();
    let v: serde_json::Value = serde_json::from_slice(&state).unwrap();
    assert_eq!(v["bank"], "tiny");
    assert_eq!(v["link"]["licence_id"], "CC0-1.0");
    assert_eq!(v["program_name"], "Test");
    assert_eq!(v["params"]["gain"], -20.0);

    // Another plugin instance restores it: same bank, same gain, same sound.
    let other = Core::new(Some(&d));
    other.load_state(&state).unwrap();
    let mut e = other.engine(48_000.0);
    assert_eq!(other.shared.selected_id(), "tiny");
    assert_eq!(other.shared.value(gain), Some(-20.0));
    assert!(peak(&render(&mut e, 6, &[(0, 69, true)])) > 0.001);
    assert!(other.load_state(b"not json").is_err());

    // A machine without that bank: the state's link rebuilds an entry that `Fetch` could
    // download again (it has no source here, so it stays silent and says so).
    let empty = data_dir("state-empty");
    let mut linked: serde_json::Value = serde_json::from_slice(&state).unwrap();
    linked["link"]["source_url"] = "https://example.org/tiny.zip".into();
    linked["link"]["file"] = "tiny.sf2".into();
    let fresh = Core::new(Some(&empty));
    fresh
        .load_state(&serde_json::to_vec(&linked).unwrap())
        .unwrap();
    let mut e = fresh.engine(48_000.0);
    assert_eq!(fresh.shared.selected_id(), "tiny");
    assert_eq!(peak(&render(&mut e, 4, &[(0, 69, true)])), 0.0);
    assert!(
        fresh.shared.status().contains("Fetch"),
        "{}",
        fresh.shared.status()
    );
    let row = fresh
        .shared
        .banks()
        .into_iter()
        .find(|b| b.id == "tiny")
        .unwrap();
    assert!(row.downloadable);
}

#[test]
fn moving_the_bank_parameter_switches_banks() {
    let d = with_bank("switch");
    // A second bank, a folder-less SFZ.
    let sfz_dir = d.join("sfzbank");
    std::fs::create_dir_all(&sfz_dir).unwrap();
    std::fs::write(sfz_dir.join("a.sfz"), "<region> sample=*sine key=60").unwrap();
    Library::open(&d)
        .add_link(
            &sfz_dir,
            LinkRequest {
                name: Some("Sine".into()),
                licence: Some(Licence::new("CC0-1.0")),
                ..Default::default()
            },
        )
        .unwrap();
    let core = Core::new(Some(&d));
    let _e = core.engine(48_000.0);
    let banks = core.shared.banks();
    let sine = banks.iter().position(|b| b.id == "sine").unwrap();
    core.shared.set_value(PARAM_BANK, (sine + 1) as f64);
    assert!(core.wait_idle(10_000));
    assert_eq!(core.shared.selected_id(), "sine");
    assert_eq!(core.shared.programs(), ["Default"]);
    // A host sending the defaults again (Bank 0, Program 0) changes nothing.
    core.shared.set_value(PARAM_BANK, 0.0);
    core.shared.set_value(PARAM_PROGRAM, 0.0);
    assert!(core.wait_idle(10_000));
    assert_eq!(core.shared.selected_id(), "sine");
}

#[test]
fn a_bank_on_disk_stays_selectable_among_hundreds_of_discovered_candidates() {
    use studio_soundbank::scrape::{entry_for, Candidate};
    use studio_soundbank::Format;
    let d = with_bank("many");
    let lib = Library::open(&d);
    // Discovery found 300 banks: half the plugin can download (open, a direct link), half are
    // links to somebody's page. Their ids sort before `tiny`.
    let found: Vec<_> = (0..300)
        .map(|i| {
            let mut c = Candidate::new(
                &format!("a{i:03}"),
                &format!("Found {i}"),
                "https://t.example/p",
                Format::Sf2,
            );
            c.licence_lines = vec!["CC0".into()];
            if i % 2 == 0 {
                c.download_url = Some(format!("https://t.example/a{i:03}.sf2"));
            }
            entry_for("t", &c, 1)
        })
        .collect();
    lib.merge_discovered("t", found, false).unwrap();
    let core = Core::new(Some(&d));
    let mut e = core.engine(48_000.0);
    let banks = core.shared.banks();
    assert_eq!(banks.len(), BANK_SLOTS as usize);
    // Links to a page are no choices; the bank on disk is listed and loaded by default.
    assert!(banks.iter().all(|b| b.id == "tiny" || b.downloadable));
    assert!(banks.iter().any(|b| b.id == "tiny"));
    assert_eq!(core.shared.selected_id(), "tiny");
    let out = render(&mut e, 6, &[(0, 69, true)]);
    assert!(peak(&out) > 0.0);
}

#[test]
fn a_bank_typed_by_name_maps_back_to_the_value_that_shows_it() {
    let d = with_bank("typed");
    let core = Core::new(Some(&d));
    let banks = core.shared.banks();
    assert!(banks.len() >= 5);
    for (i, b) in banks.iter().enumerate() {
        let v = core.shared.bank_value_for_text(&b.label()).unwrap();
        // Bank 0 is "As saved": the n-th bank is value n, and its text reads back as itself.
        assert_eq!(v, (i + 1) as f64, "{}", b.label());
        assert_eq!(core.shared.text(PARAM_BANK, v), b.label());
    }
    assert_eq!(core.shared.bank_value_for_text("no such bank"), None);
}
