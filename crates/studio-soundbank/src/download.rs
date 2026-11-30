//! Downloading a bank, explicitly and safely.
//!
//! Nothing here runs unless someone asks for that bank. The licence must allow redistribution;
//! the URL must be https (plain http only to loopback, for tests) and not point at a private
//! address; redirects are followed by hand and checked at every hop; the size is capped and the
//! stream cut when it exceeds the cap; a hash is checked when the source gives one; the bytes
//! land in a staging folder inside the data dir and move into place only when everything checked
//! out. Archives go through [`crate::archive`], which never runs anything.
//!
//! Downloads run on their own thread ([`Downloads`]): never on the audio thread, never inside a
//! tool call that must answer quickly.

use crate::archive;
use crate::library::{self, Library};
use crate::model::*;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs;
use std::io::{Read, Write};
use std::net::IpAddr;
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};

/// How the error of a download whose SHA-256 is not the pinned one starts (see
/// [`is_hash_mismatch`]).
const HASH_MISMATCH: &str = "the download's SHA-256 is";

/// Whether `err`, from [`download`], is a hash mismatch (as opposed to a network or archive
/// failure): a build that bundles sets fails on this one and only warns on the others.
pub fn is_hash_mismatch(err: &str) -> bool {
    err.starts_with(HASH_MISMATCH)
}

/// The most a download may be when the source does not say how big it is.
pub const MAX_DOWNLOAD: u64 = 2 << 30;
const REDIRECTS: usize = 5;

/// Opens a URL for reading. The real one speaks https; tests give files and fakes.
pub trait Fetch: Send + Sync {
    /// The body of `url` and its declared length, if known. The caller has checked the URL.
    fn open(&self, url: &str) -> Result<(Box<dyn Read + Send>, Option<u64>), String>;
}

/// https (and loopback http) through `ureq`, following redirects by hand.
pub struct HttpFetch;

impl Fetch for HttpFetch {
    fn open(&self, url: &str) -> Result<(Box<dyn Read + Send>, Option<u64>), String> {
        // A big bank on a slow link takes hours; a stalled one is the user's to cancel.
        http_open(url, std::time::Duration::from_secs(3 * 3600)).map_err(|e| e.message)
    }
}

/// Why a request failed: the HTTP status when the server answered with one.
#[derive(Debug, Clone)]
pub struct HttpError {
    pub status: Option<u16>,
    pub message: String,
}

/// The name the studio's downloads and the discovery scraper give themselves: generic, no
/// personal details.
pub const USER_AGENT: &str = "nervess-studio-soundbanks";

/// GETs `url` over https (or loopback http), following redirects by hand and checking every hop
/// the way a download is checked. `body_timeout` bounds the wait for the body.
pub(crate) fn http_open(
    url: &str,
    body_timeout: std::time::Duration,
) -> Result<(Box<dyn Read + Send>, Option<u64>), HttpError> {
    http_open_with(
        url,
        body_timeout,
        std::time::Duration::from_secs(60),
        &|_| Ok(()),
    )
}

/// [`http_open`] with the time a server may take to answer (send its response headers).
///
/// `hop(next)` is asked before each redirect is followed: an `Err` stops the request there (the
/// discovery client uses it to apply a site's robots.txt to where a redirect leads).
pub(crate) fn http_open_with(
    url: &str,
    body_timeout: std::time::Duration,
    response_timeout: std::time::Duration,
    hop: &dyn Fn(&str) -> Result<(), String>,
) -> Result<(Box<dyn Read + Send>, Option<u64>), HttpError> {
    let fail = |message: String| HttpError {
        status: None,
        message,
    };
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_connect(Some(std::time::Duration::from_secs(20)))
        // A server that accepts the connection and never answers must not hold a download or a
        // discovery run for ever (ureq waits without end for the response by default).
        .timeout_send_request(Some(std::time::Duration::from_secs(30)))
        .timeout_recv_response(Some(response_timeout))
        .timeout_recv_body(Some(body_timeout))
        .user_agent(USER_AGENT)
        .build()
        .into();
    let start = url.to_string();
    let mut url = start.clone();
    for n in 0..=REDIRECTS {
        check_url(&url).map_err(fail)?;
        if n > 0 && !hop_allowed(&start, &url) {
            return Err(fail(format!("`{url}`: a redirect may only lead to https")));
        }
        let resp = agent
            .get(&url)
            .call()
            .map_err(|e| fail(format!("{url}: {e}")))?;
        let status = resp.status().as_u16();
        if matches!(status, 301 | 302 | 303 | 307 | 308) {
            let loc = resp
                .headers()
                .get("location")
                .and_then(|v| v.to_str().ok())
                .ok_or_else(|| fail("a redirect without a Location".into()))?;
            url = resolve_location(&url, loc);
            hop(&url).map_err(fail)?;
            continue;
        }
        if status != 200 {
            return Err(HttpError {
                status: Some(status),
                message: format!("{url}: the server answered {status}"),
            });
        }
        let len = resp
            .headers()
            .get("content-length")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse().ok());
        let (_, body) = resp.into_parts();
        return Ok((Box::new(body.into_reader()), len));
    }
    Err(fail("too many redirects".into()))
}

/// Whether a redirect from a download that began at `start` may go to `next`: to https always;
/// to plain http only when the download itself began at a loopback http address (a local test
/// server), never when a server out there sends it back to this machine.
pub(crate) fn hop_allowed(start: &str, next: &str) -> bool {
    let https = |u: &str| u.to_ascii_lowercase().starts_with("https://");
    https(next) || !https(start)
}

pub(crate) fn resolve_location(base: &str, loc: &str) -> String {
    if loc.contains("://") {
        return loc.to_string();
    }
    let (scheme, rest) = base.split_once("://").unwrap_or(("https", base));
    let host = rest.split('/').next().unwrap_or(rest);
    if loc.starts_with('/') {
        format!("{scheme}://{host}{loc}")
    } else {
        let dir = base.rsplit_once('/').map(|(d, _)| d).unwrap_or(base);
        format!("{dir}/{loc}")
    }
}

/// Refuses a URL that is not https (or http to loopback), carries credentials, or names a
/// private or link-local address.
pub fn check_url(url: &str) -> Result<(), String> {
    let (scheme, rest) = url
        .split_once("://")
        .ok_or_else(|| format!("`{url}` is not an http(s) URL"))?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') || authority.contains('\\') {
        return Err(format!("`{url}`: a URL with no host, or with credentials"));
    }
    let host = if let Some(v6) = authority.strip_prefix('[') {
        v6.split(']').next().unwrap_or("")
    } else {
        authority.split(':').next().unwrap_or("")
    };
    let ip: Option<IpAddr> = host.parse().ok();
    let loopback = host.eq_ignore_ascii_case("localhost")
        || ip.is_some_and(|i| {
            i.is_loopback()
                || matches!(i, IpAddr::V6(v) if v.to_ipv4_mapped().is_some_and(|m| m.is_loopback()))
        });
    match scheme.to_ascii_lowercase().as_str() {
        "https" if loopback => Err("a download may not come from this machine over https".into()),
        "https" => {
            if let Some(ip) = ip {
                if !public(ip) {
                    return Err(format!("`{host}` is not a public address"));
                }
            }
            Ok(())
        }
        "http" if loopback => Ok(()),
        "http" => Err(format!("`{url}`: only https downloads are allowed")),
        other => Err(format!("`{other}:` URLs are not downloaded")),
    }
}

fn public(ip: IpAddr) -> bool {
    // `::ffff:10.0.0.1` is 10.0.0.1: judged as the IPv4 address it carries.
    let ip = match ip {
        IpAddr::V6(v) => v.to_ipv4_mapped().map_or(ip, IpAddr::V4),
        v4 => v4,
    };
    match ip {
        IpAddr::V4(v) => {
            !(v.is_private()
                || v.is_loopback()
                || v.is_link_local()
                || v.is_unspecified()
                || v.is_broadcast())
        }
        IpAddr::V6(v) => {
            !(v.is_loopback()
                || v.is_unspecified()
                || (v.segments()[0] & 0xfe00) == 0xfc00
                || (v.segments()[0] & 0xffc0) == 0xfe80)
        }
    }
}

/// Where a download is.
#[derive(Debug, Clone, PartialEq)]
pub enum Progress {
    Running {
        bytes: u64,
        total: Option<u64>,
        stage: String,
    },
    Done,
    Failed(String),
}

/// Downloads of the library in flight and finished (this process).
#[derive(Default)]
pub struct Downloads {
    jobs: Mutex<HashMap<String, Progress>>,
}

static GLOBAL: OnceLock<Arc<Downloads>> = OnceLock::new();

impl Downloads {
    /// The process-wide registry (the studio, MCP and the plugin share it).
    pub fn global() -> Arc<Downloads> {
        GLOBAL
            .get_or_init(|| Arc::new(Downloads::default()))
            .clone()
    }

    pub fn new() -> Arc<Downloads> {
        Arc::new(Downloads::default())
    }

    fn set(&self, id: &str, p: Progress) {
        self.jobs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(id.into(), p);
    }

    /// The state of the latest download of `id`.
    pub fn progress(&self, id: &str) -> Option<Progress> {
        self.jobs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(id)
            .cloned()
    }

    /// Every download this process has started.
    pub fn all(&self) -> Vec<(String, Progress)> {
        let mut v: Vec<_> = self
            .jobs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        v.sort_by(|a, b| a.0.cmp(&b.0));
        v
    }

    /// Starts downloading `id` on a thread. Refused at once for what `check` refuses (no such
    /// bank, a licence that does not allow it, no source) and when one is already running.
    pub fn start(
        self: &Arc<Self>,
        lib: &Library,
        id: &str,
        fetch: Arc<dyn Fetch>,
    ) -> Result<(), String> {
        check(lib, id)?;
        {
            let mut jobs = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
            if matches!(jobs.get(id), Some(Progress::Running { .. })) {
                return Err(format!("`{id}` is already downloading"));
            }
            jobs.insert(
                id.into(),
                Progress::Running {
                    bytes: 0,
                    total: None,
                    stage: "starting".into(),
                },
            );
        }
        let me = self.clone();
        let lib = lib.clone();
        let id = id.to_string();
        std::thread::Builder::new()
            .name(format!("soundbank-download-{id}"))
            .spawn(move || {
                let me2 = me.clone();
                let id2 = id.clone();
                let result = download(&lib, &id, fetch.as_ref(), &move |bytes, total, stage| {
                    me2.set(
                        &id2,
                        Progress::Running {
                            bytes,
                            total,
                            stage: stage.into(),
                        },
                    )
                });
                me.set(
                    &id,
                    match result {
                        Ok(_) => Progress::Done,
                        Err(e) => Progress::Failed(e),
                    },
                );
            })
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Waits (up to `secs`) for the download of `id` to end.
    pub fn wait(&self, id: &str, secs: u64) -> Option<Progress> {
        let end = std::time::Instant::now() + std::time::Duration::from_secs(secs);
        loop {
            let p = self.progress(id);
            if !matches!(p, Some(Progress::Running { .. })) || std::time::Instant::now() >= end {
                return p;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }
}

/// Whether `id` may be downloaded: it exists, its licence allows redistribution, it has a source
/// at an allowed URL.
pub fn check(lib: &Library, id: &str) -> Result<Entry, String> {
    let entry = lib.get(id).ok_or_else(|| format!("no soundbank `{id}`"))?;
    check_entry(&entry)?;
    Ok(entry)
}

/// The rules of [`check`] for an entry that is not in the library (yet).
pub fn check_entry(entry: &Entry) -> Result<(), String> {
    if entry.origin == Origin::Bundled {
        return Err(format!(
            "`{}` is already installed with the app",
            entry.name
        ));
    }
    let src = entry
        .source
        .as_ref()
        .filter(|s| !s.url.is_empty())
        .ok_or_else(|| {
            format!(
                "`{}` has no download source (it is linked from disk)",
                entry.name
            )
        })?;
    if !entry.licence.redistributable() {
        return Err(format!(
            "`{}` has the licence `{}`, which does not allow redistributing it: link it from your own disk instead",
            entry.name, entry.licence.id
        ));
    }
    check_url(&src.url)?;
    Ok(())
}

/// Downloads and unpacks a bank into the library, then records it. `progress(bytes, total,
/// stage)` is called as it goes.
pub fn download(
    lib: &Library,
    id: &str,
    fetch: &dyn Fetch,
    progress: &dyn Fn(u64, Option<u64>, &str),
) -> Result<Entry, String> {
    let mut entry = check(lib, id)?;
    let src = entry.source.clone().expect("checked");
    let banks = lib.banks_dir();
    let stage = banks.join(format!(".staging-{id}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&stage);
    fs::create_dir_all(&stage).map_err(|e| format!("soundbank download: {e}"))?;
    let result = (|| -> Result<Entry, String> {
        let part = stage.join("download.part");
        let sha = fetch_to(fetch, &src, &part, progress)?;
        if !src.sha256.is_empty() && !src.sha256.eq_ignore_ascii_case(&sha) {
            return Err(format!(
                "{HASH_MISMATCH} {sha}, not the {} the catalog expects: discarded",
                src.sha256
            ));
        }
        let out = stage.join("bank");
        progress(0, None, "unpacking");
        match src.archive {
            Archive::None => {
                fs::create_dir_all(&out).map_err(|e| e.to_string())?;
                let name = if entry.file.is_empty() || entry.file.contains('/') {
                    url_file_name(&src.url)
                } else {
                    entry.file.clone()
                };
                let dest = archive::safe_join(&out, &name)?;
                if !archive::inert(&dest) {
                    return Err(format!("`{name}` is not a soundbank file"));
                }
                fs::rename(&part, &dest).map_err(|e| e.to_string())?;
            }
            kind => {
                let st = archive::extract(&part, kind, &out)?;
                if st.files == 0 {
                    return Err("the archive held no sound files".into());
                }
            }
        }
        // Where the main file is.
        if matches!(entry.format, Format::Sf2 | Format::Sfz) {
            let wanted = library::join_inside(&out, &entry.file)?;
            if entry.file.is_empty() || !wanted.is_file() {
                match library::find_main(&out)? {
                    Some((f, rel)) if f == entry.format => entry.file = rel,
                    _ => {
                        let wanted = if entry.file.is_empty() {
                            format!("a single .{} file", entry.format.as_str())
                        } else {
                            format!("`{}`", entry.file)
                        };
                        return Err(format!("the archive has no {wanted}"));
                    }
                }
            }
        }
        let main = if entry.file.is_empty() {
            out.clone()
        } else {
            library::join_inside(&out, &entry.file)?
        };
        if !main.exists() {
            return Err("the bank's main file is not in the download".into());
        }
        entry.sha256 = if main.is_file() {
            library::sha256_file(&main)?
        } else {
            String::new()
        };
        entry.size_bytes = library::dir_size(&out);
        // Into place.
        let dest = banks.join(id);
        let _ = fs::remove_dir_all(&dest);
        fs::rename(&out, &dest).map_err(|e| format!("soundbank download: {e}"))?;
        entry.origin = Origin::Downloaded;
        lib.put(entry.clone())?;
        Ok(entry)
    })();
    let _ = fs::remove_dir_all(&stage);
    result
}

fn url_file_name(url: &str) -> String {
    url.split(['?', '#'])
        .next()
        .unwrap_or(url)
        .rsplit('/')
        .next()
        .unwrap_or("bank")
        .to_string()
}

/// Streams the source to `part`, enforcing the size cap; returns the SHA-256 (hex).
fn fetch_to(
    fetch: &dyn Fetch,
    src: &Source,
    part: &Path,
    progress: &dyn Fn(u64, Option<u64>, &str),
) -> Result<String, String> {
    let (mut body, declared) = fetch.open(&src.url)?;
    let total = declared.or((src.size > 0).then_some(src.size));
    let cap = if src.size > 0 {
        src.size + src.size / 10 + (1 << 20)
    } else {
        MAX_DOWNLOAD
    };
    if let Some(d) = declared {
        if d > cap {
            return Err(format!(
                "the server announces {d} bytes; the limit for this bank is {cap}"
            ));
        }
    }
    let mut out = fs::File::create(part).map_err(|e| e.to_string())?;
    let mut hash = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    let mut got = 0u64;
    let mut last = 0u64;
    loop {
        let n = body.read(&mut buf).map_err(|e| format!("download: {e}"))?;
        if n == 0 {
            break;
        }
        got += n as u64;
        if got > cap {
            return Err(format!(
                "the download passed its size limit ({cap} bytes): stopped"
            ));
        }
        hash.update(&buf[..n]);
        out.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        if got - last >= 1 << 20 {
            last = got;
            progress(got, total, "downloading");
        }
    }
    out.flush().map_err(|e| e.to_string())?;
    if let Some(d) = declared {
        if got != d {
            return Err(format!("the download stopped at {got} of {d} bytes"));
        }
    }
    progress(got, total, "downloaded");
    Ok(library::hex(&hash.finalize()))
}
