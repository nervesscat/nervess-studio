//! Two untitled projects in a row keep separate autosaves, and saving one retires its own.

use serde_json::{json, Value};
use studio_server::transport::AudioMode;
use studio_server::{start, Options, Running};

async fn call(c: &reqwest::Client, r: &Running, path: &str, body: Option<Value>) -> Value {
    let req = match body {
        Some(b) => c.post(format!("{}{path}", r.url())).json(&b),
        None => c.get(format!("{}{path}", r.url())),
    };
    let resp = req.send().await.unwrap();
    assert!(resp.status().is_success(), "{path}: {}", resp.status());
    resp.json().await.unwrap()
}

fn add(name: &str) -> Value {
    json!({ "commands": [{ "type": "add_track", "name": name, "kind": "instrument", "color": null, "index": null }] })
}

#[tokio::test]
async fn untitled_projects_never_share_an_autosave() {
    let data = std::env::temp_dir().join(format!("studio-untitled-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&data);
    let opts = Options {
        port: 0,
        data: data.clone(),
        audio: AudioMode::Silent,
        ..Default::default()
    };
    let r = start(&opts).await.unwrap();
    let c = reqwest::Client::new();

    call(&c, &r, "/api/commands", Some(add("First idea"))).await;
    // A new project autosaves the untitled one it replaces...
    call(&c, &r, "/api/files/new", Some(json!({}))).await;
    call(&c, &r, "/api/commands", Some(add("Second idea"))).await;
    // ...and so does the next: into a file of its own.
    call(&c, &r, "/api/files/new", Some(json!({}))).await;
    let unsaved = call(&c, &r, "/api/files/unsaved", None).await;
    let items = unsaved["items"].as_array().unwrap();
    assert_eq!(items.len(), 2, "{unsaved}");
    assert_ne!(items[0]["autosave"], items[1]["autosave"]);

    // Recover one, save it: its autosave is saved work now and goes.
    let first = items.iter().find(|i| i["tracks"] == 1).unwrap()["autosave"].clone();
    call(
        &c,
        &r,
        "/api/files/unsaved/open",
        Some(json!({ "autosave": first })),
    )
    .await;
    call(
        &c,
        &r,
        "/api/files/save-as",
        Some(json!({ "path": "Kept idea" })),
    )
    .await;
    let unsaved = call(&c, &r, "/api/files/unsaved", None).await;
    assert_eq!(unsaved["items"].as_array().unwrap().len(), 1, "{unsaved}");

    r.shutdown().await.unwrap();
    let _ = std::fs::remove_dir_all(&data);
}
