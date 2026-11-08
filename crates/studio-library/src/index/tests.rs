use super::*;

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("studio-index-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Two bars of noise bursts on the beat at `bpm`.
fn write_loop(path: &Path, bpm: f64) {
    let rate = 44_100u32;
    let seconds = 8.0 * 60.0 / bpm;
    let n = (seconds * rate as f64) as usize;
    let period = (60.0 / bpm * rate as f64) as usize;
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: rate,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut w = hound::WavWriter::create(path, spec).unwrap();
    let mut seed = 3u32;
    for i in 0..n {
        let j = i % period;
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let noise = (seed >> 9) as f32 / (1 << 23) as f32 - 1.0;
        let s = noise * (-(j as f32) / 300.0).exp() * 0.8;
        w.write_sample((s * 32767.0) as i16).unwrap();
    }
    w.finalize().unwrap();
}

#[test]
fn indexes_a_place_searches_and_follows_changes() {
    let data = tmp("data");
    let music = tmp("music");
    std::fs::create_dir_all(music.join("Breaks")).unwrap();
    write_loop(&music.join("Breaks/dusty groove.wav"), 100.0);
    write_loop(&music.join("Kick Am.wav"), 120.0);
    let mut project = studio_core::Project::default();
    use studio_core::{apply, Command, NoteSpec, TrackKind};
    let add = Command::AddTrack {
        name: "Keys".into(),
        kind: TrackKind::Instrument,
        color: None,
        index: None,
    };
    let track = apply(&mut project, &add).unwrap().created[0];
    let clip = apply(
        &mut project,
        &Command::AddMidiClip {
            track,
            start: 0.0,
            length: 8.0,
            name: None,
        },
    )
    .unwrap()
    .created[0];
    let notes = vec![NoteSpec {
        pitch: 60,
        start: 0.0,
        length: 1.0,
        velocity: 0.8,
    }];
    apply(&mut project, &Command::AddNotes { clip, notes }).unwrap();
    std::fs::write(
        music.join("tune.mid"),
        studio_files::midi::export(&project, None),
    )
    .unwrap();

    let index = Index::open(&data);
    assert_eq!(index.places().len(), 2, "library and imported");
    let place = index.add_place(&music, Some("Music")).unwrap();
    assert!(index.add_place(&music, None).is_err(), "already a place");
    index.scan();

    let all = index.search(&Query::default());
    assert_eq!(
        all.total,
        3,
        "{:?}",
        all.entries.iter().map(|e| &e.rel).collect::<Vec<_>>()
    );
    let groove = index.search(&Query {
        text: "dusty".into(),
        ..Default::default()
    });
    let g = &groove.entries[0];
    assert_eq!(
        (g.place.as_str(), g.rel.as_str()),
        ("Music", "Breaks/dusty groove.wav")
    );
    assert_eq!(g.category, "Breaks");
    assert!(
        g.is_loop && (g.bpm.unwrap() - 100.0).abs() < 0.1,
        "{:?}",
        g.bpm
    );
    assert!(g.tags.contains(&"dusty".to_string()));
    let fast = index.search(&Query {
        bpm_min: Some(110.0),
        kind: Some(FileKind::Audio),
        ..Default::default()
    });
    assert_eq!(
        fast.entries
            .iter()
            .map(|e| e.name.as_str())
            .collect::<Vec<_>>(),
        ["Kick Am"]
    );
    let am = index.search(&Query {
        key: Some("A minor".into()),
        ..Default::default()
    });
    assert_eq!(am.total, 1);
    let midi = index.search(&Query {
        kind: Some(FileKind::Midi),
        ..Default::default()
    });
    assert_eq!(midi.entries[0].name, "tune");
    assert_eq!(
        index
            .search(&Query {
                folder: Some("Breaks".into()),
                ..Default::default()
            })
            .total,
        1
    );
    assert_eq!(
        index
            .search(&Query {
                tags: vec!["kick".into()],
                ..Default::default()
            })
            .total,
        1
    );

    // The user's own tags: searchable, counted, kept across rescans.
    let tags = index
        .set_user_tags(
            &g.path,
            &[" Dusty ".into(), "keeper".into(), "keeper".into()],
        )
        .unwrap();
    assert_eq!(tags, ["dusty", "keeper"]);
    assert_eq!(
        index
            .search(&Query {
                tags: vec!["keeper".into()],
                ..Default::default()
            })
            .total,
        1
    );
    assert_eq!(
        index
            .search(&Query {
                text: "keeper".into(),
                ..Default::default()
            })
            .total,
        1
    );
    assert!(index.tags().iter().any(|(t, n)| t == "keeper" && *n == 1));
    assert!(index.set_user_tags(Path::new("/nope.wav"), &[]).is_err());

    // Similar sounds: the other loop is nearer the groove than the keyed hit is.
    std::fs::copy(
        music.join("Breaks/dusty groove.wav"),
        music.join("Breaks/dusty copy.wav"),
    )
    .unwrap();
    index.scan();
    let near = index.similar(&g.path, 5).unwrap();
    assert_eq!(
        near[0].1.name,
        "dusty copy",
        "{:?}",
        near.iter().map(|(d, e)| (d, &e.name)).collect::<Vec<_>>()
    );
    assert!(near[0].0 < near.last().unwrap().0);
    assert!(index.similar(Path::new("/nope.wav"), 5).is_none());
    std::fs::remove_file(music.join("Breaks/dusty copy.wav")).unwrap();
    index.scan();

    // Favourites and recent.
    index.set_favourite(&g.path, true).unwrap();
    assert_eq!(
        index
            .search(&Query {
                favourites: true,
                ..Default::default()
            })
            .total,
        1
    );
    index.touch_recent(&g.path).unwrap();
    index.touch_recent(&music.join("Kick Am.wav")).unwrap();
    index.touch_recent(&g.path).unwrap();
    let recent: Vec<String> = index.recent().into_iter().map(|e| e.name).collect();
    assert_eq!(recent, ["dusty groove", "Kick Am"]);
    // Taste: what shares the favourite's and recent files' tags comes first.
    let taste = index.search(&Query {
        sort: Some("taste".into()),
        ..Default::default()
    });
    assert_eq!(taste.entries[0].name, "dusty groove");
    assert!(index.taste_weights().get("dusty").copied().unwrap_or(0.0) > 0.0);
    assert_eq!(index.locate(&g.path).unwrap().1, "Breaks/dusty groove.wav");

    // A file removed and another added: the folders' times change and the watcher catches up.
    std::thread::sleep(Duration::from_millis(1100));
    std::fs::remove_file(music.join("Kick Am.wav")).unwrap();
    write_loop(&music.join("Breaks/new break 90 BPM.wav"), 90.0);
    assert!(index.refresh_changed());
    let names: Vec<String> = index
        .search(&Query::default())
        .entries
        .into_iter()
        .map(|e| e.name)
        .collect();
    assert_eq!(names, ["dusty groove", "new break 90 BPM", "tune"]);
    assert!(!index.refresh_changed(), "nothing changed since");

    // The cache brings it all back on the next start, without a scan.
    let again = Index::open(&data);
    assert_eq!(again.search(&Query::default()).total, 3);
    again.scan();
    assert_eq!(
        again
            .search(&Query {
                tags: vec!["keeper".into()],
                ..Default::default()
            })
            .total,
        1,
        "user tags survive a rescan"
    );
    assert_eq!(again.places().last().unwrap(), &place);
    again.remove_place("Music").unwrap();
    assert_eq!(again.search(&Query::default()).total, 0);
    assert!(again.remove_place("Library").is_err());
    let _ = std::fs::remove_dir_all(&data);
    let _ = std::fs::remove_dir_all(&music);
}

#[test]
fn library_samples_keep_their_manifest_tags() {
    let data = tmp("lib");
    let lib = crate::dir(&data);
    std::fs::create_dir_all(lib.join("Loops")).unwrap();
    write_loop(&lib.join("Loops/x.wav"), 128.0);
    let m = crate::Manifest {
        version: crate::VERSION,
        samples: vec![crate::LibrarySample {
            path: "Loops/x.wav".into(),
            name: "House Beat 128".into(),
            category: "Loops".into(),
            tags: vec!["house".into(), "909".into()],
            bpm: Some(128.0),
            key: None,
            seconds: 3.75,
            is_loop: true,
            kit: None,
        }],
        kits: vec![],
    };
    std::fs::write(lib.join(crate::MANIFEST), serde_json::to_vec(&m).unwrap()).unwrap();
    let index = Index::open(&data);
    index.scan();
    let r = index.search(&Query {
        text: "909".into(),
        place: Some("Library".into()),
        ..Default::default()
    });
    assert_eq!(r.total, 1);
    let e = &r.entries[0];
    assert_eq!(
        (e.name.as_str(), e.bpm, e.category.as_str()),
        ("House Beat 128", Some(128.0), "Loops")
    );
    assert!(index.tags().iter().any(|(t, n)| t == "house" && *n == 1));
    let _ = std::fs::remove_dir_all(&data);
}

#[test]
fn scans_many_files_on_several_threads() {
    let data = tmp("many-data");
    let music = tmp("many");
    for i in 0..40 {
        let dir = music.join(format!("pack {}", i % 4));
        std::fs::create_dir_all(&dir).unwrap();
        write_loop(&dir.join(format!("hit {i:02}.wav")), 90.0 + i as f64);
    }
    let index = Index::open(&data);
    index.add_place(&music, Some("Many")).unwrap();
    index.scan();
    let all = index.search(&Query {
        place: Some("Many".into()),
        limit: Some(100),
        ..Default::default()
    });
    assert_eq!(all.total, 40);
    assert!(all
        .entries
        .iter()
        .all(|e| e.sound.is_some() && e.seconds > 0.0));
    let st = index.status();
    assert_eq!(
        (st.analysing_done, st.analysing_total, st.scanning),
        (0, 0, false)
    );
    // Nothing changed: a second scan analyses nothing and keeps the revision.
    let rev = index.status().revision;
    index.scan();
    assert_eq!(index.status().revision, rev);
    let _ = std::fs::remove_dir_all(&data);
    let _ = std::fs::remove_dir_all(&music);
}
