//! Who may talk to the studio: one layer around every route (HTTP API, `/ws`, `/mcp`, the UI).
//!
//! - **Auth token** (`auth_token` in the config file, `--token`, `NERVESS_STUDIO_TOKEN`):
//!   when set, every request carries it as `Authorization: Bearer <token>`, as `?token=<token>`
//!   (WebSockets from a browser, or the first visit to the UI) or in the `nervess_token` cookie,
//!   which a request carrying the token in the query sets, so the UI keeps working after
//!   `http://host:7340/?token=...` is opened once. Binding beyond localhost requires one.
//! - **Host check** (DNS rebinding): without a token the studio only answers requests whose
//!   `Host` is localhost or a loopback address, so a web page cannot rename its own site to
//!   127.0.0.1 and drive the studio.
//! - **Origin check and CORS**: a browser request from another site is refused (403) unless
//!   its origin is the studio's own, a loopback one (the UI's dev server, the desktop shell) or
//!   listed in `allowed_origins` / `--allow-origin`. Those get CORS headers, preflights
//!   included; requests without `Origin` (agents, curl) are not browsers and pass.
//! - **Throttling**: a client (by IP) that sends a wrong or missing token [`MAX_FAILURES`] times
//!   within [`FAILURE_WINDOW`] gets 429 with `Retry-After` until the window has passed, so a
//!   token cannot be guessed at network speed.
//! - **Body size**: request bodies above `max_body_mb` (`--max-body-mb`, 64 MB by default) are
//!   refused with 413; routes that take more (sample uploads) set their own limit.

use axum::extract::{ConnectInfo, DefaultBodyLimit, Request, State};
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::Router;
use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Answered without the token (the Host and Origin checks still apply).
pub const HEALTH_PATH: &str = "/api/health";

/// The cookie the UI's requests carry the token in.
pub const COOKIE: &str = "nervess_token";

/// What the layer enforces.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Policy {
    /// The token every request must carry; `None` lets local requests in without one.
    pub token: Option<String>,
    /// Origins allowed besides the studio's own and loopback ones, as `scheme://host[:port]`.
    pub allowed_origins: Vec<String>,
    /// The largest request body accepted, in bytes.
    pub max_body_bytes: usize,
}

/// The token in `path`: its first line, trimmed. An empty or unreadable file is an error; on
/// Unix a file others can read gets a warning on stderr.
pub fn read_token_file(path: &std::path::Path) -> anyhow::Result<String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| anyhow::anyhow!("token file {}: {e}", path.display()))?;
    let token = text.lines().next().unwrap_or("").trim().to_string();
    if token.is_empty() {
        anyhow::bail!("token file {} is empty", path.display());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(m) = std::fs::metadata(path) {
            if m.permissions().mode() & 0o077 != 0 {
                eprintln!(
                    "warning: token file {} can be read by other users (chmod 600 it)",
                    path.display()
                );
            }
        }
    }
    Ok(token)
}

/// Whether listening on `addr` reaches beyond this machine.
pub fn is_public(addr: IpAddr) -> bool {
    !addr.is_loopback()
}

/// Refuses to serve beyond localhost without a token.
pub fn check_bind(addr: IpAddr, token: Option<&str>) -> anyhow::Result<()> {
    if is_public(addr) && token.is_none_or(str::is_empty) {
        anyhow::bail!(
            "listening on {addr} reaches other machines: set an auth token \
             (auth_token in the config file, --token or NERVESS_STUDIO_TOKEN), \
             or bind to 127.0.0.1"
        );
    }
    Ok(())
}

/// Wraps `app` (every route) with the policy.
pub fn layer(app: Router, policy: Policy) -> Router {
    let limit = policy.max_body_bytes;
    let guarded = Arc::new(Guarded {
        policy,
        failures: Mutex::new(HashMap::new()),
    });
    app.layer(axum::middleware::from_fn_with_state(guarded, guard))
        .layer(DefaultBodyLimit::max(limit))
}

/// Wrong-token attempts from one client within this window...
pub const FAILURE_WINDOW: Duration = Duration::from_secs(60);
/// ...beyond this many get 429 until the window has passed.
pub const MAX_FAILURES: u32 = 10;

struct Guarded {
    policy: Policy,
    /// Per client: wrong-token attempts and when the first of them was.
    failures: Mutex<HashMap<IpAddr, (u32, Instant)>>,
}

impl Guarded {
    /// Seconds until `ip` may try again, when it is throttled.
    fn throttled(&self, ip: IpAddr, now: Instant) -> Option<u64> {
        let mut f = self.failures.lock().unwrap_or_else(|e| e.into_inner());
        let &(count, since) = f.get(&ip)?;
        let elapsed = now.duration_since(since);
        if elapsed >= FAILURE_WINDOW {
            f.remove(&ip);
            return None;
        }
        (count >= MAX_FAILURES).then(|| (FAILURE_WINDOW - elapsed).as_secs().max(1))
    }

    fn failed(&self, ip: IpAddr, now: Instant) {
        let mut f = self.failures.lock().unwrap_or_else(|e| e.into_inner());
        // Forget clients whose window has passed, so the map stays small.
        if f.len() > 1024 {
            f.retain(|_, (_, since)| now.duration_since(*since) < FAILURE_WINDOW);
        }
        let e = f.entry(ip).or_insert((0, now));
        if now.duration_since(e.1) >= FAILURE_WINDOW {
            *e = (0, now);
        }
        e.0 += 1;
    }
}

async fn guard(State(g): State<Arc<Guarded>>, req: Request, next: Next) -> Response {
    let p = &g.policy;
    // The client's address, when served with connect info (not in router-level tests).
    let client = req
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|c| c.0.ip());
    let headers = req.headers();
    let origin = headers
        .get(header::ORIGIN)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let host = headers
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    // No Host at all (HTTP/1.0) is no rebinding: a browser always sends one.
    if p.token.is_none() && !host.is_empty() && !is_loopback_host(host) {
        return refuse(StatusCode::FORBIDDEN, "this studio only answers localhost");
    }
    let cors = match &origin {
        None => None,
        Some(o) if origin_allowed(o, host, &p.allowed_origins) => Some(o.clone()),
        Some(o) => return refuse(StatusCode::FORBIDDEN, format!("origin {o} is not allowed")),
    };
    if req.method() == Method::OPTIONS && headers.contains_key("access-control-request-method") {
        let mut resp = StatusCode::NO_CONTENT.into_response();
        add_cors(resp.headers_mut(), cors.as_deref(), true);
        return resp;
    }
    if let Some(len) = headers
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<u64>().ok())
    {
        // Routes with a larger limit of their own (sample uploads) check it themselves.
        if len > p.max_body_bytes as u64 && !req.uri().path().starts_with("/api/samples") {
            let mut resp = refuse(StatusCode::PAYLOAD_TOO_LARGE, "request body too large");
            add_cors(resp.headers_mut(), cors.as_deref(), false);
            return resp;
        }
    }
    let mut set_cookie = false;
    // The health check says only that the studio is up, so supervisors and load balancers
    // can ask without the token.
    let open = req.uri().path() == HEALTH_PATH && req.method() == Method::GET;
    if let Some(token) = p.token.as_ref().filter(|_| !open) {
        let now = Instant::now();
        if let Some(wait) = client.and_then(|ip| g.throttled(ip, now)) {
            let mut resp = refuse(
                StatusCode::TOO_MANY_REQUESTS,
                format!("too many wrong auth tokens; try again in {wait} s"),
            );
            if let Ok(v) = HeaderValue::from_str(&wait.to_string()) {
                resp.headers_mut().insert(header::RETRY_AFTER, v);
            }
            add_cors(resp.headers_mut(), cors.as_deref(), false);
            return resp;
        }
        let query = query_token(req.uri().query());
        let ok = bearer(headers).is_some_and(|t| same(t, token))
            || cookie(headers).is_some_and(|t| same(t, token))
            || query.as_deref().is_some_and(|t| same(t, token));
        if !ok {
            if let Some(ip) = client {
                g.failed(ip, now);
                tracing::warn!(%ip, path = req.uri().path(), "wrong or missing auth token");
            }
            let mut resp = refuse(StatusCode::UNAUTHORIZED, "missing or wrong auth token");
            resp.headers_mut().insert(
                header::WWW_AUTHENTICATE,
                HeaderValue::from_static("Bearer realm=\"nervess-studio\""),
            );
            add_cors(resp.headers_mut(), cors.as_deref(), false);
            return resp;
        }
        set_cookie = query.is_some();
    }
    let path = req.uri().path().to_string();
    // A page opened with ?token=: set the cookie and send the browser to the same page without
    // the token, so it stays out of the address bar, history and bookmarks.
    let page = !["/api", "/ws", "/mcp"].iter().any(|p| path.starts_with(p));
    let mut resp = if set_cookie && page && req.method() == Method::GET {
        let rest = without_token(req.uri().query());
        let to = if rest.is_empty() {
            path.clone()
        } else {
            format!("{path}?{rest}")
        };
        let mut r = StatusCode::SEE_OTHER.into_response();
        if let Ok(v) = HeaderValue::from_str(&to) {
            r.headers_mut().insert(header::LOCATION, v);
        }
        r
    } else {
        next.run(req).await
    };
    add_cors(resp.headers_mut(), cors.as_deref(), false);
    add_security_headers(resp.headers_mut(), page);
    if set_cookie {
        if let Some(token) = &p.token {
            let c = format!("{COOKIE}={token}; Path=/; HttpOnly; SameSite=Strict");
            if let Ok(v) = HeaderValue::from_str(&c) {
                resp.headers_mut().append(header::SET_COOKIE, v);
            }
        }
    }
    resp
}

/// Headers every answer carries unless the route set its own: no MIME sniffing, no framing by
/// other sites (clickjacking), no referrer (a URL can hold `?token=`), and API answers are not
/// cached.
fn add_security_headers(h: &mut HeaderMap, page: bool) {
    let mut set = |name: header::HeaderName, value: &'static str| {
        h.entry(name).or_insert(HeaderValue::from_static(value));
    };
    set(header::X_CONTENT_TYPE_OPTIONS, "nosniff");
    set(header::X_FRAME_OPTIONS, "DENY");
    set(header::REFERRER_POLICY, "no-referrer");
    if !page {
        set(header::CACHE_CONTROL, "no-store");
    }
}

/// The query without its `token=` pair.
fn without_token(query: Option<&str>) -> String {
    query
        .unwrap_or("")
        .split('&')
        .filter(|kv| !kv.is_empty() && !kv.starts_with("token="))
        .collect::<Vec<_>>()
        .join("&")
}

fn refuse(status: StatusCode, message: impl std::fmt::Display) -> Response {
    crate::routes::error(status, message)
}

fn add_cors(h: &mut HeaderMap, origin: Option<&str>, preflight: bool) {
    h.append(header::VARY, HeaderValue::from_static("Origin"));
    let Some(Ok(origin)) = origin.map(HeaderValue::from_str) else {
        return;
    };
    h.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, origin);
    h.insert(
        header::ACCESS_CONTROL_ALLOW_CREDENTIALS,
        HeaderValue::from_static("true"),
    );
    h.insert(
        header::ACCESS_CONTROL_EXPOSE_HEADERS,
        HeaderValue::from_static("mcp-session-id"),
    );
    if preflight {
        h.insert(
            header::ACCESS_CONTROL_ALLOW_METHODS,
            HeaderValue::from_static("GET, POST, PUT, PATCH, DELETE, OPTIONS"),
        );
        h.insert(
            header::ACCESS_CONTROL_ALLOW_HEADERS,
            HeaderValue::from_static(
                "authorization, content-type, mcp-session-id, mcp-protocol-version, last-event-id",
            ),
        );
        h.insert(
            header::ACCESS_CONTROL_MAX_AGE,
            HeaderValue::from_static("600"),
        );
    }
}

/// `localhost`, `*.localhost` and loopback addresses, with or without a port.
fn is_loopback_name(host: &str) -> bool {
    let host = host.trim_end_matches('.');
    if host.eq_ignore_ascii_case("localhost") || host.to_ascii_lowercase().ends_with(".localhost") {
        return true;
    }
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    bare.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

/// The host part of a `Host` header (`name:port`, `[::1]:port`).
fn host_name(host: &str) -> &str {
    if let Some(rest) = host.strip_prefix('[') {
        return rest.split(']').next().unwrap_or(rest);
    }
    match host.rsplit_once(':') {
        Some((name, port)) if port.chars().all(|c| c.is_ascii_digit()) => name,
        _ => host,
    }
}

fn is_loopback_host(host: &str) -> bool {
    is_loopback_name(host_name(host))
}

/// The studio's own origin (the `Host` it was reached at), a loopback one, or a listed one.
fn origin_allowed(origin: &str, host: &str, allowed: &[String]) -> bool {
    let origin = origin.trim_end_matches('/');
    if allowed
        .iter()
        .any(|a| a == "*" || a.trim_end_matches('/').eq_ignore_ascii_case(origin))
    {
        return true;
    }
    let Some((_, authority)) = origin.split_once("://") else {
        return false;
    };
    (!host.is_empty() && authority.eq_ignore_ascii_case(host)) || is_loopback_host(authority)
}

fn bearer(h: &HeaderMap) -> Option<&str> {
    let v = h.get(header::AUTHORIZATION)?.to_str().ok()?;
    let (scheme, token) = v.split_once(' ')?;
    scheme
        .eq_ignore_ascii_case("bearer")
        .then_some(token.trim())
}

fn cookie(h: &HeaderMap) -> Option<&str> {
    h.get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .find_map(|kv| kv.trim().strip_prefix(COOKIE)?.strip_prefix('='))
}

fn query_token(query: Option<&str>) -> Option<String> {
    query?
        .split('&')
        .find_map(|kv| kv.strip_prefix("token="))
        .map(percent_decode)
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = (b[i] == b'%')
            .then(|| s.get(i + 1..i + 3))
            .flatten()
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        match (hex, b[i]) {
            (Some(v), _) => {
                out.push(v);
                i += 3;
                continue;
            }
            (None, b'+') => out.push(b' '),
            (None, c) => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Compares in time that does not depend on where the strings differ.
fn same(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::{to_bytes, Body};
    use axum::routing::{get, post};
    use tower::ServiceExt;

    fn app(token: Option<&str>, allowed: &[&str]) -> Router {
        let routes = Router::new().route("/api/x", get(|| async { "ok" })).route(
            "/api/up",
            post(|b: axum::body::Bytes| async move { b.len().to_string() }),
        );
        layer(
            routes,
            Policy {
                token: token.map(str::to_string),
                allowed_origins: allowed.iter().map(|s| s.to_string()).collect(),
                max_body_bytes: 1024,
            },
        )
    }

    async fn send(app: &Router, req: axum::http::request::Builder, body: Body) -> Response {
        app.clone().oneshot(req.body(body).unwrap()).await.unwrap()
    }

    fn get_req(uri: &str) -> axum::http::request::Builder {
        Request::builder()
            .uri(uri)
            .header(header::HOST, "127.0.0.1:7340")
    }

    #[tokio::test]
    async fn local_requests_pass_without_a_token_rebound_hosts_do_not() {
        let a = app(None, &[]);
        assert_eq!(
            send(&a, get_req("/api/x"), Body::empty()).await.status(),
            200
        );
        let rebound = Request::builder()
            .uri("/api/x")
            .header(header::HOST, "evil.example:7340");
        assert_eq!(send(&a, rebound, Body::empty()).await.status(), 403);
        let local = Request::builder()
            .uri("/api/x")
            .header(header::HOST, "[::1]:7340");
        assert_eq!(send(&a, local, Body::empty()).await.status(), 200);
    }

    #[tokio::test]
    async fn the_token_comes_as_bearer_cookie_or_query() {
        let a = app(Some("s3cret"), &[]);
        let r = send(&a, get_req("/api/x"), Body::empty()).await;
        assert_eq!(r.status(), 401);
        assert!(r.headers().contains_key(header::WWW_AUTHENTICATE));
        let wrong = get_req("/api/x").header(header::AUTHORIZATION, "Bearer nope");
        assert_eq!(send(&a, wrong, Body::empty()).await.status(), 401);
        let bearer = get_req("/api/x").header(header::AUTHORIZATION, "Bearer s3cret");
        assert_eq!(send(&a, bearer, Body::empty()).await.status(), 200);
        let cookie = get_req("/api/x").header(header::COOKIE, "a=b; nervess_token=s3cret");
        assert_eq!(send(&a, cookie, Body::empty()).await.status(), 200);
        let r = send(&a, get_req("/api/x?token=s3cret"), Body::empty()).await;
        assert_eq!(
            r.status(),
            200,
            "the API answers; only pages are redirected"
        );
        let set = r.headers()[header::SET_COOKIE].to_str().unwrap();
        assert!(
            set.starts_with("nervess_token=s3cret;") && set.contains("HttpOnly"),
            "{set}"
        );
        // With a token, any Host is fine (that is what binding beyond localhost is for).
        let lan = Request::builder()
            .uri("/api/x")
            .header(header::HOST, "192.168.1.5:7340")
            .header(header::AUTHORIZATION, "bearer s3cret");
        assert_eq!(send(&a, lan, Body::empty()).await.status(), 200);
    }

    #[tokio::test]
    async fn foreign_origins_are_refused_allowed_ones_get_cors() {
        let a = app(None, &["https://studio.example"]);
        let foreign = get_req("/api/x").header(header::ORIGIN, "https://evil.example");
        assert_eq!(send(&a, foreign, Body::empty()).await.status(), 403);
        let own = get_req("/api/x").header(header::ORIGIN, "http://127.0.0.1:7340");
        assert_eq!(send(&a, own, Body::empty()).await.status(), 200);
        let dev = get_req("/api/x").header(header::ORIGIN, "http://localhost:5173");
        let r = send(&a, dev, Body::empty()).await;
        assert_eq!(r.status(), 200);
        assert_eq!(
            r.headers()[header::ACCESS_CONTROL_ALLOW_ORIGIN],
            "http://localhost:5173"
        );
        let listed = get_req("/api/x").header(header::ORIGIN, "https://studio.example");
        assert_eq!(send(&a, listed, Body::empty()).await.status(), 200);
        assert_eq!(
            send(
                &a,
                get_req("/api/x").header(header::ORIGIN, "null"),
                Body::empty()
            )
            .await
            .status(),
            403
        );
    }

    #[tokio::test]
    async fn preflights_are_answered_before_auth() {
        let a = app(Some("s3cret"), &["https://studio.example"]);
        let pre = get_req("/mcp")
            .method(Method::OPTIONS)
            .header(header::ORIGIN, "https://studio.example")
            .header("access-control-request-method", "POST");
        let r = send(&a, pre, Body::empty()).await;
        assert_eq!(r.status(), 204);
        let h = r.headers();
        assert_eq!(
            h[header::ACCESS_CONTROL_ALLOW_ORIGIN],
            "https://studio.example"
        );
        assert!(h[header::ACCESS_CONTROL_ALLOW_HEADERS]
            .to_str()
            .unwrap()
            .contains("mcp-session-id"));
    }

    #[tokio::test]
    async fn big_bodies_are_refused() {
        let a = app(None, &[]);
        let up = || get_req("/api/up").method(Method::POST);
        let r = send(&a, up(), Body::from(vec![0u8; 100])).await;
        assert_eq!(r.status(), 200);
        // Without a length the extractor's limit stops it; with one, the layer does at once.
        let r = send(&a, up(), Body::from(vec![0u8; 4096])).await;
        assert_eq!(r.status(), 413);
        let sized = up().header(header::CONTENT_LENGTH, "4096");
        let r = send(&a, sized, Body::from(vec![0u8; 4096])).await;
        assert_eq!(r.status(), 413);
        let body = to_bytes(r.into_body(), usize::MAX).await.unwrap();
        assert!(String::from_utf8_lossy(&body).contains("too large"));
    }

    #[test]
    fn binding_beyond_localhost_needs_a_token() {
        assert!(check_bind("127.0.0.1".parse().unwrap(), None).is_ok());
        assert!(check_bind("::1".parse().unwrap(), None).is_ok());
        assert!(check_bind("0.0.0.0".parse().unwrap(), None).is_err());
        assert!(check_bind("0.0.0.0".parse().unwrap(), Some("")).is_err());
        assert!(check_bind("0.0.0.0".parse().unwrap(), Some("t")).is_ok());
    }

    #[test]
    fn helpers() {
        assert_eq!(percent_decode("a%2Bb+c%zz"), "a+b c%zz");
        assert_eq!(query_token(Some("x=1&token=a%3Db")), Some("a=b".into()));
        assert!(same("abc", "abc") && !same("abc", "abd") && !same("abc", "ab"));
        assert!(is_loopback_host("localhost:5173") && is_loopback_host("tauri.localhost"));
        assert!(!is_loopback_host("localhost.evil.example"));
    }

    #[tokio::test]
    async fn repeated_wrong_tokens_from_one_client_are_throttled() {
        let a = app(Some("s3cret"), &[]);
        let from = |ip: [u8; 4], token: &str| {
            let mut req = get_req("/api/x")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap();
            req.extensions_mut()
                .insert(ConnectInfo(SocketAddr::from((ip, 5000))));
            req
        };
        for _ in 0..MAX_FAILURES {
            let r = a
                .clone()
                .oneshot(from([10, 0, 0, 9], "guess"))
                .await
                .unwrap();
            assert_eq!(r.status(), 401);
        }
        let r = a
            .clone()
            .oneshot(from([10, 0, 0, 9], "s3cret"))
            .await
            .unwrap();
        assert_eq!(r.status(), 429, "even the right token waits");
        let wait: u64 = r.headers()[header::RETRY_AFTER]
            .to_str()
            .unwrap()
            .parse()
            .unwrap();
        assert!((1..=60).contains(&wait));
        let other = a
            .clone()
            .oneshot(from([10, 0, 0, 7], "s3cret"))
            .await
            .unwrap();
        assert_eq!(other.status(), 200, "other clients are not affected");
    }

    #[test]
    fn the_window_passes() {
        let g = Guarded {
            policy: Policy::default(),
            failures: Mutex::new(HashMap::new()),
        };
        let ip = IpAddr::from([10, 0, 0, 1]);
        let t0 = Instant::now();
        for _ in 0..MAX_FAILURES {
            g.failed(ip, t0);
        }
        assert!(g.throttled(ip, t0).is_some());
        assert!(g.throttled(ip, t0 + FAILURE_WINDOW).is_none());
        g.failed(ip, t0 + FAILURE_WINDOW);
        assert!(
            g.throttled(ip, t0 + FAILURE_WINDOW).is_none(),
            "a fresh window"
        );
    }

    #[tokio::test]
    async fn a_page_opened_with_the_token_drops_it_from_the_url() {
        let a = app(Some("s3cret"), &[]);
        let r = send(&a, get_req("/?token=s3cret&view=mixer"), Body::empty()).await;
        assert_eq!(r.status(), 303);
        assert_eq!(r.headers()[header::LOCATION], "/?view=mixer");
        assert!(r.headers()[header::SET_COOKIE]
            .to_str()
            .unwrap()
            .starts_with("nervess_token=s3cret"));
        let r = send(&a, get_req("/mixer?token=s3cret"), Body::empty()).await;
        assert_eq!(r.headers()[header::LOCATION], "/mixer");
    }

    #[tokio::test]
    async fn answers_carry_security_headers() {
        let a = app(None, &[]);
        let r = send(&a, get_req("/api/x"), Body::empty()).await;
        let h = r.headers();
        assert_eq!(h[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
        assert_eq!(h[header::X_FRAME_OPTIONS], "DENY");
        assert_eq!(h[header::REFERRER_POLICY], "no-referrer");
        assert_eq!(h[header::CACHE_CONTROL], "no-store");
        let refused = send(
            &a,
            get_req("/api/x").header(header::ORIGIN, "https://evil.example"),
            Body::empty(),
        )
        .await;
        assert_eq!(refused.status(), 403);
        assert_eq!(without_token(Some("token=a&b=1&token=c")), "b=1");
        assert_eq!(without_token(None), "");
    }

    #[tokio::test]
    async fn the_health_check_needs_no_token() {
        let routes = Router::new()
            .route(HEALTH_PATH, get(|| async { "ok" }))
            .route("/api/x", get(|| async { "x" }));
        let a = layer(
            routes,
            Policy {
                token: Some("s3cret".into()),
                max_body_bytes: 1024,
                ..Policy::default()
            },
        );
        assert_eq!(
            send(&a, get_req(HEALTH_PATH), Body::empty()).await.status(),
            200
        );
        assert_eq!(
            send(&a, get_req("/api/x"), Body::empty()).await.status(),
            401
        );
        let post = get_req(HEALTH_PATH).method(Method::POST);
        assert_eq!(send(&a, post, Body::empty()).await.status(), 401);
    }
}
