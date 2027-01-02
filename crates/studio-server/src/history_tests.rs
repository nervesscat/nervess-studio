//! `/api/history`: the labelled undo history and jumping to any point of it.

use crate::tests::{call, studio};
use serde_json::{json, Value};

fn add_track(name: &str) -> Value {
    json!({ "type": "add_track", "name": name, "kind": "instrument", "color": null, "index": null })
}

fn labels(h: &Value) -> Vec<String> {
    h["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["label"].as_str().unwrap().to_string())
        .collect()
}

#[tokio::test]
async fn lists_labelled_steps_and_jumps_to_any_of_them() {
    let (app, _) = studio("history");
    for name in ["A", "B"] {
        let body = json!({ "commands": [add_track(name)] });
        call(&app, "POST", "/api/commands", Some(body)).await;
    }
    let both = json!({ "commands": [add_track("C"), { "type": "set_tempo", "bpm": 90.0 }] });
    call(&app, "POST", "/api/commands", Some(both)).await;

    let (_, h) = call(&app, "GET", "/api/history", None).await;
    assert_eq!(h["position"], 3);
    assert_eq!(labels(&h), ["Add track", "Add track", "Add track + 1 more"]);
    assert_eq!(h["steps"][2]["count"], 2);
    assert_eq!(h["steps"][2]["actor"]["kind"], "human");
    assert_eq!(h["steps"][0]["commands"][0]["name"], "A");

    // Back to the start in one request: every step undone.
    let (_, h) = call(
        &app,
        "POST",
        "/api/history/jump",
        Some(json!({ "position": 0 })),
    )
    .await;
    assert_eq!(
        (h["position"].clone(), h["moved"].clone()),
        (json!(0), json!(3))
    );
    assert_eq!(labels(&h).len(), 3, "undone steps stay to redo");
    let (_, p) = call(&app, "GET", "/api/project", None).await;
    assert!(p["tracks"].as_array().unwrap().is_empty());

    // Forward to the middle.
    let (_, h) = call(
        &app,
        "POST",
        "/api/history/jump",
        Some(json!({ "position": 2 })),
    )
    .await;
    assert_eq!(h["moved"], 2);
    let (_, p) = call(&app, "GET", "/api/project", None).await;
    let names: Vec<&str> = p["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["A", "B"]);
    // Past the end is the end; where it stands already moves nothing.
    let (_, h) = call(
        &app,
        "POST",
        "/api/history/jump",
        Some(json!({ "position": 99 })),
    )
    .await;
    assert_eq!(
        (h["position"].clone(), h["moved"].clone()),
        (json!(3), json!(1))
    );
    let (_, h) = call(
        &app,
        "POST",
        "/api/history/jump",
        Some(json!({ "position": 3 })),
    )
    .await;
    assert_eq!(h["moved"], 0);

    // A new edit after undoing drops the redo steps.
    call(&app, "POST", "/api/undo", None).await;
    let body = json!({ "commands": [add_track("D")] });
    call(&app, "POST", "/api/commands", Some(body)).await;
    let (_, h) = call(&app, "GET", "/api/history", None).await;
    assert_eq!(h["position"], 3);
    assert_eq!(h["steps"].as_array().unwrap().len(), 3);
    assert_eq!(h["steps"][2]["commands"][0]["name"], "D");
}

#[tokio::test]
async fn undoing_back_to_the_saved_state_is_not_unsaved() {
    let (app, dir) = studio("history-dirty");
    let body = json!({ "commands": [add_track("A")] });
    call(&app, "POST", "/api/commands", Some(body)).await;
    let path = dir.join("song.nervess");
    call(
        &app,
        "POST",
        "/api/files/save-as",
        Some(json!({ "path": path })),
    )
    .await;
    let dirty = |v: &Value| v["dirty"].as_bool().unwrap();
    let (_, cur) = call(&app, "GET", "/api/files/current", None).await;
    assert!(!dirty(&cur));

    let body = json!({ "commands": [add_track("B")] });
    call(&app, "POST", "/api/commands", Some(body)).await;
    let (_, cur) = call(&app, "GET", "/api/files/current", None).await;
    assert!(dirty(&cur));
    call(&app, "POST", "/api/undo", None).await;
    let (_, cur) = call(&app, "GET", "/api/files/current", None).await;
    assert!(!dirty(&cur), "back to what is saved");
    call(&app, "POST", "/api/redo", None).await;
    let (_, cur) = call(&app, "GET", "/api/files/current", None).await;
    assert!(dirty(&cur));
    // Undoing past the save is unsaved too.
    call(
        &app,
        "POST",
        "/api/history/jump",
        Some(json!({ "position": 0 })),
    )
    .await;
    let (_, cur) = call(&app, "GET", "/api/files/current", None).await;
    assert!(dirty(&cur));
}

#[tokio::test]
async fn requests_of_one_gesture_are_one_undo_step() {
    let (app, _) = studio("history-gesture");
    let post = |commands: Value| json!({ "commands": [commands], "gesture": "add" });
    let (_, out) = call(&app, "POST", "/api/commands", Some(post(add_track("Keys")))).await;
    let track = &out["outcomes"][0]["created"][0];
    let synth = json!({ "type": "set_instrument", "track": track, "kind": "synth.poly" });
    call(&app, "POST", "/api/commands", Some(post(synth))).await;
    let (_, p) = call(&app, "GET", "/api/project", None).await;
    assert_eq!(p["tracks"][0]["instrument"]["kind"], "synth.poly");

    call(&app, "POST", "/api/undo", None).await;
    let (_, p) = call(&app, "GET", "/api/project", None).await;
    assert!(p["tracks"].as_array().unwrap().is_empty());
}
