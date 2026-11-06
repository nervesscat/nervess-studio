//! Shell completions and man pages are generated from the command definitions.

use assert_cmd::Command;
use predicates::prelude::*;

fn nervess() -> Command {
    Command::cargo_bin("nervess").unwrap()
}

#[test]
fn completions_know_the_subcommands() {
    for shell in ["bash", "zsh", "fish", "powershell"] {
        nervess()
            .args(["completions", shell])
            .assert()
            .success()
            .stdout(predicate::str::contains("render").and(predicate::str::contains("validate")));
    }
    nervess().args(["completions", "tcsh"]).assert().failure();
}

#[test]
fn man_pages_are_written_per_subcommand() {
    let dir = tempfile::tempdir().unwrap();
    nervess().arg("man").arg(dir.path()).assert().success();
    let main = std::fs::read_to_string(dir.path().join("nervess.1")).unwrap();
    assert!(main.contains(".TH nervess"), "{main}");
    assert!(dir.path().join("nervess-render.1").exists());
}
