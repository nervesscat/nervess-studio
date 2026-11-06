//! MCP over stdin/stdout, one JSON-RPC message per line.

use crate::state::Studio;
use serde_json::Value;
use studio_core::Actor;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

pub async fn run(mut studio: Studio) -> anyhow::Result<()> {
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    let mut out = tokio::io::stdout();
    let mut actor = Actor::agent("mcp");
    while let Some(line) = lines.next_line().await? {
        let Ok(msg) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let mut ctx = studio_mcp::Ctx {
            session: &mut studio.session,
            actor: actor.clone(),
            data_dir: studio.data_dir.clone(),
        };
        let reply = studio_mcp::handle(&mut ctx, &msg);
        actor = ctx.actor;
        if let Some(r) = reply {
            out.write_all(format!("{r}\n").as_bytes()).await?;
            out.flush().await?;
        }
    }
    Ok(())
}
