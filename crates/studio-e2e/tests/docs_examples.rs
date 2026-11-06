//! The agent guide's tool calls run as written. Every `{"name": ..., "arguments": ...}` object
//! in a ```json block of the pages below is sent, in page order, to one fresh MCP session; a
//! call that fails means the page no longer matches the tools (or, for an id, that the calls
//! before it now create a different number of objects): fix the page.

use serde_json::{json, Deserializer, Value};
use std::path::{Path, PathBuf};
use studio_core::{Actor, Project, Session};
use studio_mcp::{handle, Ctx};

/// Pages run one after the other in one session: render-and-measure.md continues the project
/// making-a-track.md builds.
const SESSIONS: &[&[&str]] = &[
    &[
        "docs/agents/making-a-track.md",
        "docs/agents/render-and-measure.md",
    ],
    &["docs/agents/taste.md"],
];

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The tool calls in a page's ```json blocks, in order. Blocks hold one or more JSON values
/// separated by whitespace; values that are not tool calls (replies, configs) are skipped.
fn calls(page: &str) -> Vec<Value> {
    let mut out = Vec::new();
    let mut rest = page;
    while let Some(i) = rest.find("```json\n") {
        rest = &rest[i + 8..];
        let end = rest.find("```").expect("closed block");
        let block = &rest[..end];
        rest = &rest[end + 3..];
        for v in Deserializer::from_str(block).into_iter::<Value>() {
            let Ok(v) = v else { break };
            if v.get("name").is_some_and(Value::is_string) && v.get("arguments").is_some() {
                out.push(v);
            }
        }
    }
    out
}

#[test]
fn agent_guide_calls_run_as_written() {
    let mut failures = Vec::new();
    let mut total = 0;
    for (n, pages) in SESSIONS.iter().enumerate() {
        let data_dir =
            std::env::temp_dir().join(format!("studio-e2e-docs-{}-{n}", std::process::id()));
        let mut session = Session::new(Project::default());
        let mut ctx = Ctx {
            session: &mut session,
            actor: Actor::agent("docs"),
            data_dir: data_dir.clone(),
        };
        let mut id = 0;
        for page in *pages {
            let text = std::fs::read_to_string(repo().join(page)).expect("page");
            let page_calls = calls(&text);
            assert!(!page_calls.is_empty(), "{page}: no tool calls found");
            for call in page_calls {
                id += 1;
                total += 1;
                let reply = handle(
                    &mut ctx,
                    &json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call", "params": call }),
                )
                .expect("a reply");
                let r = &reply["result"];
                if reply.get("error").is_some() || r["isError"] == json!(true) {
                    let why = reply
                        .get("error")
                        .map(Value::to_string)
                        .or_else(|| r["content"][0]["text"].as_str().map(str::to_string))
                        .unwrap_or_default();
                    failures.push(format!("{page}: {call}\n    -> {why}"));
                }
            }
        }
        let _ = std::fs::remove_dir_all(&data_dir);
    }
    assert!(total > 40, "only {total} calls found");
    assert!(
        failures.is_empty(),
        "{} of {total} documented calls fail; update the pages:\n{}",
        failures.len(),
        failures.join("\n")
    );
}
