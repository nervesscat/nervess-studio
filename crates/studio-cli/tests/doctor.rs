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
    let rt = &v["realtime"]["system"];
    assert!(rt["possible"].is_boolean(), "{v}");
    assert_eq!(rt["possible"] == true, rt.get("advice").is_none(), "{v}");
    assert!(v["realtime"]["audio_thread"].is_null(), "{v}");
    Command::cargo_bin("nervess")
        .unwrap()
        .args(["doctor", "--no-audio", "--data"])
        .arg(dir.path())
        .assert()
        .success()
        .stdout(
            predicate::str::contains("- Audio: not checked")
                .and(predicate::str::contains("Devices:"))
                .and(predicate::str::contains(
                    "- Realtime: audio thread not checked",
                )),
        );
}
