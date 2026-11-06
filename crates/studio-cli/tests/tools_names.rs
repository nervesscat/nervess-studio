//! `nervess tools --names`: one tool name per line.

use assert_cmd::Command;

#[test]
fn names_print_one_per_line() {
    let out = Command::cargo_bin("nervess")
        .unwrap()
        .args(["tools", "--names", "track"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let text = String::from_utf8(out).unwrap();
    assert!(text.lines().any(|l| l == "create_track"), "{text}");
    assert!(text.lines().all(|l| !l.contains(' ')), "{text}");
}
