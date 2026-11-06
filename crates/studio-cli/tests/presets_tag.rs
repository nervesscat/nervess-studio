//! `nervess presets --tag` finds presets by what they are, across devices.

use assert_cmd::Command;

#[test]
fn tags_filter_presets_across_devices() {
    let out = Command::cargo_bin("nervess")
        .unwrap()
        .args(["presets", "--tag", "bass"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let v: serde_json::Value = serde_json::from_slice(&out).unwrap();
    let all = v.as_array().unwrap();
    assert!(!all.is_empty());
    assert!(all.iter().all(|p| p["tags"]
        .as_array()
        .unwrap()
        .iter()
        .any(|t| t.as_str().unwrap().eq_ignore_ascii_case("bass"))));
    let kinds: std::collections::BTreeSet<&str> =
        all.iter().map(|p| p["kind"].as_str().unwrap()).collect();
    assert!(
        kinds.len() > 1,
        "bass presets of several devices: {kinds:?}"
    );
    let none = Command::cargo_bin("nervess")
        .unwrap()
        .args(["presets", "--tag", "bass", "--tag", "no-such-tag-anywhere"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let none: serde_json::Value = serde_json::from_slice(&none).unwrap();
    assert!(none.as_array().unwrap().is_empty());
}
