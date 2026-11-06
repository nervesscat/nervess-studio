//! `nervess play` refuses what it cannot play before it opens the audio device.

use assert_cmd::Command;
use predicates::prelude::*;

fn nervess() -> Command {
    Command::cargo_bin("nervess").unwrap()
}

#[test]
fn play_refuses_missing_sections_and_files() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("song.nervess");
    nervess().arg("new").arg(&project).assert().success();
    nervess()
        .arg("play")
        .arg(&project)
        .args(["--section", "chorus"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("no section"));
    nervess()
        .arg("play")
        .arg(dir.path().join("missing.nervess"))
        .assert()
        .failure();
    // An empty project with no range has nothing to play (with or without an audio device).
    nervess()
        .arg("play")
        .arg(&project)
        .args(["--tail", "0"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("nothing to play").or(predicate::str::contains("audio")));
}
