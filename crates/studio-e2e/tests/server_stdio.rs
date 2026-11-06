//! MCP over stdio end to end, in-process: the studio as the binary opens it (action log and
//! all), served on an in-memory pipe one JSON-RPC message per line.

mod common;

use common::{TempDir, TIMEOUT};
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_agent_composes_over_stdio() {
    let dir = TempDir::new("stdio");
    let opts = studio_server::Options {
        data: dir.path().join("data"),
        stdio: true,
        ..Default::default()
    };
    let studio = studio_server::open_studio(&opts).unwrap();
    let (client, server) = tokio::io::duplex(1 << 16);
    let (server_in, server_out) = tokio::io::split(server);
    let serving = tokio::spawn(studio_server::stdio::serve(
        studio,
        BufReader::new(server_in),
        server_out,
    ));
    let (client_in, mut client_out) = tokio::io::split(client);
    let mut replies = BufReader::new(client_in).lines();
    let mut next_id = 0;
    let mut rpc = async |method: &str, params: Value| -> Value {
        next_id += 1;
        let msg = json!({ "jsonrpc": "2.0", "id": next_id, "method": method, "params": params });
        client_out
            .write_all(format!("{msg}\n").as_bytes())
            .await
            .unwrap();
        let line = tokio::time::timeout(TIMEOUT, replies.next_line())
            .await
            .expect("a reply in time")
            .unwrap()
            .expect("the server keeps answering");
        let reply: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(reply["id"], next_id, "{reply}");
        reply
    };

    let init = rpc(
        "initialize",
        json!({ "clientInfo": { "name": "piped-agent" } }),
    )
    .await;
    assert_eq!(init["result"]["serverInfo"]["name"], "nervess-studio");
    let tools = rpc("tools/list", json!({})).await;
    assert!(tools["result"]["tools"]
        .as_array()
        .is_some_and(|t| !t.is_empty()));

    let made = rpc(
        "tools/call",
        json!({ "name": "create_track", "arguments": { "name": "Piped", "instrument": "basic", "notes": "C3:1 G3:1" } }),
    )
    .await;
    assert_ne!(made["result"]["isError"], true, "{made}");
    let p = rpc(
        "tools/call",
        json!({ "name": "get_project", "arguments": {} }),
    )
    .await;
    let p = &p["result"]["structuredContent"];
    assert_eq!(p["tracks"][0]["name"], "Piped");
    assert_eq!(
        p["clips"][0]["content"]["notes"].as_array().unwrap().len(),
        2
    );

    let bad = rpc("tools/call", json!({ "name": "nope", "arguments": {} })).await;
    assert!(bad["error"].is_object(), "{bad}");
    let bad = rpc(
        "tools/call",
        json!({ "name": "execute", "arguments": { "commands": 3 } }),
    )
    .await;
    assert_eq!(bad["result"]["isError"], true, "{bad}");

    // Closing the input ends the session and hands the studio back.
    client_out.shutdown().await.unwrap();
    let studio = tokio::time::timeout(TIMEOUT, serving)
        .await
        .expect("serve ends with its input")
        .unwrap()
        .unwrap();
    assert_eq!(studio.session.project().tracks.len(), 1);

    let log = std::fs::read_to_string(dir.path().join("data/actions.jsonl")).unwrap();
    let commands: Vec<Value> = log
        .lines()
        .map(|l| serde_json::from_str::<Value>(l).unwrap())
        .filter(|e| e["action"] == "command")
        .collect();
    assert!(!commands.is_empty());
    for e in &commands {
        assert_eq!(
            e["actor"],
            json!({ "kind": "agent", "name": "piped-agent" })
        );
        assert_eq!(e["source"], "mcp");
    }
}
