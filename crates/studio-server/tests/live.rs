//! The realtime engine through the server, over real sockets: the transport over HTTP, the
//! playhead and meters over `/ws`, auditioned notes. Runs on the silent clock, so it needs no
//! audio device and makes no sound.

use futures_util::StreamExt;
use serde_json::{json, Value};
use std::time::Duration;
use studio_server::transport::AudioMode;
use studio_server::{start, Options, Running};
use tokio_tungstenite::tungstenite::Message;

async fn server(tag: &str) -> (Running, reqwest::Client) {
    let data = std::env::temp_dir().join(format!("studio-live-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&data);
    let opts = Options {
        port: 0,
        data,
        audio: AudioMode::Silent,
        ..Default::default()
    };
    (start(&opts).await.unwrap(), reqwest::Client::new())
}

async fn post(c: &reqwest::Client, r: &Running, path: &str, body: Value) -> Value {
    let resp = c
        .post(format!("{}{path}", r.url()))
        .json(&body)
        .send()
        .await
        .unwrap();
    assert!(resp.status().is_success(), "{path}: {}", resp.status());
    resp.json().await.unwrap()
}

/// One synth track holding a long chord; returns its id.
async fn synth_track(c: &reqwest::Client, r: &Running) -> u64 {
    let created = |v: &Value, i: usize| v["outcomes"][i]["created"][0].as_u64().unwrap();
    let v = post(
        c,
        r,
        "/api/commands",
        json!({ "commands": [{ "type": "add_track", "name": "Keys", "kind": "instrument", "color": null, "index": null }] }),
    )
    .await;
    let track = created(&v, 0);
    let v = post(
        c,
        r,
        "/api/commands",
        json!({ "commands": [
            { "type": "set_instrument", "track": track, "kind": "synth.basic", "name": null },
            { "type": "add_midi_clip", "track": track, "start": 0.0, "length": 16.0, "name": null },
        ] }),
    )
    .await;
    let clip = created(&v, 1);
    let notes: Vec<Value> = [60, 64, 67]
        .iter()
        .map(|p| json!({ "pitch": p, "start": 0.0, "length": 16.0, "velocity": 0.9 }))
        .collect();
    post(
        c,
        r,
        "/api/commands",
        json!({ "commands": [{ "type": "add_notes", "clip": clip, "notes": notes }] }),
    )
    .await;
    track
}

type Socket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn socket(r: &Running) -> Socket {
    let url = format!("ws://{}/ws", r.addr);
    tokio_tungstenite::connect_async(url).await.unwrap().0
}

/// Messages of `kind` received over `ms` milliseconds.
async fn collect(ws: &mut Socket, kind: &str, ms: u64) -> Vec<Value> {
    let mut out = vec![];
    let deadline = tokio::time::Instant::now() + Duration::from_millis(ms);
    while let Ok(Some(Ok(m))) = tokio::time::timeout_at(deadline, ws.next()).await {
        if let Message::Text(t) = m {
            let v: Value = serde_json::from_str(&t).unwrap();
            if v["type"] == kind {
                out.push(v);
            }
        }
    }
    out
}

#[tokio::test]
async fn playing_streams_the_playhead_and_real_meters() {
    let (r, c) = server("play").await;
    let track = synth_track(&c, &r).await;
    let mut ws = socket(&r).await;
    let first = collect(&mut ws, "transport", 200).await;
    assert_eq!(first[0]["playing"], false, "the transport on connect");

    let s = post(&c, &r, "/api/transport", json!({ "action": "play" })).await;
    assert_eq!(s["playing"], true);
    let mut ws2 = socket(&r).await;
    let (ticks, meters) = tokio::join!(
        collect(&mut ws, "transport", 1000),
        collect(&mut ws2, "meters", 1000)
    );
    // ~30 a second.
    assert!(ticks.len() >= 15, "{} transport messages", ticks.len());
    let pos: Vec<f64> = ticks
        .iter()
        .map(|t| t["position_beats"].as_f64().unwrap())
        .collect();
    assert!(pos.windows(2).all(|w| w[1] >= w[0]), "{pos:?}");
    // 120 bpm for about a second.
    let last = *pos.last().unwrap();
    assert!((1.0..3.0).contains(&last), "{last}");

    assert!(meters.len() >= 10, "{} meter messages", meters.len());
    let m = meters.last().unwrap();
    let key = track.to_string();
    let lvl = m["tracks"][&key][0].as_f64().unwrap();
    assert!(lvl > 0.01 && lvl <= 1.0, "track meter {lvl}: {m}");
    assert!(m["master"][0].as_f64().unwrap() > 0.01, "{m}");

    let s = post(&c, &r, "/api/transport", json!({ "action": "stop" })).await;
    assert_eq!(s["playing"], false);
    let s = post(
        &c,
        &r,
        "/api/transport",
        json!({ "action": "seek", "beats": 4.0 }),
    )
    .await;
    assert_eq!(s["position_beats"], 4.0);
    let s: Value = c
        .get(format!("{}/api/transport", r.url()))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(s, json!({ "playing": false, "position_beats": 4.0 }));
    // A new project starts stopped at the top.
    post(&c, &r, "/api/transport", json!({ "action": "play" })).await;
    post(&c, &r, "/api/files/new", json!({})).await;
    let s: Value = c
        .get(format!("{}/api/transport", r.url()))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(s, json!({ "playing": false, "position_beats": 0.0 }));
    r.shutdown().await.unwrap();
}

#[tokio::test]
async fn auditioned_notes_light_the_meters_while_stopped() {
    let (r, c) = server("audition").await;
    let track = synth_track(&c, &r).await;
    let mut ws = socket(&r).await;
    post(
        &c,
        &r,
        "/api/audition",
        json!({ "track": track, "pitch": 69, "on": true }),
    )
    .await;
    let meters = collect(&mut ws, "meters", 500).await;
    let lit = meters
        .iter()
        .any(|m| m["tracks"][track.to_string()][0].as_f64().unwrap_or(0.0) > 0.01);
    assert!(lit, "{meters:?}");
    post(
        &c,
        &r,
        "/api/audition",
        json!({ "track": track, "pitch": 69, "on": false }),
    )
    .await;
    let resp = c
        .post(format!("{}/api/audition", r.url()))
        .json(&json!({ "track": 999_999, "pitch": 60, "on": true }))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 404);

    let audio: Value = c
        .get(format!("{}/api/audio", r.url()))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(audio["device"], Value::Null);
    assert_eq!(audio["sample_rate"], 48_000);
    assert!(audio["cpu_load"].is_number());
    r.shutdown().await.unwrap();
}

#[tokio::test]
async fn a_burst_of_edits_reaches_the_socket_as_its_final_project() {
    let (r, c) = server("burst").await;
    let mut ws = socket(&r).await;
    collect(&mut ws, "project", 100).await;
    for bpm in 100..140 {
        let body = json!({ "commands": [{ "type": "set_tempo", "bpm": bpm as f64 }] });
        let c = c.clone();
        let url = format!("{}/api/commands", r.url());
        tokio::spawn(async move { c.post(url).json(&body).send().await.unwrap() });
    }
    let got = collect(&mut ws, "project", 800).await;
    assert!(
        !got.is_empty() && got.len() < 40,
        "{} project messages",
        got.len()
    );
    let last = got.last().unwrap();
    assert_eq!(last["project"]["revision"], 40, "the final state arrives");
    r.shutdown().await.unwrap();
}
