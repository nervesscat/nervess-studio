//! The example agents in `agent/examples/` against a real server, so they keep working as the
//! tools change. Skipped (with a note) where `python3` is not installed.

mod common;

use common::{Mcp, Server};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::process::Command;

fn examples() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../agent/examples")
}

fn python() -> Option<&'static str> {
    ["python3", "python"].into_iter().find(|p| {
        Command::new(p)
            .arg("--version")
            .output()
            .is_ok_and(|o| o.status.success())
    })
}

/// Runs an example script against `server`; returns its stdout, panics with its output on failure.
async fn run(py: &'static str, server: &Server, script: &str, args: &[&str]) -> String {
    let path = examples().join(script);
    let url = server.url("/mcp");
    let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
    let out = tokio::task::spawn_blocking(move || {
        Command::new(py)
            .arg(path)
            .arg("--url")
            .arg(url)
            .args(args)
            .env("NO_PROXY", "127.0.0.1,localhost")
            .env("no_proxy", "127.0.0.1,localhost")
            .output()
            .expect("the script runs")
    })
    .await
    .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(
        out.status.success(),
        "{script} failed\n--- stdout\n{stdout}\n--- stderr\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    stdout
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn inbox_agent_does_plain_requests_and_leaves_the_rest_open() {
    let Some(py) = python() else {
        eprintln!("python3 not found: skipping the example agents");
        return;
    };
    let s = Server::start("agent-inbox-example").await;
    let (mut mcp, _) = Mcp::connect(&s, "setup").await;
    for name in ["Bass", "Arp"] {
        let r = mcp
            .rpc(
                "tools/call",
                json!({ "name": "create_track", "arguments": { "name": name, "instrument": "synth.basic" } }),
            )
            .await;
        assert_ne!(r["result"]["isError"], json!(true), "{r}");
    }
    for text in [
        "make the Bass louder",
        "mute the arp please",
        "tempo 96",
        "add a breakdown at bar 33",
    ] {
        let (status, r) = s.post("/api/inbox", json!({ "text": text })).await;
        assert_eq!(status, 200, "{r}");
    }

    let out = run(py, &s, "inbox_agent.py", &[]).await;
    assert!(out.contains("left open"), "{out}");

    let (_, all) = s.get("/api/inbox").await;
    let all = all.as_array().expect("a list").clone();
    let reply = |id: u64| -> Option<String> {
        all.iter().find(|r| r["id"] == id)?["handled"]["reply"]
            .as_str()
            .map(str::to_string)
    };
    assert!(reply(1).is_some_and(|r| r.contains("Bass")), "{all:?}");
    assert!(reply(2).is_some_and(|r| r.contains("muted")), "{all:?}");
    assert!(reply(3).is_some_and(|r| r.contains("96")), "{all:?}");
    assert_eq!(reply(4), None, "the breakdown is left for a fuller agent");

    let p = s.project().await;
    assert_eq!(p["tempo_bpm"], json!(96.0), "{p}");
    let track = |n: &str| -> Value {
        p["tracks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == n)
            .cloned()
            .unwrap()
    };
    assert_eq!(track("Arp")["mute"], json!(true), "{p}");
    assert!(
        track("Bass")["bus"]["volume_db"].as_f64().unwrap() > 0.0,
        "{p}"
    );
}

/// The whole song: slow in a debug build (several renders of 80 s of audio), so opt-in:
/// `cargo test -p studio-e2e --test agent_examples -- --ignored`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore]
async fn build_song_measures_right() {
    let Some(py) = python() else {
        eprintln!("python3 not found: skipping the example agents");
        return;
    };
    let s = Server::start("agent-song-example").await;
    let out = run(py, &s, "build_song.py", &["--fresh"]).await;
    assert!(out.contains("result: ok"), "{out}");
    let p = s.project().await;
    assert_eq!(p["tracks"].as_array().unwrap().len(), 5, "{p}");
}
