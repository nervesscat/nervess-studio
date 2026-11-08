//! A studio killed mid-session (SIGKILL, no chance to save) leaves its edits in an autosave,
//! and the next studio on that data dir knows it crashed and offers them back.

use serde_json::{json, Value};
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

struct Studio {
    child: Child,
    url: String,
}

impl Drop for Studio {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Starts the real binary on a free port, autosaving one second after the last edit.
fn spawn(data: &Path) -> Studio {
    let mut child = Command::new(env!("CARGO_BIN_EXE_nervess-studio"))
        .args(["--port", "0", "--no-audio", "--data"])
        .arg(data)
        .env("NERVESS_AUTOSAVE_IDLE", "1")
        .env("NERVESS_AUTOSAVE_INTERVAL", "1")
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the studio binary starts");
    let stderr = child.stderr.take().unwrap();
    let mut lines = BufReader::new(stderr).lines();
    let url = loop {
        let line = lines
            .next()
            .expect("the studio says where it listens")
            .unwrap();
        // After the log's timestamp and level, when there are any.
        if let Some((_, rest)) = line.split_once("nervess-studio on ") {
            break rest.split_whitespace().next().unwrap().to_string();
        }
    };
    // Keep draining stderr so the child never blocks on a full pipe.
    std::thread::spawn(move || for _ in lines {});
    Studio { child, url }
}

async fn get(c: &reqwest::Client, s: &Studio, path: &str) -> Value {
    c.get(format!("{}{path}", s.url))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap()
}

async fn post(c: &reqwest::Client, s: &Studio, path: &str, body: Value) -> Value {
    let resp = c
        .post(format!("{}{path}", s.url))
        .json(&body)
        .send()
        .await
        .unwrap();
    assert!(resp.status().is_success(), "{path}: {}", resp.status());
    resp.json().await.unwrap()
}

#[tokio::test]
async fn killed_mid_session_the_next_start_recovers_the_unsaved_work() {
    let data = std::env::temp_dir().join(format!("studio-crash-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&data);
    let c = reqwest::Client::new();

    let first = spawn(&data);
    // Saved once, then edited: the edits after the save are what a crash would lose.
    post(
        &c,
        &first,
        "/api/commands",
        json!({ "commands": [{ "type": "add_track", "name": "Drums", "kind": "instrument", "color": null, "index": null }] }),
    )
    .await;
    let saved = post(
        &c,
        &first,
        "/api/files/save-as",
        json!({ "path": "Crashy" }),
    )
    .await;
    let file = saved["path"].as_str().unwrap().to_string();
    // The file's time is in whole seconds; the edits come in a later second.
    tokio::time::sleep(Duration::from_millis(1100)).await;
    post(
        &c,
        &first,
        "/api/commands",
        json!({ "commands": [
            { "type": "add_track", "name": "Bass", "kind": "instrument", "color": null, "index": null },
            { "type": "add_track", "name": "Lead", "kind": "instrument", "color": null, "index": null },
        ] }),
    )
    .await;
    // Wait for the idle autosave.
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let unsaved = get(&c, &first, "/api/files/unsaved").await;
        if unsaved["items"].as_array().is_some_and(|i| i.len() == 1) {
            assert!(unsaved["crashed"].is_null(), "{unsaved}");
            break;
        }
        assert!(Instant::now() < deadline, "no autosave: {unsaved}");
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    // Pull the plug.
    drop(first);

    let second = spawn(&data);
    let unsaved = get(&c, &second, "/api/files/unsaved").await;
    assert!(
        unsaved["crashed"]["pid"].is_u64(),
        "the crash is known: {unsaved}"
    );
    let items = unsaved["items"].as_array().unwrap();
    assert_eq!(items.len(), 1, "{unsaved}");
    assert_eq!(items[0]["source"], json!(file));
    assert_eq!(items[0]["tracks"], 3);

    let status = post(
        &c,
        &second,
        "/api/files/unsaved/open",
        json!({ "autosave": items[0]["autosave"] }),
    )
    .await;
    assert_eq!(status["path"], json!(file));
    assert_eq!(status["dirty"], true, "recovered work is not saved yet");
    let project = get(&c, &second, "/api/project").await;
    let names: Vec<&str> = project["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["Drums", "Bass", "Lead"]);
    let unsaved = get(&c, &second, "/api/files/unsaved").await;
    assert!(unsaved["crashed"].is_null(), "dealt with: {unsaved}");

    // Saving makes it saved work: nothing left to recover.
    tokio::time::sleep(Duration::from_millis(1100)).await;
    post(&c, &second, "/api/files/save", json!({})).await;
    let unsaved = get(&c, &second, "/api/files/unsaved").await;
    assert_eq!(unsaved["items"], json!([]), "{unsaved}");

    drop(second);
    let _ = std::fs::remove_dir_all(&data);
}
