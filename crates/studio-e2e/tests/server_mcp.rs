//! MCP at `/mcp` end to end: the handshake, the tool list, the core and ergonomic tools, agent
//! edits in the project and the action log, protocol errors, and a pass over every tool with
//! empty and wrong arguments that must neither crash nor hang the server.

mod common;

use common::{instrument_kind, Mcp, Server, TIMEOUT};
use serde_json::{json, Value};
use std::time::Duration;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn initialize_and_list_tools() {
    let s = Server::start("mcp-init").await;
    let (mcp, init) = Mcp::connect(&s, "e2e-agent").await;
    let r = &init["result"];
    assert!(r["protocolVersion"].is_string(), "{init}");
    assert_eq!(r["serverInfo"]["name"], "nervess-studio");
    assert!(r["capabilities"]["tools"].is_object());
    assert!(r["instructions"].as_str().is_some_and(|i| !i.is_empty()));
    assert!(mcp.session.is_some(), "initialize hands out a session id");
    let mut mcp = mcp;

    let list = mcp.rpc("tools/list", json!({})).await;
    let tools = list["result"]["tools"].as_array().unwrap();
    assert!(tools.len() > 10, "{}", tools.len());
    let mut names = Vec::new();
    for t in tools {
        let name = t["name"].as_str().expect("a name");
        assert!(
            t["description"].as_str().is_some_and(|d| !d.is_empty()),
            "{name} has a description"
        );
        let schema = &t["inputSchema"];
        assert_eq!(schema["type"], "object", "{name}: {schema}");
        assert!(
            schema.get("properties").is_none_or(Value::is_object),
            "{name}: {schema}"
        );
        if let Some(req) = schema.get("required") {
            for r in req.as_array().unwrap() {
                assert!(
                    schema["properties"].get(r.as_str().unwrap()).is_some(),
                    "{name}: required {r} is a property"
                );
            }
        }
        names.push(name);
    }
    for want in [
        "get_project",
        "execute",
        "undo",
        "redo",
        "list_devices",
        "render_and_analyze",
        "create_track",
        "add_clip",
        "add_notes",
        "mix",
    ] {
        assert!(names.contains(&want), "{want} in {names:?}");
    }
    let mut unique = names.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), names.len(), "tool names are unique");

    assert_eq!(mcp.rpc("ping", json!({})).await["result"], json!({}));
    let res = mcp.rpc("resources/list", json!({})).await;
    assert!(res["result"]["resources"].is_array(), "{res}");
    let prompts = mcp.rpc("prompts/list", json!({})).await;
    assert!(prompts["result"]["prompts"].is_array(), "{prompts}");
    s.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn core_tools_edit_the_same_project_as_the_api() {
    let s = Server::start("mcp-core").await;
    let (mut mcp, _) = Mcp::connect(&s, "e2e-agent").await;
    let kind = instrument_kind(&s).await;

    let devices = mcp.ok("list_devices", json!({})).await;
    let listed = serde_json::to_string(&devices).unwrap();
    assert!(listed.contains(&kind), "list_devices lists {kind}");

    let v = mcp
        .ok(
            "execute",
            json!({ "commands": [
                { "type": "add_track", "name": "Agent", "kind": "instrument" },
                { "type": "set_tempo", "bpm": 100.0 },
            ] }),
        )
        .await;
    let t = v["outcomes"][0]["created"][0].as_u64().unwrap();
    assert!(v["revision"].as_u64().unwrap() > 0, "{v}");
    let v = mcp
        .ok(
            "execute",
            json!({ "commands": [
                { "type": "set_instrument", "track": t, "kind": kind },
                { "type": "add_midi_clip", "track": t, "start": 0.0, "length": 4.0 },
            ] }),
        )
        .await;
    let c = v["outcomes"][1]["created"][0].as_u64().unwrap();
    mcp.ok(
        "execute",
        json!({ "commands": [{ "type": "add_notes", "clip": c, "notes": [
            { "pitch": 48, "start": 0.0, "length": 2.0 },
            { "pitch": 55, "start": 2.0, "length": 2.0 },
        ] }] }),
    )
    .await;

    let via_mcp = mcp.ok("get_project", json!({})).await;
    let via_api = s.project().await;
    assert_eq!(via_mcp["revision"], via_api["revision"]);
    assert_eq!(via_mcp["tracks"], via_api["tracks"]);
    assert_eq!(via_mcp["clips"], via_api["clips"]);
    assert_eq!(via_api["tempo_bpm"], 100.0);
    assert_eq!(via_api["tracks"][0]["instrument"]["kind"], kind);

    let a = mcp
        .ok("render_and_analyze", json!({ "seconds": 1.0 }))
        .await;
    assert!(a["peak_db"].as_f64().unwrap() > -40.0, "{a}");
    assert!(a.get("wav").is_none());
    let a = mcp
        .ok(
            "render_and_analyze",
            json!({ "seconds": 0.2, "write_wav": true }),
        )
        .await;
    let wav = std::path::PathBuf::from(a["wav"].as_str().unwrap());
    assert!(wav.starts_with(s.data()) && wav.is_file(), "{a}");

    // A rejected batch is a tool error and changes nothing.
    let before = s.project().await;
    let err = mcp
        .call(
            "execute",
            json!({ "commands": [
                { "type": "set_tempo", "bpm": 130.0 },
                { "type": "remove_track", "track": 9999 },
            ] }),
        )
        .await
        .unwrap_err();
    assert!(err.contains("9999"), "{err}");
    assert_eq!(s.project().await, before);

    // Undo/redo through MCP and the API share one history.
    assert_eq!(mcp.ok("undo", json!({})).await, json!({ "undone": true }));
    assert_eq!(s.project().await["clips"][0]["content"]["notes"], json!([]));
    s.post_empty("/api/undo").await;
    assert_eq!(s.project().await["tracks"][0]["instrument"], Value::Null);
    assert_eq!(mcp.ok("redo", json!({})).await, json!({ "redone": true }));
    s.post_empty("/api/redo").await;
    assert_eq!(s.model().await, common::model_of(&before));

    // The log tells the agent's edits from the human's.
    let log = s.log();
    let agent = json!({ "kind": "agent", "name": "e2e-agent" });
    let mine: Vec<&Value> = log.iter().filter(|e| e["actor"] == agent).collect();
    assert!(mine.iter().all(|e| e["source"] == "mcp"));
    let kinds: Vec<String> = mine
        .iter()
        .map(|e| match e["action"].as_str().unwrap() {
            "command" => e["command"]["type"].as_str().unwrap().to_string(),
            "event" => format!("event:{}", e["what"].as_str().unwrap()),
            other => other.to_string(),
        })
        .collect();
    assert_eq!(
        kinds,
        [
            "add_track",
            "set_tempo",
            "set_instrument",
            "add_midi_clip",
            "add_notes",
            "event:render",
            "event:render",
            "rejected",
            "undo",
            "redo",
        ]
    );
    let human: Vec<&str> = log
        .iter()
        .filter(|e| e["actor"]["kind"] == "human" && e["source"] == "ui")
        .map(|e| e["action"].as_str().unwrap())
        .collect();
    assert_eq!(human, ["undo", "redo"]);

    let read = mcp
        .ok("read_actions", json!({ "actor": "agent", "limit": 3 }))
        .await;
    let read = read["actions"].as_array().unwrap();
    assert_eq!(read.len(), 3);
    assert!(read.iter().all(|e| e["actor"] == agent));
    s.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ergonomic_tools_build_and_mix_a_song() {
    let s = Server::start("mcp-ergonomic").await;
    let (mut mcp, _) = Mcp::connect(&s, "composer").await;
    let kind = instrument_kind(&s).await;

    let v = mcp
        .ok(
            "create_track",
            json!({ "name": "Bass", "instrument": kind, "volume_db": -6, "notes": "C2:1 E2:1 G2:1 C3:1" }),
        )
        .await;
    let bass = v["track"].as_u64().unwrap();
    let first = v["clip"]["clip"].as_u64().unwrap();
    let v = mcp
        .ok(
            "create_track",
            json!({ "name": "Keys", "instrument": kind }),
        )
        .await;
    let keys = v["track"].as_u64().unwrap();

    let v = mcp
        .ok(
            "add_clip",
            json!({ "track": "Keys", "start": "2.1", "notes": "[C4 E4 G4]:2 [A3 C4 E4]:2", "name": "Chords" }),
        )
        .await;
    let chords = v["clip"].as_u64().unwrap();
    let v = mcp
        .ok(
            "add_notes",
            json!({ "clip": first, "notes": "C4:1", "at": 3 }),
        )
        .await;
    assert_eq!(v["count"], 5, "{v}");
    let notes = mcp.ok("get_notes", json!({ "clip": "Chords" })).await;
    assert_eq!(notes["count"], 6, "{notes}");
    mcp.ok(
        "update_track",
        json!({ "track": "Keys", "name": "Piano", "pan": 0.3 }),
    )
    .await;
    mcp.ok(
        "mix",
        json!({ "tracks": [{ "track": "Bass", "mute": true }, { "track": keys, "volume_db": -3 }], "master_volume_db": -2 }),
    )
    .await;

    let tracks = mcp.ok("list_tracks", json!({})).await;
    assert_eq!(
        serde_json::to_string(&tracks)
            .unwrap()
            .matches("Piano")
            .count(),
        1
    );
    let m = mcp.ok("get_mix", json!({})).await;
    assert!(
        serde_json::to_string(&m).unwrap().contains("audible"),
        "{m}"
    );

    let p = s.project().await;
    let by_id = |id: u64| {
        p["tracks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["id"] == id)
            .unwrap()
            .clone()
    };
    let (b, k) = (by_id(bass), by_id(keys));
    assert_eq!(b["name"], "Bass");
    assert_eq!(b["bus"]["volume_db"], -6.0);
    assert_eq!(b["mute"], true);
    assert_eq!(b["instrument"]["kind"], kind);
    assert_eq!(k["name"], "Piano");
    assert_eq!(k["bus"]["volume_db"], -3.0);
    assert!((k["bus"]["pan"].as_f64().unwrap() - 0.3).abs() < 1e-6);
    assert_eq!(p["master"]["volume_db"], -2.0);
    let clip = p["clips"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == chords)
        .unwrap();
    assert_eq!(clip["track"], keys);
    assert_eq!(clip["start"], 4.0, "bar 2 beat 1 is beat 4");
    assert_eq!(clip["content"]["notes"].as_array().unwrap().len(), 6);

    // Each ergonomic call is one undo step: undo the mix and the update.
    mcp.ok("undo", json!({})).await;
    mcp.ok("undo", json!({})).await;
    let p = s.project().await;
    assert_eq!(p["master"]["volume_db"], 0.0);
    assert!(p["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .any(|t| t["name"] == "Keys"));

    // Unmute and the render has sound.
    mcp.ok(
        "mix",
        json!({ "tracks": [{ "track": "Bass", "mute": false }] }),
    )
    .await;
    let a = mcp
        .ok("render_and_analyze", json!({ "seconds": 1.0 }))
        .await;
    assert!(a["peak_db"].as_f64().unwrap() > -40.0, "{a}");

    let log = s.log();
    let edits = log
        .iter()
        .filter(|e| e["action"] == "command")
        .collect::<Vec<_>>();
    assert!(!edits.is_empty());
    assert!(edits.iter().all(
        |e| e["actor"] == json!({ "kind": "agent", "name": "composer" }) && e["source"] == "mcp"
    ));
    s.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sessions_keep_their_client_names() {
    let s = Server::start("mcp-sessions").await;
    let (mut a, _) = Mcp::connect(&s, "alpha").await;
    let (mut b, _) = Mcp::connect(&s, "beta").await;
    assert_ne!(a.session, b.session);
    a.ok(
        "execute",
        json!({ "commands": [{ "type": "set_tempo", "bpm": 91.0 }] }),
    )
    .await;
    b.ok(
        "execute",
        json!({ "commands": [{ "type": "set_tempo", "bpm": 92.0 }] }),
    )
    .await;
    // Without a session id the edit is still an agent's, named "mcp".
    let mut anon = Mcp::new(&s);
    anon.ok(
        "execute",
        json!({ "commands": [{ "type": "set_tempo", "bpm": 93.0 }] }),
    )
    .await;
    let names: Vec<String> = s
        .log()
        .iter()
        .filter(|e| e["action"] == "command")
        .map(|e| {
            assert_eq!(e["actor"]["kind"], "agent");
            e["actor"]["name"].as_str().unwrap().to_string()
        })
        .collect();
    assert_eq!(names, ["alpha", "beta", "mcp"]);
    s.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn protocol_errors_are_answered_not_crashed_on() {
    let s = Server::start("mcp-errors").await;
    let (mut mcp, _) = Mcp::connect(&s, "e2e-agent").await;

    let r = mcp
        .rpc(
            "tools/call",
            json!({ "name": "no_such_tool", "arguments": {} }),
        )
        .await;
    assert_eq!(r["error"]["code"], -32602, "{r}");
    assert!(r["error"]["message"]
        .as_str()
        .unwrap()
        .contains("no_such_tool"));
    let r = mcp.rpc("no/such/method", json!({})).await;
    assert_eq!(r["error"]["code"], -32601, "{r}");
    let r = mcp
        .rpc("resources/read", json!({ "uri": "nope://x" }))
        .await;
    assert!(r["error"].is_object(), "{r}");
    let r = mcp.rpc("prompts/get", json!({ "name": "nope" })).await;
    assert!(r["error"].is_object(), "{r}");

    for (tool, args) in [
        ("execute", json!({})),
        ("execute", json!({ "commands": "set_tempo" })),
        (
            "execute",
            json!({ "commands": [{ "type": "no_such_command" }] }),
        ),
        ("execute", json!({ "commands": [{ "type": "set_tempo" }] })),
        (
            "create_track",
            json!({ "instrument": "no-such-synth-at-all" }),
        ),
        ("create_track", json!({ "kind": "video" })),
        ("add_clip", json!({ "track": "nobody" })),
        ("add_notes", json!({ "clip": 424242, "notes": "C4:1" })),
        (
            "mix",
            json!({ "tracks": [{ "track": "ghost", "volume_db": 0 }] }),
        ),
    ] {
        let e = mcp.call(tool, args.clone()).await;
        assert!(
            e.as_ref().is_err_and(|e| !e.is_empty()),
            "{tool} {args} -> {e:?}"
        );
    }

    // Requests that are not JSON-RPC at all get an HTTP error.
    let url = s.url("/mcp");
    let resp = s
        .http
        .post(&url)
        .header("content-type", "application/json")
        .body("{nope")
        .send()
        .await
        .unwrap();
    assert!(resp.status().is_client_error(), "{}", resp.status());
    let resp = s.http.get(&url).send().await.unwrap();
    assert_eq!(resp.status().as_u16(), 405);

    // The project is untouched and the server still answers.
    assert_eq!(s.project().await["tracks"], json!([]));
    assert!(mcp.ok("get_project", json!({})).await.is_object());
    s.stop().await;
}

/// Wrong-typed or extreme values for a property, to throw at every tool.
/// Not 1e12 for `seconds`: the rendering tools clamp it to 600 s, minutes of rendering in a test
/// build (and the studio is locked while a tool runs).
fn odd_values(prop: &str) -> Vec<Value> {
    let huge = if prop == "seconds" { 2.0 } else { 1e12 };
    vec![
        Value::Null,
        json!(-1),
        json!(huge),
        json!(-1e300),
        json!(0.5),
        json!(""),
        json!("??"),
        json!(true),
        json!([]),
        json!([null, {}]),
        json!({ "x": [1] }),
    ]
}

/// One call with a deadline: `Err` if it did not answer in time or the connection broke.
async fn call_in_time(mcp: &Mcp, tool: &str, args: &Value) -> Result<(), String> {
    let msg = json!({
        "jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": { "name": tool, "arguments": args },
    });
    let (status, reply) = tokio::time::timeout(TIMEOUT, mcp.try_post(&msg))
        .await
        .map_err(|_| format!("no answer within {TIMEOUT:?}"))??;
    if status != 200 || !reply["result"]["content"].is_array() {
        return Err(format!("{status}: {reply}"));
    }
    Ok(())
}

/// A server with something for the tools to work on: two tracks with clips and notes.
async fn smoke_studio() -> (Server, Mcp, Value) {
    let s = Server::start("mcp-smoke").await;
    let (mut mcp, _) = Mcp::connect(&s, "smoke").await;
    let kind = instrument_kind(&s).await;
    // A fast tempo keeps default-length renders short.
    mcp.ok(
        "execute",
        json!({ "commands": [{ "type": "set_tempo", "bpm": 240.0 }] }),
    )
    .await;
    mcp.ok(
        "create_track",
        json!({ "name": "Bass", "instrument": kind, "notes": "C2:1 E2:1 G2:1 C3:1" }),
    )
    .await;
    mcp.ok(
        "create_track",
        json!({ "name": "Drums", "instrument": kind, "grid": { "C1": "x...x...x...x..." } }),
    )
    .await;
    let fx = mcp
        .ok(
            "add_effect",
            json!({ "track": "Bass", "effect": effect_kind(&s).await }),
        )
        .await;
    let p = s.project().await;
    // Arguments that resolve, so odd values reach past the lookups.
    let refs = json!({
        "track": "Bass",
        "clip": p["clips"][0]["id"],
        "device": fx["device"].as_u64().map_or(p["tracks"][0]["instrument"]["id"].clone(), |d| json!(d)),
    });
    (s, mcp, refs)
}

async fn effect_kind(s: &Server) -> String {
    common::effect_with_param(s).await.0
}

/// Every tool, called with no arguments, with arguments that are not an object, and with each
/// of its properties set to a wrong-typed or extreme value, must answer (a result or a tool
/// error) in time and leave the server answering. A failure starts a fresh server so one pass
/// reports every failing call.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn every_tool_survives_empty_and_odd_arguments() {
    let (mut s, mut mcp, mut refs) = smoke_studio().await;
    let list = mcp.rpc("tools/list", json!({})).await;
    let tools: Vec<(String, Value)> = list["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| {
            (
                t["name"].as_str().unwrap().to_string(),
                t["inputSchema"].clone(),
            )
        })
        .collect();

    let mut failures = Vec::new();
    let mut slow = Vec::new();
    for (name, schema) in &tools {
        let mut cases = vec![json!({}), Value::Null, json!([1, 2])];
        if let Some(props) = schema["properties"].as_object() {
            for prop in props.keys() {
                for v in odd_values(prop) {
                    cases.push(json!({ prop: v }));
                }
            }
            // The same with the track, clip or device it names found.
            let base: serde_json::Map<String, Value> = refs
                .as_object()
                .unwrap()
                .iter()
                .filter(|(k, _)| props.contains_key(*k))
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect();
            if !base.is_empty() {
                cases.push(Value::Object(base.clone()));
                for prop in props.keys().filter(|k| !base.contains_key(*k)) {
                    for v in odd_values(prop) {
                        let mut a = base.clone();
                        a.insert(prop.clone(), v);
                        cases.push(Value::Object(a));
                    }
                }
            }
            // Every property at once, all wrong.
            let all: serde_json::Map<String, Value> =
                props.keys().map(|k| (k.clone(), json!("??"))).collect();
            cases.push(Value::Object(all));
        }
        // Rendering tools render 0.1 s unless `seconds` is what the case is about.
        if schema["properties"].get("seconds").is_some() {
            for c in cases.iter_mut().skip(1) {
                if let Some(o) = c.as_object_mut() {
                    o.entry("seconds").or_insert(json!(0.1));
                }
            }
        }
        for args in cases {
            let rev = s.project().await["revision"].clone();
            if std::env::var_os("STUDIO_E2E_TRACE").is_some() {
                eprintln!("CALL {name} {args}");
            }
            let started = std::time::Instant::now();
            let mut res = call_in_time(&mcp, name, &args).await;
            let elapsed = started.elapsed();
            if res.is_ok() {
                // Still alive after the call.
                res = mcp
                    .try_post(&json!({ "jsonrpc": "2.0", "id": 2, "method": "ping" }))
                    .await
                    .and_then(|(st, r)| {
                        (st == 200 && r["result"].is_object())
                            .then_some(())
                            .ok_or(format!("ping after: {st} {r}"))
                    });
            }
            if let Err(e) = res {
                failures.push(format!("{name} {args}: {e}"));
                drop(s);
                (s, mcp, refs) = smoke_studio().await;
                continue;
            }
            if elapsed > Duration::from_secs(5) {
                slow.push(format!("{name} {args}: {elapsed:?}"));
            }
            // Undo what an edit did, so the next call finds the same project.
            if s.project().await["revision"] != rev {
                s.post_empty("/api/undo").await;
            }
        }
    }
    assert!(failures.is_empty(), "failing calls: {failures:#?}");
    assert!(slow.is_empty(), "slow calls: {slow:#?}");
    let (st, _) = s.get("/api/project").await;
    assert_eq!(st, 200);
    s.stop().await;
}
