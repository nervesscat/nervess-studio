//! A project folder copied between Linux and Windows opens with its audio.
//!
//! `fixtures/cross-platform/` holds the same two-clip project as each system saves it:
//! `saved-on-windows.nervess` has CRLF line endings, a `samples\drums\loop.wav` relative source
//! and a `C:\Users\...` absolute one; `saved-on-linux.nervess` has `/` and `/home/...`. Each is
//! copied into a fresh folder next to its samples, as if the folder had been moved to this
//! machine, and must open, find both samples (the relative one where it says, the absolute one
//! by its trailing folders under the project) and play them, on Linux and on Windows alike.

use std::path::{Path, PathBuf};
use studio_core::{ClipContent, Project};
use studio_files::bounce::{bounce, write_wav, BitDepth, BounceOptions};
use studio_files::project;

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/cross-platform")
        .join(name)
}

/// A fresh folder with the fixture as `song.nervess` and both samples where the project
/// folder on the other machine had them.
fn moved_folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "studio-xplat-{}-{}",
        name.trim_end_matches(".nervess"),
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("samples").join("drums")).unwrap();
    std::fs::copy(fixture(name), dir.join("song.nervess")).unwrap();
    let wave: Vec<f32> = (0..96_000)
        .map(|i| if (i / 60) % 2 == 0 { 0.5 } else { -0.5 })
        .collect();
    let sample = studio_engine::Stereo {
        sample_rate: 48_000,
        left: wave.clone(),
        right: wave,
    };
    for at in [
        dir.join("samples").join("drums").join("loop.wav"),
        dir.join("samples").join("hit.wav"),
    ] {
        write_wav(&at, &sample, BitDepth::Int16).unwrap();
    }
    dir
}

fn sources(p: &Project) -> Vec<&str> {
    p.clips
        .iter()
        .filter_map(|c| match &c.content {
            ClipContent::Audio { source, .. } => Some(source.as_str()),
            _ => None,
        })
        .collect()
}

/// The peak (dBFS) of the mix between two beats.
fn peak(p: &Project, dir: &Path, from: f64, to: f64) -> f32 {
    let opts = BounceOptions {
        from_beats: from,
        to_beats: Some(to),
        sample_dir: Some(dir.to_path_buf()),
        ..Default::default()
    };
    let out = bounce(p, &dir.join(format!("check-{from}.wav")), &opts).unwrap();
    out[0].analysis.peak_db
}

fn opens_and_plays(name: &str, expected_sources: [&str; 2]) {
    let dir = moved_folder(name);
    let path = dir.join("song.nervess");
    let p = project::open(&path).unwrap_or_else(|e| panic!("{name}: {e}"));
    assert_eq!(p.name, "Moved Between Machines");
    assert_eq!(sources(&p), expected_sources, "sources are kept as written");

    // Both samples are found: the relative one in the folder, the absolute one by its tail.
    let mut samples = studio_engine::SampleCache::new();
    samples.set_base_dir(Some(dir.clone()));
    for s in expected_sources {
        let at = samples.resolve(s);
        assert!(at.is_file(), "{name}: {s} -> {}", at.display());
        assert!(samples.get(s).is_some(), "{name}: {s} decodes");
    }
    assert!(peak(&p, &dir, 0.0, 2.0) > -12.0, "{name}: the loop plays");
    assert!(peak(&p, &dir, 2.0, 4.0) > -12.0, "{name}: the hit plays");

    // Saved here it opens as the same project, sources untouched.
    let resaved = dir.join("resaved.nervess");
    project::save(&resaved, &p).unwrap();
    let again = project::open(&resaved).unwrap();
    assert_eq!(project::to_json(&again), project::to_json(&p));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_project_saved_on_windows_opens_here_with_its_audio() {
    let text = std::fs::read(fixture("saved-on-windows.nervess")).unwrap();
    assert!(
        text.windows(2).any(|w| w == b"\r\n"),
        "the fixture keeps its CRLF line endings (see its .gitattributes)"
    );
    opens_and_plays(
        "saved-on-windows.nervess",
        [
            r"samples\drums\loop.wav",
            r"C:\Users\me\Music\Moved\samples\hit.wav",
        ],
    );
}

#[test]
fn a_project_saved_on_linux_opens_here_with_its_audio() {
    opens_and_plays(
        "saved-on-linux.nervess",
        [
            "samples/drums/loop.wav",
            "/home/me/Music/Moved/samples/hit.wav",
        ],
    );
}
