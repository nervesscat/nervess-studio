use super::*;

#[test]
fn recipes_have_unique_paths_and_tempo_tagged_loops() {
    let all = recipes::all();
    assert!(all.len() > 100, "{}", all.len());
    let mut paths: Vec<&str> = all.iter().map(|r| r.path.as_str()).collect();
    paths.sort();
    let n = paths.len();
    paths.dedup();
    assert_eq!(paths.len(), n, "duplicate paths");
    for r in &all {
        assert!(!r.tags.is_empty(), "{} has no tags", r.name);
        if r.is_loop {
            assert!(r.bpm.is_some(), "{} loops without a tempo", r.name);
        }
    }
}

#[test]
fn generates_a_library_with_kits_loops_and_presets() {
    let data = std::env::temp_dir().join(format!("studio-library-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&data);
    let progress = Progress::default();
    let t = std::time::Instant::now();
    let m = ensure(&data, &progress).unwrap();
    eprintln!("generated {} samples in {:?}", m.samples.len(), t.elapsed());
    assert_eq!(
        progress.done.load(Ordering::Relaxed),
        progress.total.load(Ordering::Relaxed)
    );
    assert!(m.samples.len() > 100, "{}", m.samples.len());
    assert!(load(&data).is_some(), "the manifest reads back");
    let lib = dir(&data);
    for s in &m.samples {
        let path = Manifest::abs(&lib, s);
        let audio = studio_engine::wav::read(&path).unwrap();
        assert!(audio.len() > 100, "{} is empty", s.path);
        let peak = audio
            .left
            .iter()
            .chain(&audio.right)
            .fold(0.0f32, |m, v| m.max(v.abs()));
        assert!((0.5..=1.0).contains(&peak), "{}: peak {peak}", s.path);
        assert!((audio.seconds() - s.seconds).abs() < 0.01);
        if s.is_loop {
            // A whole number of bars at its tempo.
            let bars = s.seconds * s.bpm.unwrap() / 240.0;
            assert!(
                (bars - bars.round()).abs() < 1e-3,
                "{}: {bars} bars",
                s.path
            );
        } else {
            assert!(s.seconds < 20.0, "{}: {}s", s.path, s.seconds);
        }
    }
    for cat in [
        "Drums",
        "Percussion",
        "Loops",
        "Bass",
        "Stabs",
        "One-Shots",
        "Risers",
        "Impacts",
        "FX",
    ] {
        assert!(m.samples.iter().any(|s| s.category == cat), "no {cat}");
    }
    let kick = |kit: &str| {
        m.samples
            .iter()
            .any(|s| s.kit.as_deref() == Some(kit) && s.tags.iter().any(|t| t == "kick"))
    };
    assert!(kick("808 Classic") && kick("909 House") && kick("707 Dance"));
    for bpm in [90.0, 124.0, 128.0, 140.0, 170.0, 174.0] {
        assert!(
            m.samples.iter().any(|s| s.is_loop && s.bpm == Some(bpm)),
            "no loop at {bpm}"
        );
    }

    // Similar sounds: the other house beat is nearer the 128 BPM house beat than any
    // melodic loop, and another kit's kick is near a kick.
    let index = crate::index::Index::open(&data);
    index.scan();
    let path_of = |name: &str| {
        let r = index.search(&crate::index::Query {
            text: name.into(),
            ..Default::default()
        });
        r.entries.into_iter().find(|e| e.name == name).unwrap().path
    };
    let near = index.similar(&path_of("House Beat 128"), 5).unwrap();
    let names: Vec<&str> = near.iter().map(|(_, e)| e.name.as_str()).collect();
    assert!(
        near.iter().take(3).all(|(_, e)| e.key.is_none()),
        "drum loops first: {names:?}"
    );
    assert!(names.contains(&"House Beat 124"), "{names:?}");
    let kicks = index.similar(&path_of("909 House Kick"), 5).unwrap();
    assert!(
        kicks.iter().take(3).any(|(_, e)| e.name.ends_with("Kick")),
        "{:?}",
        kicks.iter().map(|(_, e)| &e.name).collect::<Vec<_>>()
    );

    // Each kit is a drum sampler preset that loads its folder onto the pads.
    let store = studio_files::presets::PresetStore::new(&data);
    let p = store
        .get_device("synth.drumsampler", &kit_preset_name("909 House"))
        .unwrap();
    let folder = &p.data["kit"];
    let mut ds = studio_synths::create("synth.drumsampler", 48_000.0).unwrap();
    ds.set_data("kit", folder);
    ds.note_on(36, 1.0);
    let (mut l, mut r) = (vec![0.0f32; 4800], vec![0.0f32; 4800]);
    ds.render(&mut l, &mut r);
    assert!(l.iter().any(|s| s.abs() > 0.05), "the kit's kick plays");

    // A second ensure reuses it.
    let again = ensure(&data, &Progress::default()).unwrap();
    assert_eq!(again, m);
    if std::env::var_os("KEEP_LIBRARY").is_none() {
        let _ = std::fs::remove_dir_all(&data);
    }
}

#[test]
fn sweeps_partial_libraries_left_behind() {
    let data = std::env::temp_dir().join(format!("studio-library-sweep-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&data);
    let stale = data.join("library.partial-1");
    std::fs::create_dir_all(stale.join("Drums")).unwrap();
    let keep = data.join("library");
    std::fs::create_dir_all(&keep).unwrap();
    // Anything older than no time at all is stale; the library itself is never touched.
    sweep_partials(&data, std::time::Duration::ZERO);
    assert!(!stale.exists());
    assert!(keep.exists());
    // A young one stays.
    std::fs::create_dir_all(data.join("library.partial-2")).unwrap();
    sweep_partials(&data, std::time::Duration::from_secs(3600));
    assert!(data.join("library.partial-2").exists());
    let _ = std::fs::remove_dir_all(&data);
}

#[cfg(target_os = "linux")]
#[test]
fn the_index_thread_takes_the_idle_scheduling_class() {
    std::thread::spawn(|| {
        crate::index::lower_to_idle_priority();
        // SAFETY: pid 0 is the calling thread.
        let policy = unsafe { libc::sched_getscheduler(0) };
        assert_eq!(policy, libc::SCHED_IDLE);
    })
    .join()
    .unwrap();
}
