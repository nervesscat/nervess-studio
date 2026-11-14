//! Kills a process while it saves, again and again, and checks the project file always opens as
//! one whole version: never empty, never half-written, never a mix.
//!
//! The test runs this same test binary as a child that saves two large projects in turn as fast
//! as it can (`saver_child`, which only does anything when the parent asks it to), kills it at
//! moments spread over its writes, and opens what is left.

use std::path::{Path, PathBuf};
use std::process::{Command as Process, Stdio};
use std::time::{Duration, Instant};
use studio_core::*;
use studio_files::{atomic, project};

const PATH_VAR: &str = "NERVESS_KILL_MID_SAVE_PATH";

/// A project big enough that a save takes a while (a few MB of JSON).
fn big(name: &str, pitch: u8) -> Project {
    let mut p = Project {
        name: name.into(),
        ..Project::default()
    };
    for t in 0..24 {
        let track = apply(
            &mut p,
            &Command::AddTrack {
                name: format!("Track {t}"),
                kind: TrackKind::Instrument,
                color: None,
                index: None,
            },
        )
        .unwrap()
        .created[0];
        let clip = apply(
            &mut p,
            &Command::AddMidiClip {
                track,
                start: 0.0,
                length: 256.0,
                name: None,
            },
        )
        .unwrap()
        .created[0];
        let notes = (0..400)
            .map(|i| NoteSpec {
                pitch: pitch + (i % 12) as u8,
                start: i as f64 * 0.5,
                length: 0.25,
                velocity: 0.5 + (i % 7) as f32 / 20.0,
            })
            .collect();
        apply(&mut p, &Command::AddNotes { clip, notes }).unwrap();
    }
    p
}

/// The child: saves the two versions in turn until it is killed.
#[test]
#[ignore = "run by kill_mid_save_never_leaves_a_broken_file"]
// Saves until the parent kills it, so the unbounded loop is the point.
#[allow(clippy::for_unbounded_range)]
fn saver_child() {
    let Some(path) = std::env::var_os(PATH_VAR) else {
        return;
    };
    let path = PathBuf::from(path);
    let versions = [big("A", 40), big("B", 60)];
    for i in 0.. {
        project::save(&path, &versions[i % 2]).unwrap();
    }
}

fn spawn_saver(path: &Path) -> std::process::Child {
    Process::new(std::env::current_exe().unwrap())
        .args([
            "saver_child",
            "--exact",
            "--ignored",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(PATH_VAR, path)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap()
}

#[test]
fn kill_mid_save_never_leaves_a_broken_file() {
    let dir = std::env::temp_dir().join(format!("nervess-kill-mid-save-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("song.nervess");
    let versions = [big("A", 40), big("B", 60)];
    let size = project::to_json(&versions[0]).len();
    assert!(
        size > 1_000_000,
        "a save should take a while ({size} bytes)"
    );

    let mut seen = [0; 2];
    for round in 0..12u64 {
        let mut child = spawn_saver(&path);
        // The first round waits for a file to exist; later ones kill at moments spread over a
        // save (a few to some tens of milliseconds in).
        if round == 0 {
            let start = Instant::now();
            while !path.exists() {
                assert!(
                    start.elapsed() < Duration::from_secs(60),
                    "the saver never saved"
                );
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        std::thread::sleep(Duration::from_millis(150 + round * 37 % 90));
        child.kill().unwrap();
        child.wait().unwrap();

        let p = project::open(&path)
            .unwrap_or_else(|e| panic!("round {round}: the file does not open: {e}"));
        let which = versions
            .iter()
            .position(|v| *v == p)
            .unwrap_or_else(|| panic!("round {round}: the file is neither version"));
        seen[which] += 1;
    }
    // Both versions were caught, so the kills did land at different points of the loop.
    assert!(seen[0] > 0 && seen[1] > 0, "{seen:?}");

    // Every backup kept on the way is whole too.
    for b in project::backups(&path) {
        let p = project::open(&b.path).unwrap_or_else(|e| panic!("backup {}: {e}", b.name));
        assert!(
            versions.contains(&p),
            "backup {} is neither version",
            b.name
        );
    }
    // What a kill can leave is only temporary files next to it, which are never the project.
    for tmp in atomic::leftovers(&path) {
        assert_ne!(tmp, path);
    }
    let left = atomic::leftovers(&path).len();
    assert_eq!(atomic::clean_leftovers(&path, Duration::ZERO), left);
    assert!(atomic::leftovers(&path).is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}
