//! Previous versions of the open project over HTTP: each save keeps the one it replaces, and a
//! restore brings it back as unsaved changes to the same file.

use serde_json::{json, Value};
use studio_server::transport::AudioMode;
use studio_server::{start, Options, Running};

async fn get(c: &reqwest::Client, r: &Running, path: &str) -> Value {
    c.get(format!("{}{path}", r.url()))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap()
}

async fn post(c: &reqwest::Client, r: &Running, path: &str, body: Value) -> (u16, Value) {
    let resp = c
        .post(format!("{}{path}", r.url()))
        .json(&body)
        .send()
        .await
        .unwrap();
    let status = resp.status().as_u16();
    (status, resp.json().await.unwrap_or(Value::Null))
}

#[tokio::test]
async fn saves_keep_versions_and_one_restores_unsaved() {
    let data = std::env::temp_dir().join(format!("studio-versions-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&data);
    let opts = Options {
        port: 0,
        data: data.clone(),
        audio: AudioMode::Silent,
        ..Default::default()
    };
    let r = start(&opts).await.unwrap();
    let c = reqwest::Client::new();
    assert_eq!(get(&c, &r, "/api/files/versions").await, json!([]));

    let add = |name: &str| json!({ "commands": [{ "type": "add_track", "name": name, "kind": "instrument", "color": null, "index": null }] });
    post(&c, &r, "/api/commands", add("One")).await;
    let (s, saved) = post(&c, &r, "/api/files/save-as", json!({ "path": "Versioned" })).await;
    assert_eq!(s, 200, "{saved}");
    post(&c, &r, "/api/commands", add("Two")).await;
    post(&c, &r, "/api/files/save", json!({})).await;

    let versions = get(&c, &r, "/api/files/versions").await;
    let list = versions.as_array().unwrap();
    assert_eq!(list.len(), 1, "{versions}");
    assert_eq!(
        list[0]["summary"]["tracks"], 1,
        "the version before the second save"
    );

    let (s, status) = post(
        &c,
        &r,
        "/api/files/versions/restore",
        json!({ "path": list[0]["path"] }),
    )
    .await;
    assert_eq!(s, 200, "{status}");
    assert_eq!(
        status["path"], saved["path"],
        "it still belongs to the same file"
    );
    assert_eq!(status["dirty"], true);
    let project = get(&c, &r, "/api/project").await;
    assert_eq!(project["tracks"].as_array().unwrap().len(), 1);

    // Only versions of the open file restore.
    let (s, _) = post(
        &c,
        &r,
        "/api/files/versions/restore",
        json!({ "path": saved["path"] }),
    )
    .await;
    assert_eq!(s, 404);

    r.shutdown().await.unwrap();
    let _ = std::fs::remove_dir_all(&data);
}
