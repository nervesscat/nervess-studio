//! `nervess devices --kinds`: one kind per line.

use assert_cmd::Command;

#[test]
fn kinds_print_one_per_line() {
    let out = Command::cargo_bin("nervess")
        .unwrap()
        .args(["devices", "--kinds", "--role", "effect"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let text = String::from_utf8(out).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert!(lines.len() > 5);
    assert!(
        lines
            .iter()
            .all(|l| l.starts_with("fx.") && !l.contains(' ')),
        "{text}"
    );
}
