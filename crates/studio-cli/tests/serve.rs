//! `nervess serve` runs the studio server with a project open.

use std::io::{BufRead, Read, Write};

#[test]
fn serve_answers_http_with_the_project() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("song.nervess");
    assert_cmd::Command::cargo_bin("nervess")
        .unwrap()
        .arg("new")
        .arg(&project)
        .args(["--name", "Served"])
        .assert()
        .success();
    let mut child = std::process::Command::new(assert_cmd::cargo::cargo_bin("nervess"))
        .args(["serve", "--port", "0", "--no-audio", "--data"])
        .arg(dir.path().join("data"))
        .arg("--project")
        .arg(&project)
        .stderr(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let mut lines = std::io::BufReader::new(child.stderr.take().unwrap()).lines();
    let addr = loop {
        let line = lines
            .next()
            .expect("the server says where it listens")
            .unwrap();
        if let Some(rest) = line.split("http://").nth(1) {
            break rest.split_whitespace().next().unwrap().to_string();
        }
    };
    let mut s = std::net::TcpStream::connect(&addr).unwrap();
    write!(
        s,
        "GET /api/project HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    let mut body = String::new();
    s.read_to_string(&mut body).unwrap();
    let _ = child.kill();
    let _ = child.wait();
    assert!(body.starts_with("HTTP/1.1 200"), "{body}");
    assert!(body.contains("Served"), "{body}");
}
