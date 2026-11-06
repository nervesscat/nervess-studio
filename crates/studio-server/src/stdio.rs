//! MCP over stdin/stdout, one JSON-RPC message per line.

use crate::state::Studio;
use serde_json::Value;
use studio_core::Actor;
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt, BufReader};

pub async fn run(studio: Studio) -> anyhow::Result<()> {
    serve(
        studio,
        BufReader::new(tokio::io::stdin()),
        tokio::io::stdout(),
    )
    .await?;
    Ok(())
}

/// Serves MCP on any line reader and writer until the input ends, then hands the studio back
/// (tests drive it through an in-memory pipe). Lines that are not JSON are skipped.
pub async fn serve<R, W>(mut studio: Studio, input: R, mut out: W) -> anyhow::Result<Studio>
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let mut lines = input.lines();
    let mut actor = Actor::agent("mcp");
    while let Some(line) = lines.next_line().await? {
        let Ok(msg) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        // The context borrows the studio (not `Send`): it ends before the next await.
        let reply = {
            let data_dir = studio.data_dir.clone();
            let (session, mut files) = studio.files();
            let mut ctx = studio_mcp::Ctx {
                session,
                actor: actor.clone(),
                data_dir,
                files: Some(&mut files),
            };
            let reply = studio_mcp::handle(&mut ctx, &msg);
            actor = ctx.actor;
            reply
        };
        if let Some(r) = reply {
            out.write_all(format!("{r}\n").as_bytes()).await?;
            out.flush().await?;
        }
    }
    Ok(studio)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use studio_core::{Project, Session};

    #[tokio::test]
    async fn answers_each_request_line() {
        let dir = std::env::temp_dir().join(format!("studio-stdio-{}", std::process::id()));
        let studio = Studio::new(Session::new(Project::default()), dir);
        let input = [
            json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "clientInfo": { "name": "piped" } } }).to_string(),
            json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }).to_string(),
            "not json".to_string(),
            json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": { "name": "execute", "arguments": { "commands": [{ "type": "set_tempo", "bpm": 99.0 }] } } }).to_string(),
        ]
        .join("\n");
        let mut out = Vec::new();
        let studio = serve(studio, input.as_bytes(), &mut out).await.unwrap();
        let replies: Vec<Value> = String::from_utf8(out)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(replies.len(), 2, "{replies:?}");
        assert_eq!(replies[0]["id"], 1);
        assert_eq!(replies[1]["id"], 2);
        assert_eq!(studio.session.project().tempo_bpm, 99.0);
    }
}
