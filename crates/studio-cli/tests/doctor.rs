//! `nervess doctor` reports the install.

use assert_cmd::Command;
use predicates::prelude::*;

#[test]
fn doctor_reports_the_data_folder_and_catalogue() {
    let dir = tempfile::tempdir().unwrap();
    let out = Command::cargo_bin("nervess")
        .unwrap()
        .args(["doctor", "--no-audio", "--format", "json", "--data"])
        .arg(dir.path())
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let v: serde_json::Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(v["data"]["writable"], true, "{v}");
    assert!(v["devices"]["instruments"].as_u64().unwrap() > 0);
    assert!(v["mcp_tools"].as_u64().unwrap() > 10);
    assert_eq!(
        v["plugins"].as_array().unwrap().len(),
        3,
        "CLAP, VST3 and LV2"
    );
    Command::cargo_bin("nervess")
        .unwrap()
        .args(["doctor", "--no-audio", "--data"])
        .arg(dir.path())
        .assert()
        .success()
        .stdout(
            predicate::str::contains("- Audio: not checked")
                .and(predicate::str::contains("Devices:")),
        );
}
