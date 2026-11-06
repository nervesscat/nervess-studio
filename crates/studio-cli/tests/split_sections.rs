//! `nervess render --split-sections`: one file per marker section.

use assert_cmd::Command;
use predicates::prelude::*;
use serde_json::Value;

fn nervess() -> Command {
    Command::cargo_bin("nervess").unwrap()
}

#[test]
fn each_section_gets_its_own_file_at_the_songs_gain() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("song.nervess");
    nervess()
        .arg("run")
        .arg(&project)
        .arg("-")
        .arg("--new")
        .write_stdin(
            r#"[
          {"type": "set_tempo", "bpm": 240},
          {"type": "add_track", "name": "Lead", "kind": "instrument"},
          {"type": "set_instrument", "track": "$1", "kind": "synth.poly"},
          {"type": "add_midi_clip", "track": "$1", "start": 0, "length": 8},
          {"type": "add_notes", "clip": "$3", "notes": [
            {"pitch": 60, "start": 0, "length": 4, "velocity": 0.3},
            {"pitch": 67, "start": 4, "length": 4, "velocity": 1.0}
          ]},
          {"type": "add_marker", "beat": 0, "name": "Verse"},
          {"type": "add_marker", "beat": 4, "name": "Chorus"}
        ]"#,
        )
        .assert()
        .success();
    nervess()
        .arg("render")
        .arg(&project)
        .arg("--split-sections")
        .arg("-o")
        .arg(dir.path().join("song.flac"))
        .assert()
        .success();
    let out = nervess()
        .arg("render")
        .arg(&project)
        .args(["--split-sections", "--lufs", "-18", "--stems"])
        .arg("-o")
        .arg(dir.path().join("song.wav"))
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let v: Value = serde_json::from_slice(&out).unwrap();
    let s = v["sections"].as_array().unwrap();
    assert_eq!(s.len(), 2, "{v}");
    assert_eq!(s[0]["section"], "Verse");
    assert_eq!(s[1]["from_beats"], 4.0);
    assert_eq!(s[0]["gain_db"], s[1]["gain_db"], "one gain for the song");
    assert!(dir.path().join("song 01 Verse.wav").exists());
    assert!(dir.path().join("song 02 Chorus.flac").exists());
    assert!(dir
        .path()
        .join("song 02 Chorus stems")
        .join("01 Lead.wav")
        .exists());

    let empty = dir.path().join("empty.nervess");
    nervess().arg("new").arg(&empty).assert().success();
    nervess()
        .arg("render")
        .arg(&empty)
        .arg("--split-sections")
        .assert()
        .failure()
        .stderr(predicate::str::contains("no sections"));
}
