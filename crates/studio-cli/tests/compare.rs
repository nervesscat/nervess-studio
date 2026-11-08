//! `nervess compare` between a render and a quieter copy of it.

use assert_cmd::Command;
use predicates::prelude::*;

fn nervess() -> Command {
    Command::cargo_bin("nervess").unwrap()
}

#[test]
fn a_quieter_copy_compares_as_quieter() {
    let dir = tempfile::tempdir().unwrap();
    let song = dir.path().join("song.nervess");
    nervess()
        .arg("call")
        .arg(&song)
        .arg("create_track")
        .arg(r#"{"instrument": "poly", "notes": "C4:2 G4:2"}"#)
        .arg("--new")
        .assert()
        .success();
    let a = dir.path().join("a.wav");
    nervess()
        .arg("render")
        .arg(&song)
        .arg("-o")
        .arg(&a)
        .assert()
        .success();
    let b = dir.path().join("b.flac");
    nervess()
        .arg("convert")
        .arg(&a)
        .arg(&b)
        .args(["--gain", "-6"])
        .assert()
        .success();
    let out = nervess()
        .arg("compare")
        .arg(&a)
        .arg(&b)
        .args(["--format", "json"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let v: serde_json::Value = serde_json::from_slice(&out).unwrap();
    let l = v["loudness_delta_lu"].as_f64().unwrap();
    assert!((l + 6.0).abs() < 0.3, "{v}");
    nervess()
        .arg("compare")
        .arg(&song)
        .arg(&b)
        .assert()
        .success()
        .stdout(predicate::str::contains("quieter").and(predicate::str::contains("| Band |")));
}
