//! `nervess image` writes PNGs of a render.

use assert_cmd::Command;

fn nervess() -> Command {
    Command::cargo_bin("nervess").unwrap()
}

#[test]
fn waveform_and_spectrogram_pngs() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("song.nervess");
    nervess()
        .arg("call")
        .arg(&project)
        .arg("create_track")
        .arg(r#"{"instrument": "poly", "notes": "C4:1 G4:1"}"#)
        .arg("--new")
        .assert()
        .success();
    nervess()
        .arg("image")
        .arg(&project)
        .args(["--width", "320", "--height", "120"])
        .assert()
        .success();
    let wave = dir.path().join("song waveform.png");
    let bytes = std::fs::read(&wave).unwrap();
    assert_eq!(&bytes[1..4], b"PNG");
    let spec = dir.path().join("spec.png");
    nervess()
        .arg("image")
        .arg(&project)
        .arg("--spectrogram")
        .arg("-o")
        .arg(&spec)
        .args(["--width", "200", "--height", "100"])
        .assert()
        .success();
    assert!(std::fs::metadata(&spec).unwrap().len() > 100);
    nervess()
        .arg("image")
        .arg(&project)
        .args(["--width", "1"])
        .assert()
        .failure();
}
