//! `nervess analyze` over several files and folders, with delivery checks.

use assert_cmd::Command;
use predicates::prelude::*;
use serde_json::Value;

fn nervess() -> Command {
    Command::cargo_bin("nervess").unwrap()
}

/// Renders a one-track song to `<dir>/mix.wav` (at -16 LUFS) and its stem.
fn rendered(dir: &std::path::Path) -> std::path::PathBuf {
    let project = dir.join("song.nervess");
    nervess()
        .arg("call")
        .arg(&project)
        .arg("create_track")
        .arg(r#"{"instrument": "poly", "notes": "C4:1 E4:1 G4:2"}"#)
        .arg("--new")
        .assert()
        .success();
    let mix = dir.join("mix.wav");
    nervess()
        .arg("render")
        .arg(&project)
        .arg("-o")
        .arg(&mix)
        .args(["--lufs", "-16", "--stems", "--tail", "0.5"])
        .assert()
        .success();
    mix
}

#[test]
fn checks_pass_and_fail_with_exit_codes() {
    let dir = tempfile::tempdir().unwrap();
    let mix = rendered(dir.path());
    let out = nervess()
        .arg("analyze")
        .arg(&mix)
        .args(["--lufs", "-16", "--max-true-peak", "-1", "--no-clip"])
        .assert()
        .code(0)
        .get_output()
        .stdout
        .clone();
    let v: Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(v["pass"], true, "{v}");
    assert_eq!(v["checks"].as_array().unwrap().len(), 3);

    nervess()
        .arg("analyze")
        .arg(&mix)
        .args(["--lufs", "-9", "--tolerance", "0.5", "--format", "md"])
        .assert()
        .code(1)
        .stdout(predicate::str::contains("FAIL (loudness"));
}

#[test]
fn folders_expand_to_their_audio_files() {
    let dir = tempfile::tempdir().unwrap();
    let mix = rendered(dir.path());
    let stems = dir.path().join("mix stems");
    let out = nervess()
        .arg("analyze")
        .arg(&mix)
        .arg(&stems)
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let v: Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(v.as_array().unwrap().len(), 2, "{v}");
    nervess()
        .arg("analyze")
        .arg(&mix)
        .arg(&stems)
        .args(["--format", "md"])
        .assert()
        .success()
        .stdout(predicate::str::contains("| File | LUFS | LRA |"));
    let empty = dir.path().join("empty");
    std::fs::create_dir(&empty).unwrap();
    nervess().arg("analyze").arg(&empty).assert().failure();
}
