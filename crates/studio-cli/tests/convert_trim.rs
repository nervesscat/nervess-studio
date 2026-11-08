//! `nervess convert --trim` cuts a render's silent tail.

use assert_cmd::Command;

fn nervess() -> Command {
    Command::cargo_bin("nervess").unwrap()
}

#[test]
fn trim_shortens_a_render_with_a_long_tail() {
    let dir = tempfile::tempdir().unwrap();
    let song = dir.path().join("song.nervess");
    nervess()
        .arg("call")
        .arg(&song)
        .arg("create_track")
        .arg(r#"{"instrument": "poly", "notes": "C4:0.5"}"#)
        .arg("--new")
        .assert()
        .success();
    let wav = dir.path().join("long.wav");
    nervess()
        .arg("render")
        .arg(&song)
        .arg("-o")
        .arg(&wav)
        .args(["--to", "16"])
        .assert()
        .success();
    let out = nervess()
        .arg("convert")
        .arg(&wav)
        .arg(dir.path().join("short.wav"))
        .arg("--trim")
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let v: serde_json::Value = serde_json::from_slice(&out).unwrap();
    let secs = v["seconds"].as_f64().unwrap();
    assert!(
        secs < 7.0 && secs > 0.2,
        "8 s of render, most of it silence: {v}"
    );
}
