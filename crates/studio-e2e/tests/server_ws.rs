//! `/ws` end to end: the project on connect and after every edit, from the HTTP API or MCP, to
//! every connected client.

mod common;

use common::{Mcp, Server, Ws};
use serde_json::json;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sends_the_project_on_connect_then_transport() {
    let s = Server::start("ws-connect").await;
    let mut ws = Ws::connect(&s).await;
    let first = ws.next().await;
    assert_eq!(first["type"], "project", "{first}");
    assert_eq!(first["project"], s.project().await);
    let second = ws.next().await;
    assert_eq!(second["type"], "transport", "{second}");
    assert_eq!(second["playing"], false, "{second}");
    ws.close().await;
    s.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn every_client_gets_an_http_edit() {
    let s = Server::start("ws-http").await;
    let mut a = Ws::connect(&s).await;
    let mut b = Ws::connect(&s).await;
    let rev = a.next_project().await["revision"].as_u64().unwrap();
    assert_eq!(b.next_project().await["revision"], rev);

    s.exec(json!([
        { "type": "add_track", "name": "Pads", "kind": "instrument", "color": "#336699", "index": null },
        { "type": "set_tempo", "bpm": 88.0 },
    ]))
    .await;
    let current = s.project().await;
    for ws in [&mut a, &mut b] {
        let p = ws.project_at(rev + 1).await;
        assert_eq!(p["revision"], rev + 1);
        assert_eq!(p["tracks"][0]["name"], "Pads");
        assert_eq!(p["tracks"][0]["color"], "#336699");
        assert_eq!(p["tempo_bpm"], 88.0);
        assert_eq!(p, current, "the socket sends what /api/project serves");
    }

    // Undo is a change too.
    s.post_empty("/api/undo").await;
    let p = a.project_at(rev + 2).await;
    assert_eq!(p["tracks"], json!([]));
    assert_eq!(p["can_redo"], true);

    // A client that leaves does not stop the others from getting changes.
    a.close().await;
    s.post_empty("/api/redo").await;
    let p = b.project_at(rev + 3).await;
    assert_eq!(p["tracks"][0]["name"], "Pads");
    b.close().await;
    s.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_mcp_edit_is_broadcast() {
    let s = Server::start("ws-mcp").await;
    let mut ws = Ws::connect(&s).await;
    let rev = ws.next_project().await["revision"].as_u64().unwrap();
    let (mut mcp, _) = Mcp::connect(&s, "ws-agent").await;
    mcp.ok(
        "execute",
        json!({ "commands": [{ "type": "set_project_name", "name": "From the agent" }] }),
    )
    .await;
    let p = ws.project_at(rev + 1).await;
    assert_eq!(p["name"], "From the agent");

    mcp.ok("undo", json!({})).await;
    let p = ws.project_at(rev + 2).await;
    assert_eq!(p["name"], "Untitled");
    ws.close().await;
    s.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn opening_a_new_project_is_broadcast() {
    let s = Server::start("ws-files").await;
    s.exec(json!([{ "type": "set_tempo", "bpm": 150.0 }])).await;
    let mut ws = Ws::connect(&s).await;
    let rev = ws.next_project().await["revision"].as_u64().unwrap();
    s.post("/api/files/new", json!({ "name": "Fresh" })).await;
    let p = ws.project_at(rev + 1).await;
    assert_eq!(
        (p["name"].clone(), p["tempo_bpm"].clone()),
        (json!("Fresh"), json!(120.0))
    );
    ws.close().await;
    s.stop().await;
}
