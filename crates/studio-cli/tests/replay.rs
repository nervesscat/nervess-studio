//! `nervess replay` rebuilds what `nervess run --log` did.

use assert_cmd::Command;

fn nervess() -> Command {
    Command::cargo_bin("nervess").unwrap()
}

#[test]
fn a_logged_run_replays_to_the_same_project() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("song.nervess");
    let log = dir.path().join("actions.jsonl");
    nervess()
        .arg("run")
        .arg(&project)
        .arg("-")
        .arg("--new")
        .arg("--log")
        .arg(&log)
        .write_stdin(
            r#"[{"type":"add_track","name":"Lead","kind":"instrument"},
                {"type":"set_instrument","track":"$0","kind":"synth.poly"},
                {"type":"add_midi_clip","track":"$0","start":0,"length":4}]"#,
        )
        .assert()
        .success();
    let out = dir.path().join("replayed.nervess");
    let r = nervess()
        .arg("replay")
        .arg(&log)
        .arg("-o")
        .arg(&out)
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let r: serde_json::Value = serde_json::from_slice(&r).unwrap();
    assert_eq!(r["replay"]["tracks"], 1, "{r}");
    assert_eq!(r["replay"]["drift"], 0, "{r}");
    nervess()
        .arg("diff")
        .arg(&project)
        .arg(&out)
        .assert()
        .code(0);
    // It does not overwrite without --force.
    nervess()
        .arg("replay")
        .arg(&log)
        .arg("-o")
        .arg(&out)
        .assert()
        .failure();
}
