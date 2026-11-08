//! `nervess recover` lists the unsaved work in a data dir, saves one to a file, discards one.

use assert_cmd::Command;
use studio_core::Project;
use studio_files::project;

fn nervess() -> Command {
    Command::cargo_bin("nervess").unwrap()
}

#[test]
fn unsaved_work_is_listed_saved_and_discarded() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    let lost = Project {
        name: "Lost Idea".into(),
        tempo_bpm: 97.0,
        ..Project::default()
    };
    let other = Project {
        name: "Other".into(),
        ..Project::default()
    };
    project::autosave(&data, None, &lost).unwrap();
    project::autosave(&data, None, &other).unwrap();

    let out = nervess()
        .args(["recover", "--format", "json", "--data"])
        .arg(&data)
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let v: serde_json::Value = serde_json::from_slice(&out).unwrap();
    let items = v["items"].as_array().unwrap();
    assert_eq!(items.len(), 2, "{v}");
    let n = items.iter().find(|i| i["name"] == "Lost Idea").unwrap()["n"]
        .as_u64()
        .unwrap();

    let to = dir.path().join("Rescued.nervess");
    nervess()
        .args(["recover", "--save", &n.to_string(), "-o"])
        .arg(&to)
        .arg("--data")
        .arg(&data)
        .assert()
        .success();
    assert_eq!(project::open(&to).unwrap().tempo_bpm, 97.0);

    let md = nervess()
        .args(["recover", "--data"])
        .arg(&data)
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let md = String::from_utf8(md).unwrap();
    assert!(md.contains("Other") && !md.contains("Lost Idea"), "{md}");

    nervess()
        .args(["recover", "--discard", "1", "--data"])
        .arg(&data)
        .assert()
        .success();
    let md = nervess()
        .args(["recover", "--data"])
        .arg(&data)
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    assert!(String::from_utf8(md).unwrap().contains("No unsaved work"));
    nervess()
        .args(["recover", "--save", "1", "--data"])
        .arg(&data)
        .assert()
        .failure();
}
