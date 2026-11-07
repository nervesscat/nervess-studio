//! `nervess diff --stat`: just the counts.

use assert_cmd::Command;

fn nervess() -> Command {
    Command::cargo_bin("nervess").unwrap()
}

#[test]
fn stat_counts_the_changes() {
    let dir = tempfile::tempdir().unwrap();
    let (a, b) = (dir.path().join("a.nervess"), dir.path().join("b.nervess"));
    nervess().arg("new").arg(&a).assert().success();
    nervess()
        .arg("run")
        .arg(&a)
        .arg("-")
        .arg("-o")
        .arg(&b)
        .write_stdin(
            r#"[{"type":"set_tempo","bpm":100},{"type":"add_track","name":"X","kind":"audio"}]"#,
        )
        .assert()
        .success();
    nervess()
        .arg("diff")
        .arg(&a)
        .arg(&b)
        .arg("--stat")
        .assert()
        .code(1)
        .stdout("1 added, 0 removed, 1 changed\n");
    nervess()
        .arg("diff")
        .arg(&a)
        .arg(&a)
        .arg("--stat")
        .assert()
        .code(0)
        .stdout("0 added, 0 removed, 0 changed\n");
}
