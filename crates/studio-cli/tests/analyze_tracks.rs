//! `nervess analyze song.nervess --tracks`: each track against the mix.

use assert_cmd::Command;
use predicates::prelude::*;

fn nervess() -> Command {
    Command::cargo_bin("nervess").unwrap()
}

#[test]
fn a_loud_track_reads_louder_against_the_mix() {
    let dir = tempfile::tempdir().unwrap();
    let song = dir.path().join("song.nervess");
    nervess()
        .arg("call")
        .arg(&song)
        .args(["--new", "--batch", "-"])
        .write_stdin(
            r#"[{"tool": "create_track", "arguments": {"instrument": "poly", "name": "Loud", "notes": "C4:4"}},
                {"tool": "create_track", "arguments": {"instrument": "poly", "name": "Soft", "notes": "G4:4", "volume_db": -18}}]"#,
        )
        .assert()
        .success();
    let out = nervess()
        .arg("analyze")
        .arg(&song)
        .arg("--tracks")
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let v: serde_json::Value = serde_json::from_slice(&out).unwrap();
    let t = v["tracks"].as_array().unwrap();
    assert_eq!(t.len(), 2, "{v}");
    let (loud, soft) = (
        t[0]["relative_lu"].as_f64().unwrap(),
        t[1]["relative_lu"].as_f64().unwrap(),
    );
    assert!(loud > soft + 10.0, "{loud} vs {soft}");
    nervess()
        .arg("analyze")
        .arg(&song)
        .args(["--tracks", "--format", "md"])
        .assert()
        .success()
        .stdout(predicate::str::contains("## Tracks").and(predicate::str::contains("| Soft |")));
}
