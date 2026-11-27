//! `nervess-studio --stdio` beside a running studio: instead of starting a second studio (which
//! would not see the project open in the running one, and cannot share its data dir), it relays
//! its stdin/stdout to that studio's `/mcp` endpoint.
//!
//! The running studio is the one named by the data dir's lock file ([`crate::datalock`]), so an
//! MCP client registered once as `nervess-studio --stdio` reaches the desktop app at whatever
//! port it took, and keeps reaching it across restarts: when the studio goes away the bridge
//! looks the lock file up again, initializes a new MCP session on whatever now holds it, and
//! retries the call.

use crate::datalock;
use serde_json::{json, Value};
use std::io;
use std::path::PathBuf;
use std::time::Duration;
use tokio::io::{
    AsyncBufRead, AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt,
};
use tokio::net::TcpStream;

/// How long a call waits for a studio to come back (an app restart) before it is answered with
/// an error.
const REVIVE: Duration = Duration::from_secs(20);
const CONNECT: Duration = Duration::from_secs(3);

/// What a bridge needs to reach a studio.
#[derive(Debug, Clone)]
pub struct Target {
    /// The studio's data dir: where its lock file says where it listens.
    pub data: PathBuf,
    /// The base URL it was last found at (`http://127.0.0.1:7340`).
    pub url: String,
    /// The auth token a studio started with `--token` wants.
    pub token: Option<String>,
}

/// Relays MCP lines from `input` to the studio and its replies to `out`, until the input ends
/// or `shutdown` resolves.
pub async fn serve_until<R, W>(
    mut target: Target,
    input: R,
    mut out: W,
    shutdown: impl std::future::Future<Output = ()>,
) -> anyhow::Result<()>
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let mut shutdown = std::pin::pin!(shutdown);
    let mut lines = input.lines();
    let mut session = Session::default();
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
        let reply = match serde_json::from_str::<Value>(&line) {
            Ok(msg) => relay(&mut target, &mut session, &msg).await,
            Err(e) => Some(error(Value::Null, -32700, format!("parse error: {e}"))),
        };
        if let Some(r) = reply {
            out.write_all(format!("{r}\n").as_bytes()).await?;
            out.flush().await?;
        }
    }
    Ok(())
}

/// The MCP session the bridge holds with the studio, and what it takes to start it again.
#[derive(Default)]
struct Session {
    id: Option<String>,
    /// The client's `initialize`, replayed when the studio forgot the session.
    initialize: Option<Value>,
}

/// One message to the studio: its reply, or `None` when there is none (a notification).
async fn relay(target: &mut Target, session: &mut Session, msg: &Value) -> Option<Value> {
    let id = msg.get("id").cloned();
    let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
    let is_initialize = method == "initialize";
    let deadline = tokio::time::Instant::now() + REVIVE;
    loop {
        let last = match post(target, session.id.as_deref(), msg).await {
            // The studio never gave this session (it restarted, perhaps on another port).
            Ok(resp) if resp.status == 404 && session.id.is_some() && !is_initialize => {
                "the studio forgot the session".to_string()
            }
            Ok(resp) => {
                if is_initialize && resp.status < 300 {
                    session.id = resp.session.clone();
                    session.initialize = Some(msg.clone());
                }
                return reply_of(&resp, id);
            }
            // The call went out and the answer did not come back: the studio may have applied
            // it. Sending it again could edit twice, so say so and let the client decide.
            Err(Failure { sent: true, error }) if method == "tools/call" => {
                return id.map(|id| {
                    error_reply(
                        id,
                        format!(
                            "the studio closed the connection during the call ({error}); it may \
                             or may not have been applied: look at the project before repeating it"
                        ),
                    )
                });
            }
            Err(Failure { error, .. }) => {
                format!("cannot reach the studio at {}: {error}", target.url)
            }
        };
        if tokio::time::Instant::now() >= deadline {
            return id.map(|id| error(id, -32000, last));
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
        // Where is it now, and does it know us?
        if let Err(e) = find_again(target, session, deadline).await {
            tracing::debug!("bridge: {e}");
        }
    }
}

fn error_reply(id: Value, message: String) -> Value {
    error(id, -32000, message)
}

/// Finds the studio again through its lock file and starts a session with it, replaying the
/// client's `initialize`.
async fn find_again(
    target: &mut Target,
    session: &mut Session,
    deadline: tokio::time::Instant,
) -> Result<(), String> {
    let holder = datalock::holder(&target.data)
        .ok_or_else(|| format!("no studio is running in {}", target.data.display()))?;
    let url = holder.url.ok_or_else(|| {
        format!(
            "the studio in {} serves MCP over stdio only ({})",
            target.data.display(),
            holder.text
        )
    })?;
    target.url = url;
    session.id = None;
    let Some(init) = session.initialize.clone() else {
        return Ok(());
    };
    if tokio::time::Instant::now() >= deadline {
        return Err("timed out".into());
    }
    let resp = post(target, None, &init)
        .await
        .map_err(|f| format!("cannot reach the studio at {}: {}", target.url, f.error))?;
    if resp.status >= 300 {
        return Err(format!(
            "the studio refused to initialize ({})",
            resp.status
        ));
    }
    session.id = resp.session;
    let up = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
    post(target, session.id.as_deref(), &up)
        .await
        .map_err(|f| format!("cannot reach the studio at {}: {}", target.url, f.error))?;
    Ok(())
}

/// The reply line for a response: its JSON body, or a JSON-RPC error saying what it was.
fn reply_of(resp: &Response, id: Option<Value>) -> Option<Value> {
    if resp.body.iter().all(u8::is_ascii_whitespace) {
        if resp.status < 300 {
            return None;
        }
        return id.map(|id| error(id, -32000, format!("the studio answered {}", resp.status)));
    }
    let parsed = serde_json::from_slice::<Value>(&resp.body).ok();
    // A JSON-RPC message goes through as it is; anything else (the studio's own refusals, such
    // as a missing token) becomes an error the client can show.
    if let Some(v) = parsed.clone().filter(|v| v.get("jsonrpc").is_some()) {
        return Some(v);
    }
    id.map(|id| {
        let said = parsed
            .as_ref()
            .and_then(|v| v.get("error").and_then(Value::as_str))
            .map(|e| format!(": {e}"))
            .unwrap_or_default();
        let hint = if resp.status == 401 {
            " (start this with --token or NERVESS_STUDIO_TOKEN)"
        } else {
            ""
        };
        error(
            id,
            -32000,
            format!("the studio answered {}{said}{hint}", resp.status),
        )
    })
}

fn error(id: Value, code: i64, message: String) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

struct Response {
    status: u16,
    session: Option<String>,
    body: Vec<u8>,
}

/// POSTs one JSON-RPC message to `<url>/mcp`. The studio is on this machine and speaks plain
/// HTTP/1.1 with a body of known length, so this is all the client it takes.
async fn post(target: &Target, session: Option<&str>, msg: &Value) -> Result<Response, Failure> {
    let unsent = |error| Failure { sent: false, error };
    let addr = target
        .url
        .strip_prefix("http://")
        .unwrap_or(&target.url)
        .trim_end_matches('/');
    let mut stream = tokio::time::timeout(CONNECT, TcpStream::connect(dial(addr)))
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "connect timed out"))
        .and_then(|r| r)
        .map_err(unsent)?;
    let body = msg.to_string();
    let mut head = format!(
        "POST /mcp HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\n\
         Accept: application/json, text/event-stream\r\nContent-Length: {}\r\n\
         Connection: close\r\n",
        body.len()
    );
    if let Some(s) = session {
        head += &format!("mcp-session-id: {s}\r\n");
    }
    if let Some(t) = &target.token {
        head += &format!("Authorization: Bearer {t}\r\n");
    }
    head += "\r\n";
    stream.write_all(head.as_bytes()).await.map_err(unsent)?;
    stream.write_all(body.as_bytes()).await.map_err(unsent)?;
    read_response(&mut stream)
        .await
        .map_err(|error| Failure { sent: true, error })
}

/// Why a POST failed, and whether the studio had the whole request by then.
struct Failure {
    sent: bool,
    error: io::Error,
}

/// Where to connect for the address in the lock file: a studio listening on every interface
/// (`0.0.0.0`) is reached through loopback.
fn dial(addr: &str) -> String {
    match addr.strip_prefix("0.0.0.0:") {
        Some(port) => format!("127.0.0.1:{port}"),
        None => match addr.strip_prefix("[::]:") {
            Some(port) => format!("[::1]:{port}"),
            None => addr.to_string(),
        },
    }
}

async fn read_response<R: AsyncRead + Unpin>(stream: &mut R) -> io::Result<Response> {
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).await?;
    let bad = |m: &str| io::Error::new(io::ErrorKind::InvalidData, m.to_string());
    let split = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or_else(|| bad("no HTTP response"))?;
    let head = String::from_utf8_lossy(&raw[..split]).into_owned();
    let mut lines = head.lines();
    let status = lines
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| bad("no HTTP status"))?;
    let mut session = None;
    let mut chunked = false;
    for l in lines {
        let Some((k, v)) = l.split_once(':') else {
            continue;
        };
        let v = v.trim();
        match k.to_ascii_lowercase().as_str() {
            "mcp-session-id" => session = Some(v.to_string()),
            "transfer-encoding" => chunked = v.eq_ignore_ascii_case("chunked"),
            _ => {}
        }
    }
    let rest = &raw[split + 4..];
    let body = if chunked {
        unchunk(rest).ok_or_else(|| bad("bad chunked body"))?
    } else {
        rest.to_vec()
    };
    Ok(Response {
        status,
        session,
        body,
    })
}

fn unchunk(mut b: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    loop {
        let eol = b.windows(2).position(|w| w == b"\r\n")?;
        let size = usize::from_str_radix(
            std::str::from_utf8(&b[..eol])
                .ok()?
                .split(';')
                .next()?
                .trim(),
            16,
        )
        .ok()?;
        b = &b[eol + 2..];
        if size == 0 {
            return Some(out);
        }
        out.extend_from_slice(b.get(..size)?);
        b = b.get(size + 2..)?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{start, transport::AudioMode, Options};
    use tokio::io::{duplex, split, BufReader, DuplexStream, ReadHalf, WriteHalf};

    fn opts(name: &str) -> Options {
        let data =
            std::env::temp_dir().join(format!("studio-bridge-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        Options {
            port: 0,
            data,
            audio: AudioMode::Silent,
            ..Default::default()
        }
    }

    /// A bridge to the studio in `data`, and the two ends of the client's pipe to it.
    async fn bridged(
        data: &std::path::Path,
        token: Option<&str>,
    ) -> (
        tokio::task::JoinHandle<anyhow::Result<()>>,
        WriteHalf<DuplexStream>,
        tokio::io::Lines<BufReader<ReadHalf<DuplexStream>>>,
    ) {
        let url = datalock::holder(data)
            .and_then(|h| h.url)
            .expect("a studio runs");
        let target = Target {
            data: data.to_path_buf(),
            url,
            token: token.map(str::to_string),
        };
        let (client, server) = duplex(1 << 16);
        let (server_in, server_out) = split(server);
        let (client_in, client_out) = split(client);
        let task = tokio::spawn(serve_until(
            target,
            BufReader::new(server_in),
            server_out,
            std::future::pending(),
        ));
        (task, client_out, BufReader::new(client_in).lines())
    }

    async fn ask(
        w: &mut WriteHalf<DuplexStream>,
        r: &mut tokio::io::Lines<BufReader<ReadHalf<DuplexStream>>>,
        msg: Value,
    ) -> Value {
        w.write_all(format!("{msg}\n").as_bytes()).await.unwrap();
        let line = tokio::time::timeout(Duration::from_secs(30), r.next_line())
            .await
            .expect("answered")
            .unwrap()
            .expect("a reply");
        serde_json::from_str(&line).unwrap()
    }

    fn init() -> Value {
        json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize",
                "params": { "clientInfo": { "name": "bridged" } } })
    }

    fn tempo(bpm: f64) -> Value {
        json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {
            "name": "execute",
            "arguments": { "commands": [{ "type": "set_tempo", "bpm": bpm }] } } })
    }

    #[tokio::test]
    async fn reaches_the_running_studio_through_its_lock_file() {
        let o = opts("reach");
        let running = start(&o).await.unwrap();
        let (task, mut w, mut r) = bridged(&o.data, None).await;
        assert_eq!(ask(&mut w, &mut r, init()).await["id"], 1);
        w.write_all(b"{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n")
            .await
            .unwrap();
        let reply = ask(&mut w, &mut r, tempo(97.0)).await;
        assert_eq!(reply["id"], 2, "{reply}");
        assert!(reply.get("error").is_none(), "{reply}");
        // The edit is in the studio the bridge relayed to: the project open in the running app.
        assert_eq!(
            running
                .state
                .studio
                .lock()
                .unwrap()
                .session
                .project()
                .tempo_bpm,
            97.0
        );
        // A line that is not JSON gets a parse error, as without the bridge.
        w.write_all(b"not json\n").await.unwrap();
        let line = r.next_line().await.unwrap().unwrap();
        assert!(line.contains("-32700"), "{line}");
        w.shutdown().await.unwrap();
        task.await.unwrap().unwrap();
        running.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn finds_the_studio_again_after_it_restarts_elsewhere() {
        let o = opts("restart");
        let first = start(&o).await.unwrap();
        let (task, mut w, mut r) = bridged(&o.data, None).await;
        ask(&mut w, &mut r, init()).await;
        let was = first.addr;
        first.shutdown().await.unwrap();
        // A new run takes whatever port is free; the old session id means nothing to it.
        let second = start(&o).await.unwrap();
        assert_ne!(second.addr, was);
        let reply = ask(&mut w, &mut r, tempo(88.0)).await;
        assert!(reply.get("error").is_none(), "{reply}");
        assert_eq!(
            second
                .state
                .studio
                .lock()
                .unwrap()
                .session
                .project()
                .tempo_bpm,
            88.0
        );
        w.shutdown().await.unwrap();
        task.await.unwrap().unwrap();
        second.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn sends_the_token_a_guarded_studio_wants() {
        let o = Options {
            auth_token: Some("s3cret".into()),
            ..opts("token")
        };
        let running = start(&o).await.unwrap();
        let (task, mut w, mut r) = bridged(&o.data, None).await;
        let refused = ask(&mut w, &mut r, init()).await;
        assert!(
            refused["error"]["message"]
                .as_str()
                .unwrap()
                .contains("token"),
            "{refused}"
        );
        w.shutdown().await.unwrap();
        task.await.unwrap().unwrap();
        let (task, mut w, mut r) = bridged(&o.data, Some("s3cret")).await;
        assert!(ask(&mut w, &mut r, init()).await.get("error").is_none());
        w.shutdown().await.unwrap();
        task.await.unwrap().unwrap();
        running.shutdown().await.unwrap();
    }

    /// A studio that takes a call and drops the connection without answering, then answers
    /// whatever comes next: the call must not be sent twice.
    #[tokio::test]
    async fn a_call_the_studio_may_have_applied_is_not_sent_again() {
        let o = opts("dropped");
        std::fs::create_dir_all(&o.data).unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let _lock = datalock::DataLock::acquire(&o.data, &format!("on {url}")).unwrap();
        let seen = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let count = seen.clone();
        tokio::spawn(async move {
            while let Ok((mut c, _)) = listener.accept().await {
                count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let mut buf = vec![0u8; 4096];
                let _ = c.read(&mut buf).await;
                // Closed without a reply.
            }
        });
        let (task, mut w, mut r) = bridged(&o.data, None).await;
        let reply = ask(&mut w, &mut r, tempo(90.0)).await;
        assert!(
            reply["error"]["message"]
                .as_str()
                .unwrap()
                .contains("may or may not"),
            "{reply}"
        );
        assert_eq!(
            seen.load(std::sync::atomic::Ordering::SeqCst),
            1,
            "sent once"
        );
        w.shutdown().await.unwrap();
        task.await.unwrap().unwrap();
    }

    #[test]
    fn decodes_chunked_bodies_and_wildcard_addresses() {
        assert_eq!(
            unchunk(b"4\r\nwiki\r\n5\r\npedia\r\n0\r\n\r\n").unwrap(),
            b"wikipedia"
        );
        assert_eq!(dial("0.0.0.0:7340"), "127.0.0.1:7340");
        assert_eq!(dial("127.0.0.1:7340"), "127.0.0.1:7340");
    }
}
