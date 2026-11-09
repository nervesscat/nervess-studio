//! Stopping the studio: open sockets are told and closed, unsaved work is autosaved, and the
//! action log ends with `session_end`, over real sockets.

use futures_util::StreamExt;
use serde_json::{json, Value};
use std::time::Duration;
use studio_server::transport::AudioMode;
use studio_server::{start, Options};
use tokio_tungstenite::tungstenite::Message;

#[tokio::test]
async fn shutdown_with_an_open_socket_autosaves_and_closes_it() {
    let data = std::env::temp_dir().join(format!("studio-shutdown-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&data);
    let opts = Options {
        port: 0,
        data: data.clone(),
        audio: AudioMode::Silent,
        ..Default::default()
    };
    let running = start(&opts).await.unwrap();
    let c = reqwest::Client::new();
    let resp = c
        .post(format!("{}/api/commands", running.url()))
        .json(&json!({ "commands": [{ "type": "add_track", "name": "Keys", "kind": "instrument", "color": null, "index": null }] }))
        .send()
        .await
        .unwrap();
    assert!(resp.status().is_success());
    let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://{}/ws", running.addr))
        .await
        .unwrap();
    // The project and the transport arrive first.
    ws.next().await.unwrap().unwrap();
    ws.next().await.unwrap().unwrap();

    tokio::time::timeout(Duration::from_secs(4), running.shutdown())
        .await
        .expect("an open socket does not hold the shutdown up")
        .unwrap();

    let mut told = false;
    while let Ok(Some(Ok(m))) = tokio::time::timeout(Duration::from_secs(2), ws.next()).await {
        if let Message::Text(t) = m {
            let v: Value = serde_json::from_str(&t).unwrap();
            told |= v["type"] == "shutdown";
        }
    }
    assert!(told, "the socket was told");
    let autosaves = std::fs::read_dir(data.join("autosave")).map_or(0, |d| d.count());
    assert!(autosaves > 0, "unsaved work was autosaved");
    let log = studio_log::read_all(&data.join("actions.jsonl")).unwrap();
    let last = log
        .last()
        .map(|e| format!("{:?}", e.action))
        .unwrap_or_default();
    assert!(last.contains("session_end"), "{last}");
    let _ = std::fs::remove_dir_all(&data);
}

#[tokio::test]
async fn a_client_sending_a_huge_message_is_dropped() {
    use futures_util::SinkExt;
    let data = std::env::temp_dir().join(format!("studio-ws-big-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&data);
    let opts = Options {
        port: 0,
        data: data.clone(),
        audio: AudioMode::Silent,
        ..Default::default()
    };
    let running = start(&opts).await.unwrap();
    let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://{}/ws", running.addr))
        .await
        .unwrap();
    ws.next().await.unwrap().unwrap();
    let big = "x".repeat(studio_server::routes::ws::MAX_CLIENT_MESSAGE + 1);
    let _ = ws.send(Message::Text(big.into())).await;
    // The studio closes the socket instead of buffering it.
    let closed = tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            match ws.next().await {
                None | Some(Err(_)) | Some(Ok(Message::Close(_))) => return true,
                Some(Ok(_)) => continue,
            }
        }
    })
    .await
    .unwrap_or(false);
    assert!(closed, "the socket was closed");
    running.shutdown().await.unwrap();
    let _ = std::fs::remove_dir_all(&data);
}
