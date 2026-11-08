//! MCP over stdin/stdout, one JSON-RPC message per line.

use crate::routes::mcp::transport_action;
use crate::state::Studio;
use crate::transport::{Audio, Transport};
use serde_json::Value;
use studio_core::Actor;
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt, BufReader};

pub async fn run(studio: Studio) -> anyhow::Result<()> {
    run_until(studio, std::future::pending()).await
}

/// MCP on stdin/stdout until stdin ends or `shutdown` resolves, then autosaves unsaved changes
/// and logs `session_end`.
pub async fn run_until(
    studio: Studio,
    shutdown: impl std::future::Future<Output = ()>,
) -> anyhow::Result<()> {
    let studio = serve_until(
        studio,
        BufReader::new(tokio::io::stdin()),
        tokio::io::stdout(),
        shutdown,
    )
    .await?;
    finish(studio);
    Ok(())
}

/// What a stopping studio does last: autosave what is unsaved, log `session_end`.
pub fn finish(mut studio: Studio) {
    crate::routes::files::autosave_if_dirty(&mut studio);
    studio.session.note_event(
        &Actor::human(),
        studio_core::Source::Api,
        "session_end",
        serde_json::json!({}),
    );
}

/// Serves MCP on any line reader and writer until the input ends, then hands the studio back
/// (tests drive it through an in-memory pipe). Blank lines are skipped; a line that is not JSON
/// gets a JSON-RPC parse error (`-32700`, `id: null`).
pub async fn serve<R, W>(studio: Studio, input: R, out: W) -> anyhow::Result<Studio>
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin,
{
    serve_until(studio, input, out, std::future::pending()).await
}

/// As [`serve`], also stopping (between messages) when `shutdown` resolves.
pub async fn serve_until<R, W>(
    mut studio: Studio,
    input: R,
    mut out: W,
    shutdown: impl std::future::Future<Output = ()>,
) -> anyhow::Result<Studio>
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let mut shutdown = std::pin::pin!(shutdown);
    let mut lines = input.lines();
    let mut actor = Actor::agent("mcp");
    // No audio over stdio: the transport still keeps a playhead, so agents can drive it.
    let mut transport = Transport::new();
    loop {
        let line = tokio::select! {
            line = lines.next_line() => match line? {
                Some(line) => line,
                None => break,
            },
            _ = &mut shutdown => break,
        };
        if line.trim().is_empty() {
            continue;
        }
        let msg = match serde_json::from_str::<Value>(&line) {
            Ok(msg) => msg,
            Err(e) => {
                let err = serde_json::json!({
                    "jsonrpc": "2.0",
                    "id": null,
                    "error": { "code": -32700, "message": format!("parse error: {e}") },
                });
                out.write_all(format!("{err}\n").as_bytes()).await?;
                out.flush().await?;
                continue;
            }
        };
        // The context borrows the studio and is not Send: drop it before awaiting.
        let reply = {
            let mut host = Host {
                transport: &mut transport,
                path: &mut studio.path,
                saved_revision: &mut studio.saved_revision,
            };
            let mut ctx =
                studio_mcp::Ctx::new(&mut studio.session, actor.clone(), studio.data_dir.clone());
            ctx.host = Some(&mut host);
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

struct Host<'a> {
    transport: &'a mut Audio,
    path: &'a mut Option<std::path::PathBuf>,
    saved_revision: &'a mut u64,
}

impl studio_mcp::Host for Host<'_> {
    fn transport(
        &mut self,
        project: &studio_core::Project,
        action: studio_mcp::TransportAction,
    ) -> Result<studio_mcp::TransportStatus, String> {
        let s = transport_action(self.transport, project, action)?;
        Ok(studio_mcp::TransportStatus {
            playing: s.playing,
            position_beats: s.position_beats,
        })
    }

    fn project_file(&self) -> Option<std::path::PathBuf> {
        self.path.clone()
    }

    fn set_project_file(&mut self, path: Option<std::path::PathBuf>, revision: u64) {
        *self.path = path;
        *self.saved_revision = revision;
    }

    /// The silent clock's meters: real levels while it plays, though nothing is heard.
    fn meters(&mut self) -> Result<studio_mcp::LiveMeters, String> {
        Ok(crate::transport::live_meters(&self.transport.monitor()))
    }

    fn cpu(&mut self) -> Result<studio_mcp::LiveCpu, String> {
        Ok(crate::transport::live_cpu(&self.transport.monitor()))
    }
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
            "".to_string(),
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
        assert_eq!(replies.len(), 3, "{replies:?}");
        assert_eq!(replies[0]["id"], 1);
        // The line that is not JSON gets a parse error; the blank line gets nothing.
        assert_eq!(replies[1]["error"]["code"], -32700);
        assert_eq!(replies[1]["id"], Value::Null);
        assert_eq!(replies[2]["id"], 2);
        assert_eq!(studio.session.project().tempo_bpm, 99.0);
    }

    #[tokio::test]
    async fn stops_on_shutdown_and_autosaves() {
        let dir = std::env::temp_dir().join(format!("studio-stdio-stop-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let studio = Studio::new(Session::new(Project::default()), dir.clone());
        // An input that never ends: only the shutdown stops it.
        let (_client, server) = tokio::io::duplex(64);
        let (tx, rx) = tokio::sync::oneshot::channel::<()>();
        let mut studio = {
            let serving = serve_until(studio, BufReader::new(server), tokio::io::sink(), async {
                let _ = rx.await;
            });
            tx.send(()).unwrap();
            tokio::time::timeout(std::time::Duration::from_secs(2), serving)
                .await
                .expect("shutdown stops it")
                .unwrap()
        };
        studio
            .session
            .execute(
                &Actor::human(),
                studio_core::Source::Api,
                studio_core::Command::SetTempo { bpm: 90.0 },
            )
            .unwrap();
        finish(studio);
        assert!(dir.join("autosave").read_dir().unwrap().next().is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
