//! The HTTP API end to end over a real socket: edits, undo/redo, rejected and atomic batches,
//! offline render, project files and the action log.

mod common;

use common::{effect_with_param, instrument_kind, model_of, same, Server};
use serde_json::{json, Value};

/// A track with an instrument and a one-bar MIDI clip of four notes. Returns (track, device,
/// clip).
async fn song(s: &Server) -> (u64, u64, u64) {
    let kind = instrument_kind(s).await;
    let t = s
        .exec(json!([{ "type": "add_track", "name": "Lead", "kind": "instrument", "color": null, "index": null }]))
        .await[0];
    let d = s
        .exec(json!([{ "type": "set_instrument", "track": t, "kind": kind, "name": null }]))
        .await[0];
    let c = s
        .exec(json!([{ "type": "add_midi_clip", "track": t, "start": 0.0, "length": 4.0, "name": "Riff" }]))
        .await[0];
    s.exec(json!([{ "type": "add_notes", "clip": c, "notes": [
        { "pitch": 60, "start": 0.0, "length": 1.0, "velocity": 0.9 },
        { "pitch": 64, "start": 1.0, "length": 1.0 },
        { "pitch": 67, "start": 2.0, "length": 1.0 },
        { "pitch": 72, "start": 3.0, "length": 1.0 },
    ] }]))
    .await;
    (t, d, c)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn builds_a_song_through_commands() {
    let s = Server::start("build").await;
    let kind = instrument_kind(&s).await;
    let (t, d, c) = song(&s).await;
    let (fx_kind, param) = effect_with_param(&s).await;
    let fx = s
        .exec(json!([{ "type": "add_effect", "track": t, "kind": fx_kind, "name": null, "index": null }]))
        .await[0];
    let (lo, hi) = (
        param["min"].as_f64().unwrap(),
        param["max"].as_f64().unwrap(),
    );
    let value = lo + (hi - lo) * 0.25;
    s.exec(json!([
        { "type": "set_track_volume", "track": t, "volume_db": -6.0 },
        { "type": "set_track_pan", "track": t, "pan": -0.5 },
        { "type": "set_track_mute", "track": t, "mute": true },
        { "type": "set_param", "device": fx, "param": param["id"], "value": value },
        { "type": "set_params", "device": d, "params": {} },
    ]))
    .await;

    let p = s.project().await;
    let track = &p["tracks"][0];
    assert_eq!(track["id"], t);
    assert_eq!(track["name"], "Lead");
    assert_eq!(track["instrument"]["id"], d);
    assert_eq!(track["instrument"]["kind"], kind);
    assert_eq!(track["bus"]["volume_db"], -6.0);
    assert_eq!(track["bus"]["pan"], -0.5);
    assert_eq!(track["mute"], true);
    let effect = &track["bus"]["effects"][0];
    assert_eq!(effect["id"], fx);
    assert_eq!(effect["kind"], fx_kind);
    let got = effect["params"][param["id"].as_str().unwrap()]
        .as_f64()
        .unwrap();
    assert!((got - value).abs() < 1e-4, "{got} vs {value}");
    let clip = &p["clips"][0];
    assert_eq!(
        (clip["id"].clone(), clip["track"].clone()),
        (json!(c), json!(t))
    );
    let pitches: Vec<u64> = clip["content"]["notes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n["pitch"].as_u64().unwrap())
        .collect();
    assert_eq!(pitches, [60, 64, 67, 72]);
    let velocity = clip["content"]["notes"][1]["velocity"].as_f64().unwrap();
    assert!(
        (velocity - 0.8).abs() < 1e-6,
        "the default velocity: {velocity}"
    );
    assert_eq!(p["can_undo"], true);
    assert_eq!(p["can_redo"], false);
    assert_eq!(p["file"]["dirty"], true);
    s.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn undo_and_redo_restore_the_exact_project() {
    let s = Server::start("undo").await;
    let (t, _, c) = song(&s).await;
    let before = s.model().await;
    let rev = s.project().await["revision"].as_u64().unwrap();
    s.exec(json!([
        { "type": "set_track_volume", "track": t, "volume_db": -12.0 },
        { "type": "rename_track", "track": t, "name": "Lead 2" },
        { "type": "remove_clip", "clip": c },
    ]))
    .await;
    let after = s.model().await;
    assert_ne!(before, after);

    let (st, v) = s.post_empty("/api/undo").await;
    assert_eq!((st, v), (200, json!({ "undone": true })));
    let p = s.project().await;
    assert_eq!(model_of(&p), before, "one undo reverts the whole batch");
    assert_eq!(p["revision"], rev + 2);
    assert_eq!(p["can_redo"], true);

    let (st, v) = s.post_empty("/api/redo").await;
    assert_eq!((st, v), (200, json!({ "redone": true })));
    assert_eq!(s.model().await, after);
    let (_, v) = s.post_empty("/api/redo").await;
    assert_eq!(v, json!({ "redone": false }), "nothing left to redo");

    // Undo all the way back to the empty project, then one more does nothing.
    for _ in 0..5 {
        let (_, v) = s.post_empty("/api/undo").await;
        assert_eq!(v["undone"], true);
    }
    let p = s.project().await;
    assert_eq!(p["tracks"], json!([]));
    assert_eq!(p["can_undo"], false);
    let (_, v) = s.post_empty("/api/undo").await;
    assert_eq!(v, json!({ "undone": false }));
    s.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn invalid_commands_are_rejected_and_change_nothing() {
    let s = Server::start("invalid").await;
    let (t, _, _) = song(&s).await;
    let before = s.project().await;

    // Valid shape, invalid edits.
    for bad in [
        json!({ "type": "set_tempo", "bpm": 1.0 }),
        json!({ "type": "remove_track", "track": 9999 }),
        json!({ "type": "set_track_pan", "track": t + 1000, "pan": 0.0 }),
        json!({ "type": "add_midi_clip", "track": 9999, "start": 0.0, "length": 4.0, "name": null }),
        json!({ "type": "set_param", "device": 9999, "param": "x", "value": 0.0 }),
    ] {
        let (st, v) = s.commands(json!([bad])).await;
        assert_eq!(st, 422, "{bad} -> {v}");
        assert!(v["error"].as_str().is_some_and(|e| !e.is_empty()), "{v}");
    }
    // Not a command at all.
    for bad in [
        json!({ "commands": [{ "type": "no_such_command" }] }),
        json!({ "commands": [{ "type": "set_tempo" }] }),
        json!({ "commands": "set_tempo" }),
        json!({}),
    ] {
        let (st, _) = s.post("/api/commands", bad.clone()).await;
        assert!((400..500).contains(&st), "{bad} -> {st}");
    }
    let resp = s
        .http
        .post(s.url("/api/commands"))
        .header("content-type", "application/json")
        .body("{not json")
        .send()
        .await
        .unwrap();
    assert!(resp.status().is_client_error(), "{}", resp.status());

    assert_eq!(
        s.project().await,
        before,
        "nothing changed, not even the revision"
    );
    let rejected = s
        .log()
        .into_iter()
        .filter(|e| e["action"] == "rejected")
        .count();
    assert_eq!(rejected, 5, "every rejected edit is logged");
    s.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_batch_is_all_or_nothing() {
    let s = Server::start("batch").await;
    let (t, _, _) = song(&s).await;
    let before = s.project().await;
    let (st, v) = s
        .commands(json!([
            { "type": "add_track", "name": "Bass", "kind": "instrument", "color": null, "index": null },
            { "type": "set_track_volume", "track": t, "volume_db": -20.0 },
            { "type": "set_tempo", "bpm": 90.0 },
            { "type": "remove_clip", "clip": 9999 },
            { "type": "set_project_name", "name": "Never" },
        ]))
        .await;
    assert_eq!(st, 422, "{v}");
    assert_eq!(s.project().await, before);
    let log = s.log();
    let last = log.last().unwrap();
    assert_eq!(last["action"], "rejected");
    assert_eq!(last["command"]["type"], "remove_clip");
    assert!(
        !log.iter()
            .any(|e| e["action"] == "command" && e["command"]["type"] == "set_tempo"),
        "the good commands before the bad one are not logged as applied"
    );

    // The same batch without the bad command is one undo step.
    s.exec(json!([
        { "type": "add_track", "name": "Bass", "kind": "instrument", "color": null, "index": null },
        { "type": "set_tempo", "bpm": 90.0 },
    ]))
    .await;
    let p = s.project().await;
    assert_eq!(
        (
            p["tracks"].as_array().unwrap().len(),
            p["tempo_bpm"].clone()
        ),
        (2, json!(90.0))
    );
    s.post_empty("/api/undo").await;
    assert_eq!(model_of(&s.project().await), model_of(&before));
    s.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn renders_notes_to_sound_and_silence_without() {
    let s = Server::start("render").await;
    let (_, silent) = s.post("/api/render", json!({ "seconds": 0.5 })).await;
    assert!(silent["peak_db"].as_f64().unwrap() < -100.0, "{silent}");

    song(&s).await;
    let (st, a) = s.post("/api/render", json!({ "seconds": 1.0 })).await;
    assert_eq!(st, 200, "{a}");
    assert!((a["seconds"].as_f64().unwrap() - 1.0).abs() < 0.05, "{a}");
    let peak = a["peak_db"].as_f64().unwrap();
    assert!(peak > -40.0 && peak <= 0.5, "{a}");
    assert!(a["rms_db"].as_f64().unwrap() > -60.0, "{a}");
    assert!(a["rms_envelope_db"]
        .as_array()
        .is_some_and(|e| !e.is_empty()));
    assert_eq!(a["clipped_samples"], 0, "{a}");

    // Muting the only track silences the mix.
    let t = s.project().await["tracks"][0]["id"].clone();
    s.exec(json!([{ "type": "set_track_mute", "track": t, "mute": true }]))
        .await;
    let (_, muted) = s.post("/api/render", json!({ "seconds": 1.0 })).await;
    assert!(muted["peak_db"].as_f64().unwrap() < -100.0, "{muted}");
    s.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn save_as_new_and_open_round_trip_the_project() {
    let s = Server::start("files").await;
    song(&s).await;
    s.exec(json!([
        { "type": "set_project_name", "name": "Round Trip" },
        { "type": "set_tempo", "bpm": 97.5 },
        { "type": "set_loop_region", "region": [0.0, 4.0] },
        { "type": "set_master_volume", "volume_db": -1.5 },
    ]))
    .await;
    let saved_model = s.model().await;
    let path = s.scratch().join("round-trip.nervess");

    let (st, status) = s
        .post(
            "/api/files/save-as",
            json!({ "path": path.to_str().unwrap() }),
        )
        .await;
    assert_eq!(st, 200, "{status}");
    assert_eq!(status["path"], json!(path));
    assert_eq!(status["dirty"], false);
    assert!(path.is_file());

    let (st, fresh) = s.post("/api/files/new", json!({})).await;
    assert_eq!(st, 200);
    assert_eq!(
        (fresh["path"].clone(), fresh["dirty"].clone()),
        (Value::Null, json!(false))
    );
    let p = s.project().await;
    assert_eq!(p["tracks"], json!([]));
    assert_eq!(p["can_undo"], false, "a new project has no history");

    let (st, opened) = s
        .post("/api/files/open", json!({ "path": path.to_str().unwrap() }))
        .await;
    assert_eq!(st, 200, "{opened}");
    assert_eq!(opened["name"], "Round Trip");
    let p = s.project().await;
    assert_eq!(
        model_of(&p),
        saved_model,
        "the opened project is the saved one"
    );
    assert_eq!(p["file"], json!({ "path": path, "dirty": false }));

    // Save after an edit writes to the same file.
    s.exec(json!([{ "type": "set_tempo", "bpm": 101.0 }])).await;
    let (st, status) = s.post_empty("/api/files/save").await;
    assert_eq!((st, status["dirty"].clone()), (200, json!(false)));
    let on_disk = studio_files::project::open(&path).unwrap();
    assert_eq!(on_disk.tempo_bpm, 101.0);

    let (_, recent) = s.get("/api/files/recent").await;
    assert_eq!(recent[0]["path"], json!(path), "{recent}");
    let (st, _) = s
        .post(
            "/api/files/open",
            json!({ "path": s.scratch().join("missing.nervess") }),
        )
        .await;
    assert_eq!(st, 404);
    let (st, _) = s.post("/api/files/save-as", json!({ "path": "  " })).await;
    assert_eq!(st, 400);
    // A file that is not a project is refused and the open project stays.
    let junk = s.scratch().join("junk.nervess");
    std::fs::write(&junk, "{ this is not a project").unwrap();
    let before = s.project().await;
    let (st, v) = s
        .post("/api/files/open", json!({ "path": junk.to_str().unwrap() }))
        .await;
    assert_eq!(st, 422, "{v}");
    assert!(v["error"].is_string());
    assert_eq!(s.project().await, before);
    s.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn new_with_unsaved_changes_autosaves_first() {
    let s = Server::start("autosave").await;
    song(&s).await;
    let (_, autosaves) = s.get("/api/files/autosaves").await;
    assert_eq!(autosaves, json!([]));
    s.post("/api/files/new", json!({ "name": "Next" })).await;
    let (_, autosaves) = s.get("/api/files/autosaves").await;
    let list = autosaves.as_array().unwrap();
    assert_eq!(list.len(), 1, "{autosaves}");
    let kept = studio_files::project::open(std::path::Path::new(list[0]["path"].as_str().unwrap()))
        .unwrap();
    assert_eq!(kept.tracks.len(), 1, "the unsaved song was kept");
    assert_eq!(s.project().await["name"], "Next");
    s.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_action_log_records_edits_and_events() {
    let s = Server::start("log").await;
    let (t, _, _) = song(&s).await;
    s.exec(json!([{ "type": "set_track_pan", "track": t, "pan": 0.25 }]))
        .await;
    s.post_empty("/api/undo").await;
    s.post_empty("/api/redo").await;
    let (st, v) = s
        .post(
            "/api/event",
            json!({ "what": "audition", "detail": { "pitch": 60 } }),
        )
        .await;
    assert_eq!((st, v), (200, json!({ "ok": true })));
    let (st, _) = s.post("/api/event", json!({ "what": "" })).await;
    assert_eq!(st, 400);
    let (st, _) = s
        .post("/api/event", json!({ "what": "x".repeat(65) }))
        .await;
    assert_eq!(st, 400);

    let (st, api) = s.get("/api/actions").await;
    assert_eq!(st, 200);
    let api = api.as_array().unwrap().clone();
    let file = s.log();
    // The answer is the file's entries without the project each event's detail carries.
    let expected: Vec<Value> = file
        .iter()
        .map(|e| {
            let mut e = e.clone();
            if e["action"] == "event" {
                if let Some(d) = e["detail"].as_object_mut() {
                    d.remove("project");
                }
            }
            e
        })
        .collect();
    assert!(
        same(&json!(api), &json!(expected)),
        "/api/actions serves actions.jsonl without the project snapshots"
    );

    let seqs: Vec<u64> = file.iter().map(|e| e["seq"].as_u64().unwrap()).collect();
    assert!(seqs.windows(2).all(|w| w[1] == w[0] + 1), "{seqs:?}");
    assert_eq!(file[0]["action"], "event");
    assert_eq!(file[0]["what"], "session_start");

    let summary: Vec<String> = file[1..]
        .iter()
        .map(|e| match e["action"].as_str().unwrap() {
            "command" => format!("command:{}", e["command"]["type"].as_str().unwrap()),
            "event" => format!("event:{}", e["what"].as_str().unwrap()),
            a => a.to_string(),
        })
        .collect();
    assert_eq!(
        summary,
        [
            "command:add_track",
            "command:set_instrument",
            "command:add_midi_clip",
            "command:add_notes",
            "command:set_track_pan",
            "undo",
            "redo",
            "event:audition",
        ]
    );
    for e in &file[1..] {
        assert_eq!(
            e["actor"],
            json!({ "kind": "human", "name": "human" }),
            "{e}"
        );
        assert_eq!(e["source"], "ui", "{e}");
        assert!(e["at_ms"].as_u64().unwrap() > 0);
    }
    let add = &file[1];
    assert_eq!(add["outcome"]["created"], json!([t]));
    let audition = file.last().unwrap();
    assert_eq!(audition["detail"], json!({ "pitch": 60 }));

    let (_, two) = s.get("/api/actions?limit=2").await;
    assert!(same(&two, &json!(file[file.len() - 2..])));

    // Shutting down closes the session in the log.
    let log_path = s.data().join("actions.jsonl");
    let _dir = s.stop().await;
    let last = std::fs::read_to_string(&log_path).unwrap_or_default();
    let last: Value = serde_json::from_str(last.lines().last().unwrap()).unwrap();
    assert_eq!(last["what"], "session_end");
}
