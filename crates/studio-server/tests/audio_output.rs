//! Choosing the output device and buffer size over HTTP. Runs on the silent clock (its own
//! process: the output choice is process-wide).

use serde_json::{json, Value};
use studio_server::transport::AudioMode;
use studio_server::{start, Options};

#[tokio::test]
async fn lists_devices_and_reopens_on_a_chosen_output() {
    let data = std::env::temp_dir().join(format!("studio-audio-out-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&data);
    let opts = Options {
        port: 0,
        data: data.clone(),
        audio: AudioMode::Silent,
        buffer_size: Some(512),
        config_file: Some(data.join("config.toml")),
        ..Default::default()
    };
    let r = start(&opts).await.unwrap();
    let c = reqwest::Client::new();
    let get = |path: &str| c.get(format!("{}{path}", r.url())).send();
    let devices: Value = get("/api/audio/devices")
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(devices["devices"].is_array(), "{devices}");
    assert_eq!(devices["device"], Value::Null);
    assert_eq!(devices["buffer_size"], 512, "from the options");

    let reopen = |body: Value| c.post(format!("{}/api/audio", r.url())).json(&body).send();
    let a: Value =
        reopen(json!({ "action": "reopen", "device": "Studio Out", "buffer_size": 128 }))
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
    assert_eq!(a["buffer_size"], 128);
    assert_eq!(
        a["device"],
        Value::Null,
        "still the silent clock it was asked for"
    );
    let devices: Value = get("/api/audio/devices")
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(devices["device"], "Studio Out");
    // Left out: kept. "" and 0: back to the defaults.
    reopen(json!({ "action": "reopen", "buffer_size": 0 }))
        .await
        .unwrap();
    let devices: Value = get("/api/audio/devices")
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(devices["device"], "Studio Out");
    assert_eq!(devices["buffer_size"], Value::Null);
    reopen(json!({ "action": "reopen", "device": "" }))
        .await
        .unwrap();
    let devices: Value = get("/api/audio/devices")
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(devices["device"], Value::Null);
    reopen(json!({ "action": "reopen", "device": "Desk", "buffer_size": 64, "remember": true }))
        .await
        .unwrap();
    let saved = std::fs::read_to_string(data.join("config.toml")).unwrap();
    assert!(
        saved.contains("device = \"Desk\"") && saved.contains("buffer_size = 64"),
        "{saved}"
    );
    r.shutdown().await.unwrap();
    let log = std::fs::read_to_string(data.join("actions.jsonl")).unwrap();
    assert!(log.contains("audio_output"));
    let _ = std::fs::remove_dir_all(&data);
}
