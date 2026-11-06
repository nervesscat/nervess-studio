//! The demo songs under `demos/` (made through the MCP) as an end-to-end regression test: each
//! project file still opens, renders, and is neither silent, clipping, nor silent in any of its
//! sections.

use std::path::{Path, PathBuf};
use studio_engine::analysis::analyze;

fn demo_files() -> Vec<PathBuf> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../demos");
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .flatten()
        .filter(|e| e.path().is_dir())
        .flat_map(|e| std::fs::read_dir(e.path()).into_iter().flatten().flatten())
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "nervess"))
        .collect();
    files.sort();
    files
}

#[test]
fn every_demo_renders_neither_silent_nor_clipping() {
    let files = demo_files();
    assert!(files.len() >= 5, "expected the five demos, found {files:?}");
    // One thread per demo: each is a couple of minutes of audio, slow in a debug build.
    std::thread::scope(|s| {
        for path in &files {
            s.spawn(move || check(path));
        }
    });
}

fn check(path: &Path) {
    let name = path.file_stem().unwrap().to_string_lossy().to_string();
    let project = studio_files::project::open(path).unwrap_or_else(|e| panic!("{name}: {e}"));
    let audio = studio_engine::render(&project, 48_000, 0.0, None);
    let a = analyze(&audio);
    assert!(a.seconds > 60.0, "{name}: only {:.1} s long", a.seconds);
    assert!(
        a.rms_db > -30.0,
        "{name}: nearly silent, RMS {:.1} dB",
        a.rms_db
    );
    assert!(a.peak_db < 0.0, "{name}: peaks at {:.2} dBFS", a.peak_db);
    assert_eq!(a.clipped_samples, 0, "{name}: clipped samples");
    // No section (marker to marker) goes silent: catches dropped notes and dead devices.
    let mut starts: Vec<(f64, &str)> = project
        .markers
        .iter()
        .map(|m| (m.beat, m.name.as_str()))
        .collect();
    starts.sort_by(|a, b| a.0.total_cmp(&b.0));
    let end = project.length_beats();
    for (i, &(beat, section)) in starts.iter().enumerate() {
        let next = starts.get(i + 1).map_or(end, |s| s.0);
        let from = (project.beats_to_seconds(beat) * 48_000.0) as usize;
        let to = ((project.beats_to_seconds(next) * 48_000.0) as usize).min(audio.left.len());
        let quiet = audio.left[from..to]
            .chunks(48_000)
            .position(|c| c.iter().all(|x| x.abs() < 1e-3));
        assert!(
            quiet.is_none(),
            "{name}: section {section} silent around {:.0} s",
            from as f64 / 48_000.0 + quiet.unwrap() as f64
        );
    }
}
