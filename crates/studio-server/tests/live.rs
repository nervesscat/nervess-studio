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
    assert!(m["master_rms"][0].as_f64().unwrap() > 0.0, "{m}");
    let rms = m["track_rms"][&key][0].as_f64().unwrap();
    assert!(rms > 0.0 && rms <= lvl, "track rms {rms}: {m}");
    let a = &m["master_analysis"];
    assert!(a["correlation"].as_f64().unwrap() > 0.5, "{m}");
    assert_eq!(a["bands"].as_array().unwrap().len(), 31, "{m}");
    // A second of a synth on the master: momentary loudness and a true peak.
    let lufs = m["loudness"]["momentary"].as_f64().expect("momentary LUFS");
    assert!((-70.0..0.0).contains(&lufs), "{m}");
    assert!(m["loudness"]["true_peak"].as_f64().unwrap() < 6.0, "{m}");
    let reset = c
        .post(format!("{}/api/loudness/reset", r.url()))
        .send()
        .await
        .unwrap();
    assert_eq!(reset.status(), 204);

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

    // The wheels: a held bend is accepted; out-of-range positions and unknown tracks are not.
    let wheels = |body: Value| c.post(format!("{}/api/wheels", r.url())).json(&body).send();
    let ok = wheels(json!({ "track": track, "bend": 0.5, "mod_wheel": 1.0 }))
        .await
        .unwrap();
    assert_eq!(ok.status(), 200);
    let bad = wheels(json!({ "track": track, "bend": 2.0 }))
        .await
        .unwrap();
    assert_eq!(bad.status(), 400);
    let missing = wheels(json!({ "track": 999_999, "bend": 0.0 }))
        .await
        .unwrap();
    assert_eq!(missing.status(), 404);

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

async fn mcp(
    c: &reqwest::Client,
    r: &Running,
    sid: Option<&str>,
    id: u64,
    method: &str,
    params: Value,
) -> (Value, Option<String>) {
    let mut req = c.post(format!("{}/mcp", r.url()));
    if let Some(s) = sid {
        req = req.header("mcp-session-id", s);
    }
    let resp = req
        .json(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }))
        .send()
        .await
        .unwrap();
    let sid = resp
        .headers()
        .get("mcp-session-id")
        .map(|v| v.to_str().unwrap().to_string());
    (resp.json().await.unwrap(), sid)
}

#[tokio::test]
async fn agents_audition_and_read_the_meters_over_mcp() {
    let (r, c) = server("mcp").await;
    let track = synth_track(&c, &r).await;
    let (_, sid) = mcp(
        &c,
        &r,
        None,
        1,
        "initialize",
        json!({ "clientInfo": { "name": "ear", "version": "1" } }),
    )
    .await;
    let sid = sid.unwrap();
    let sid = Some(sid.as_str());
    let (list, _) = mcp(&c, &r, sid, 2, "tools/list", json!({})).await;
    let names: Vec<&str> = list["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    for t in ["get_meters", "audition", "get_audio_status", "create_track"] {
        assert!(names.contains(&t), "{t}: {names:?}");
    }
    let call = |id: u64, name: &'static str, args: Value| {
        let c = c.clone();
        let r = &r;
        async move {
            let (v, _) = mcp(
                &c,
                r,
                sid,
                id,
                "tools/call",
                json!({ "name": name, "arguments": args }),
            )
            .await;
            v["result"].clone()
        }
    };

    let a = call(
        3,
        "audition",
        json!({ "track": track, "pitches": [57, 60, 64], "seconds": 0.5 }),
    )
    .await;
    assert!(a.get("isError").is_none(), "{a}");
    tokio::time::sleep(Duration::from_millis(200)).await;
    let m = call(4, "get_meters", json!({})).await["structuredContent"].clone();
    let t = &m["tracks"][0];
    assert_eq!(t["track"], track, "{m}");
    assert!(t["peak_db"].as_f64().unwrap() > -40.0, "{m}");

    let audio = call(5, "get_audio_status", json!({})).await["structuredContent"].clone();
    assert!(audio["sample_rate"].as_u64().unwrap() > 0, "{audio}");
    assert!(
        audio["xruns"].is_u64() && audio["advice"].is_array(),
        "{audio}"
    );

    let bad = call(9, "audition", json!({ "track": 424242, "pitches": [60] })).await;
    assert_eq!(bad["isError"], true, "{bad}");

    let actions: Value = c
        .get(format!("{}/api/actions?limit=50", r.url()))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let by_ear: Vec<&str> = actions
        .as_array()
        .unwrap()
        .iter()
        .filter(|a| a["actor"]["name"] == "ear")
        .filter_map(|a| a["what"].as_str())
        .collect();
    assert!(by_ear.contains(&"audition"), "{by_ear:?}");
    r.shutdown().await.unwrap();
}

#[tokio::test]
async fn an_audio_clip_with_a_relative_source_plays_from_the_projects_folder() {
    let (r, c) = server("relative-sample").await;
    // A loud second of noise-free square wave at <data>/projects/loops/square.wav.
    let data = std::env::temp_dir().join(format!(
        "studio-live-relative-sample-{}",
        std::process::id()
    ));
    let dir = data.join("projects").join("loops");
    std::fs::create_dir_all(&dir).unwrap();
    let n = 48_000;
    let wave: Vec<f32> = (0..n)
        .map(|i| if (i / 50) % 2 == 0 { 0.5 } else { -0.5 })
        .collect();
    let audio = studio_engine::Stereo {
        sample_rate: 48_000,
        left: wave.clone(),
        right: wave,
    };
    studio_files::bounce::write_wav(
        &dir.join("square.wav"),
        &audio,
        studio_files::bounce::BitDepth::Float32,
    )
    .unwrap();
    let created = |v: &Value, i: usize| v["outcomes"][i]["created"][0].as_u64().unwrap();
    let v = post(
        &c,
        &r,
        "/api/commands",
        json!({ "commands": [{ "type": "add_track", "name": "Loop", "kind": "audio", "color": null, "index": null }] }),
    )
    .await;
    let track = created(&v, 0);
    post(
        &c,
        &r,
        "/api/commands",
        json!({ "commands": [{ "type": "add_audio_clip", "track": track, "start": 0.0, "length": 2.0, "source": "loops/square.wav", "name": null }] }),
    )
    .await;
    let mut ws = socket(&r).await;
    post(&c, &r, "/api/transport", json!({ "action": "play" })).await;
    let meters = collect(&mut ws, "meters", 600).await;
    let lit = meters
        .iter()
        .filter_map(|m| m["tracks"][track.to_string()][0].as_f64())
        .fold(0.0, f64::max);
    assert!(lit > 0.2, "the clip sounds: peak {lit}");
    r.shutdown().await.unwrap();
}
