//! `nervess mcp-config` prints a working registration for MCP clients.

use assert_cmd::Command;
use predicates::prelude::*;

#[test]
fn json_and_claude_forms_point_at_this_binary() {
    let out = Command::cargo_bin("nervess")
        .unwrap()
        .args(["mcp-config", "--no-audio"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let v: serde_json::Value = serde_json::from_slice(&out).unwrap();
    let server = &v["mcpServers"]["nervess-studio"];
    let exe = server["command"].as_str().unwrap();
    assert!(std::path::Path::new(exe).is_absolute(), "{exe}");
    assert_eq!(server["args"], serde_json::json!(["mcp", "--no-audio"]));
    Command::cargo_bin("nervess")
        .unwrap()
        .args(["mcp-config", "--for", "claude", "--name", "studio"])
        .assert()
        .success()
        .stdout(
            predicate::str::starts_with("claude mcp add studio -- ")
                .and(predicate::str::ends_with(" mcp\n")),
        );
}

/// `--install` runs `claude mcp add --scope user` with this binary, found on PATH.
#[cfg(unix)]
#[test]
fn install_runs_claude_mcp_add_for_every_project() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("argv.txt");
    let fake = dir.path().join("claude");
    std::fs::write(
        &fake,
        format!("#!/bin/sh\nprintf '%s\\n' \"$@\" > '{}'\n", log.display()),
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    Command::cargo_bin("nervess")
        .unwrap()
        .env("PATH", dir.path())
        .args(["mcp-config", "--install", "--name", "studio", "--no-audio"])
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "Registered `studio` with Claude Code",
        ));
    let argv = std::fs::read_to_string(&log).unwrap();
    let words: Vec<&str> = argv.lines().collect();
    assert_eq!(
        &words[..6],
        ["mcp", "add", "--scope", "user", "studio", "--"]
    );
    assert!(std::path::Path::new(words[6]).is_absolute(), "{argv}");
    assert_eq!(&words[7..], ["mcp", "--no-audio"]);
}

/// Without the claude CLI, nothing is registered and the command to run is the error.
#[test]
fn install_without_claude_says_what_to_run() {
    let dir = tempfile::tempdir().unwrap();
    Command::cargo_bin("nervess")
        .unwrap()
        .env("PATH", dir.path())
        .args(["mcp-config", "--install", "--name", "studio"])
        .assert()
        .failure()
        .stderr(
            predicate::str::contains("the claude CLI is not on PATH").and(
                predicate::str::contains("claude mcp add --scope user studio --"),
            ),
        );
}

#[test]
fn install_and_the_json_form_do_not_mix() {
    Command::cargo_bin("nervess")
        .unwrap()
        .args(["mcp-config", "--install", "--for", "json"])
        .assert()
        .failure();
}
