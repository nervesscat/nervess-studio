//! The server under concurrent load: several clients at once fire edits, undo and redo,
//! transport changes and reads at a real server over HTTP, as a human in the UI and a few
//! agents over the API would. Nothing may deadlock (every request answers within the client's
//! timeout), nothing may fail with a server error (a 4xx for an edit of something another
//! client just removed is fine), and afterwards the server still answers, its project reads
//! back, and an edit still lands.
//!
//! `SERVER_STRESS_SECONDS` (default 4) sets how long the clients run.

mod common;

use common::{instrument_kind, Server};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::Arc;
use std::time::{Duration, Instant};

const CLIENTS: usize = 8;

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

#[derive(Default)]
struct Tally {
    requests: AtomicU64,
    rejected: AtomicU64,
}

/// Ids of the project's tracks and clips, as the server has them now.
async fn ids(s: &Server) -> (Vec<u64>, Vec<u64>) {
    let (_, p) = s.get("/api/project").await;
    let of = |k: &str| -> Vec<u64> {
        p[k].as_array()
            .map(|a| a.iter().filter_map(|t| t["id"].as_u64()).collect())
            .unwrap_or_default()
    };
    (of("tracks"), of("clips"))
}

/// One random request; Err with what went wrong if it did not answer or failed on the server.
async fn act(s: &Server, rng: &mut Rng, kind: &str, tally: &Tally) -> Result<(), String> {
    let (tracks, clips) = ids(s).await;
    let pick = |rng: &mut Rng, xs: &[u64]| xs.get(rng.below(xs.len())).copied().unwrap_or(0);
    let (path, body): (&str, Option<Value>) = match rng.below(12) {
        // A big session, but a bounded one: the clients keep it under 64 tracks.
        0 | 1 if tracks.len() < 64 => (
            "/api/commands",
            Some(json!({ "commands": [
                { "type": "add_track", "name": "stress", "kind": "instrument", "color": null, "index": null },
            ] })),
        ),
        2 => {
            let t = pick(rng, &tracks);
            (
                "/api/commands",
                Some(json!({ "commands": [
                    { "type": "set_instrument", "track": t, "kind": kind, "name": null },
                    { "type": "add_midi_clip", "track": t, "start": rng.below(8) as f64, "length": 4.0, "name": null },
                ] })),
            )
        }
        3 => {
            let c = pick(rng, &clips);
            let p = 40 + rng.below(40);
            (
                "/api/commands",
                Some(
                    json!({ "commands": [{ "type": "add_notes", "clip": c, "notes": [
                    { "pitch": p, "start": 0.0, "length": 1.0, "velocity": 0.8 },
                    { "pitch": p + 4, "start": 1.0, "length": 0.5, "velocity": 0.6 },
                ] }] }),
                ),
            )
        }
        4 => (
            "/api/commands",
            Some(json!({ "commands": [
                { "type": "set_track_volume", "track": pick(rng, &tracks), "volume_db": -(rng.below(30) as f64) },
            ] })),
        ),
        5 if tracks.len() > 3 => (
            "/api/commands",
            Some(json!({ "commands": [{ "type": "remove_track", "track": pick(rng, &tracks) }] })),
        ),
        6 => ("/api/undo", None),
        7 => ("/api/redo", None),
        8 => {
            let action = ["play", "stop", "toggle", "seek", "panic"][rng.below(5)];
            (
                "/api/transport",
                Some(json!({ "action": action, "beats": rng.below(16) as f64 })),
            )
        }
        9 => (
            "/api/commands",
            Some(json!({ "commands": [{ "type": "set_tempo", "bpm": 60 + rng.below(140) }] })),
        ),
        _ => ("/api/transport", None),
    };
    let req = match (&body, path) {
        (None, "/api/transport") => s.http.get(s.url(path)),
        (None, _) => s.http.post(s.url(path)),
        (Some(b), _) => s.http.post(s.url(path)).json(b),
    };
    tally.requests.fetch_add(1, Relaxed);
    let resp = req
        .send()
        .await
        .map_err(|e| format!("{path} {body:?}: no answer ({e})"))?;
    let status = resp.status().as_u16();
    if status >= 500 {
        let text = resp.text().await.unwrap_or_default();
        return Err(format!("{path} {body:?}: {status} {text}"));
    }
    if status >= 400 {
        tally.rejected.fetch_add(1, Relaxed);
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_clients_never_deadlock_or_fail_the_server() {
    let seconds: f64 = std::env::var("SERVER_STRESS_SECONDS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(4.0);
    let s = Arc::new(Server::start("stress").await);
    let kind = instrument_kind(&s).await;
    for _ in 0..4 {
        let t = s
            .exec(json!([{ "type": "add_track", "name": "seed", "kind": "instrument", "color": null, "index": null }]))
            .await[0];
        s.exec(json!([
            { "type": "set_instrument", "track": t, "kind": kind, "name": null },
            { "type": "add_midi_clip", "track": t, "start": 0.0, "length": 8.0, "name": null },
        ]))
        .await;
    }
    let tally = Arc::new(Tally::default());
    let deadline = Instant::now() + Duration::from_secs_f64(seconds);
    let mut clients = Vec::new();
    for c in 0..CLIENTS {
        let (s, kind, tally) = (s.clone(), kind.clone(), tally.clone());
        clients.push(tokio::spawn(async move {
            let mut rng = Rng(0x9E37_79B9_7F4A_7C15 ^ (c as u64 + 1) * 0x1234_5678);
            let mut errors = Vec::new();
            while Instant::now() < deadline && errors.len() < 5 {
                if let Err(e) = act(&s, &mut rng, &kind, &tally).await {
                    errors.push(e);
                }
            }
            errors
        }));
    }
    let mut errors = Vec::new();
    for c in clients {
        errors.extend(c.await.expect("a client panicked"));
    }
    let (requests, rejected) = (tally.requests.load(Relaxed), tally.rejected.load(Relaxed));
    eprintln!("server stress: {requests} requests from {CLIENTS} clients, {rejected} rejected");
    assert!(errors.is_empty(), "{}", errors.join("\n"));
    assert!(
        requests > CLIENTS as u64 * 10,
        "only {requests} requests got through"
    );

    // Still well: the project reads back, and an edit lands.
    let (status, p) = s.get("/api/project").await;
    assert_eq!(status, 200);
    assert!(p["tracks"].is_array());
    let t = s
        .exec(json!([{ "type": "add_track", "name": "after", "kind": "instrument", "color": null, "index": null }]))
        .await[0];
    let (tracks, _) = ids(&s).await;
    assert!(tracks.contains(&t));
    let (status, _) = s.post("/api/transport", json!({ "action": "stop" })).await;
    assert_eq!(status, 200);
}
