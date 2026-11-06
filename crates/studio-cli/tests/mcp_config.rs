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
