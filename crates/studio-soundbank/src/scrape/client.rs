//! The polite page fetcher the source adapters read through.
//!
//! One place enforces how the scraper behaves: it names itself with the generic client name,
//! reads each site's robots.txt before anything else (an unreadable one means no fetching that
//! site), never fetches what it disallows, waits between requests to one site (at least its own
//! delay, or the site's `Crawl-delay` when that is longer), caps a page's size, and caches pages
//! on disk so a second run within the cache's lifetime does not touch the site at all.

use super::robots::Robots;
use crate::download::{check_url, http_open_with, HttpError, USER_AGENT};
use crate::library::hex;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::Read;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// The longest crawl delay honoured: a site that asks for more is read more slowly than this
/// anyway, but a run does not stall for minutes between two pages.
const MAX_CRAWL_DELAY: f64 = 30.0;

/// A page, as the adapters get it.
#[derive(Debug, Clone)]
pub struct Page {
    pub body: String,
    /// Served from the cache: the site was not asked.
    pub cached: bool,
}

/// Where adapters get pages from. The real one is [`Polite`]; tests give saved pages.
pub trait Pages: Send + Sync {
    fn get(&self, url: &str) -> Result<Page, String>;
}

/// One raw HTTP GET (the part tests replace).
pub trait RawGet: Send + Sync {
    /// `hop(next)` is asked before a redirect is followed; an `Err` stops the request there.
    fn get(
        &self,
        url: &str,
        max_bytes: usize,
        hop: &dyn Fn(&str) -> Result<(), String>,
    ) -> Result<Vec<u8>, HttpError>;
}

/// https, through the studio's download client (same URL checks, redirects only to https).
pub struct HttpGet;

impl RawGet for HttpGet {
    fn get(
        &self,
        url: &str,
        max_bytes: usize,
        hop: &dyn Fn(&str) -> Result<(), String>,
    ) -> Result<Vec<u8>, HttpError> {
        let (mut body, declared) =
            http_open_with(url, Duration::from_secs(30), Duration::from_secs(60), hop)?;
        let err = |m: String| HttpError {
            status: None,
            message: m,
        };
        if declared.is_some_and(|d| d > max_bytes as u64) {
            return Err(err(format!(
                "{url}: the page is larger than {max_bytes} bytes"
            )));
        }
        let mut out = Vec::new();
        body.by_ref()
            .take(max_bytes as u64 + 1)
            .read_to_end(&mut out)
            .map_err(|e| err(format!("{url}: {e}")))?;
        if out.len() > max_bytes {
            return Err(err(format!(
                "{url}: the page is larger than {max_bytes} bytes"
            )));
        }
        Ok(out)
    }
}

#[derive(Debug, Clone)]
pub struct Options {
    /// The least time between two requests to one site.
    pub delay: Duration,
    /// How long a cached page counts as fresh.
    pub ttl: Duration,
    pub max_bytes: usize,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            delay: Duration::from_secs(2),
            ttl: Duration::from_secs(24 * 3600),
            max_bytes: 4 << 20,
        }
    }
}

#[derive(Serialize, Deserialize)]
struct Cached {
    url: String,
    fetched_at: u64,
    body: String,
}

struct Host {
    robots: Robots,
    last_request: Option<Instant>,
}

/// robots.txt-aware, rate-limited, caching fetcher.
pub struct Polite {
    cache: PathBuf,
    opts: Options,
    raw: Arc<dyn RawGet>,
    hosts: Mutex<HashMap<String, Host>>,
    /// Requests that reached the network (not the cache), for the run's report.
    network: Mutex<u32>,
}

impl Polite {
    pub fn new(cache_dir: PathBuf, opts: Options) -> Polite {
        Polite::with(cache_dir, opts, Arc::new(HttpGet))
    }

    pub fn with(cache_dir: PathBuf, opts: Options, raw: Arc<dyn RawGet>) -> Polite {
        Polite {
            cache: cache_dir,
            opts,
            raw,
            hosts: Mutex::new(HashMap::new()),
            network: Mutex::new(0),
        }
    }

    /// How many requests went to the network so far.
    pub fn network_requests(&self) -> u32 {
        *self.network.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn cache_file(&self, url: &str) -> PathBuf {
        let h = Sha256::digest(url.as_bytes());
        self.cache.join(format!("{}.json", &hex(&h)[..40]))
    }

    fn read_cache(&self, url: &str) -> Option<String> {
        let text = std::fs::read_to_string(self.cache_file(url)).ok()?;
        let c: Cached = serde_json::from_str(&text).ok()?;
        let age = now_secs().saturating_sub(c.fetched_at);
        (c.url == url && age < self.opts.ttl.as_secs()).then_some(c.body)
    }

    fn write_cache(&self, url: &str, body: &str) {
        if std::fs::create_dir_all(&self.cache).is_err() {
            return;
        }
        let c = Cached {
            url: url.into(),
            fetched_at: now_secs(),
            body: body.into(),
        };
        if let Ok(text) = serde_json::to_string(&c) {
            let file = self.cache_file(url);
            let tmp = file.with_extension("tmp");
            if std::fs::write(&tmp, text).is_ok() {
                let _ = std::fs::rename(&tmp, file);
            }
        }
    }

    /// Waits as long as the site's pace asks, then makes one request.
    fn request(
        &self,
        host: &str,
        url: &str,
        hop: &dyn Fn(&str) -> Result<(), String>,
    ) -> Result<Vec<u8>, HttpError> {
        let wait = {
            let hosts = self.hosts.lock().unwrap_or_else(|e| e.into_inner());
            hosts.get(host).and_then(|h| {
                let delay = h.robots.crawl_delay.map_or(self.opts.delay, |c| {
                    Duration::from_secs_f64(c.min(MAX_CRAWL_DELAY)).max(self.opts.delay)
                });
                h.last_request.map(|t| delay.saturating_sub(t.elapsed()))
            })
        };
        if let Some(w) = wait.filter(|w| !w.is_zero()) {
            std::thread::sleep(w);
        }
        let out = self.raw.get(url, self.opts.max_bytes, hop);
        *self.network.lock().unwrap_or_else(|e| e.into_inner()) += 1;
        self.hosts
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entry(host.to_string())
            .or_insert_with(|| Host {
                robots: Robots::allow_all(),
                last_request: None,
            })
            .last_request = Some(Instant::now());
        out
    }

    /// The site's rules, read once per run (and cached like a page).
    fn robots(&self, scheme: &str, host: &str) -> Robots {
        if let Some(h) = self
            .hosts
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(host)
            .filter(|h| h.last_request.is_some() || h.robots != Robots::allow_all())
        {
            return h.robots.clone();
        }
        let url = format!("{scheme}://{host}/robots.txt");
        let robots = match self.read_cache(&url) {
            Some(text) => Robots::parse(&text, USER_AGENT),
            None => match self.request(host, &url, &|next| {
                // robots.txt itself may move within the site, not to another one.
                match split_url(next) {
                    (_, h, _) if h == host => Ok(()),
                    (_, h, _) => Err(format!("robots.txt redirects to {h}: not followed")),
                }
            }) {
                Ok(bytes) => {
                    let text = String::from_utf8_lossy(&bytes).into_owned();
                    self.write_cache(&url, &text);
                    Robots::parse(&text, USER_AGENT)
                }
                // No robots.txt (or none for us): nothing is forbidden.
                Err(HttpError {
                    status: Some(s), ..
                }) if (400..500).contains(&s) => {
                    self.write_cache(&url, "");
                    Robots::allow_all()
                }
                // A server error or no answer: the site's wishes are not known.
                Err(_) => Robots::deny_all(),
            },
        };
        let mut hosts = self.hosts.lock().unwrap_or_else(|e| e.into_inner());
        let h = hosts.entry(host.to_string()).or_insert_with(|| Host {
            robots: Robots::allow_all(),
            last_request: None,
        });
        h.robots = robots.clone();
        robots
    }
}

impl Pages for Polite {
    fn get(&self, url: &str) -> Result<Page, String> {
        check_url(url)?;
        let (scheme, host, path) = split_url(url);
        if let Some(body) = self.read_cache(url) {
            return Ok(Page { body, cached: true });
        }
        let robots = self.robots(&scheme, &host);
        if !robots.allowed(&path) {
            return Err(format!(
                "{host}'s robots.txt does not allow fetching {path} (or could not be read): skipped"
            ));
        }
        // Where a redirect leads is a page of a site too: the same host, and a path its
        // robots.txt allows (another host's rules were never read, so it is not followed).
        let hop = |next: &str| {
            let (_, h, p) = split_url(next);
            if h != host {
                Err(format!(
                    "{url} redirects to {h}, another site whose robots.txt was not read: not followed"
                ))
            } else if !robots.allowed(&p) {
                Err(format!(
                    "{host}'s robots.txt does not allow {p}, where {url} redirects: skipped"
                ))
            } else {
                Ok(())
            }
        };
        let bytes = self.request(&host, url, &hop).map_err(|e| e.message)?;
        let body = String::from_utf8_lossy(&bytes).into_owned();
        self.write_cache(url, &body);
        Ok(Page {
            body,
            cached: false,
        })
    }
}

/// `(scheme, host, path with query)` of an http(s) URL: the host lower-case, the path starting
/// with `/`, no fragment.
fn split_url(url: &str) -> (String, String, String) {
    let (scheme, rest) = url.split_once("://").unwrap_or(("https", url));
    let host = rest
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    let path = &rest[rest.find(['/', '?']).unwrap_or(rest.len())..];
    let path = path.split('#').next().unwrap_or("");
    let path = if path.starts_with('/') {
        path.to_string()
    } else {
        format!("/{path}")
    };
    (scheme.to_ascii_lowercase(), host, path)
}

pub fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// Serves a fixed set of pages and counts the requests; no sockets.
    struct Fake {
        pages: HashMap<String, Result<String, u16>>,
        hits: AtomicUsize,
        stamps: Mutex<Vec<(String, Instant)>>,
    }

    impl Fake {
        fn new(pages: &[(&str, Result<&str, u16>)]) -> Arc<Fake> {
            Arc::new(Fake {
                pages: pages
                    .iter()
                    .map(|(u, r)| (u.to_string(), r.map(str::to_string)))
                    .collect(),
                hits: AtomicUsize::new(0),
                stamps: Mutex::new(Vec::new()),
            })
        }
    }

    impl RawGet for Fake {
        fn get(
            &self,
            url: &str,
            _max: usize,
            hop: &dyn Fn(&str) -> Result<(), String>,
        ) -> Result<Vec<u8>, HttpError> {
            self.hits.fetch_add(1, Ordering::SeqCst);
            // A page that "redirects": the fake asks the client's hop check like the real one.
            if let Some(Ok(b)) = self.pages.get(url) {
                if let Some(next) = b.strip_prefix("REDIRECT ") {
                    hop(next).map_err(|m| HttpError {
                        status: None,
                        message: m,
                    })?;
                    return self.get(next, _max, hop);
                }
            }
            self.stamps
                .lock()
                .unwrap()
                .push((url.to_string(), Instant::now()));
            match self.pages.get(url) {
                Some(Ok(b)) => Ok(b.clone().into_bytes()),
                Some(Err(s)) => Err(HttpError {
                    status: Some(*s),
                    message: format!("{url}: {s}"),
                }),
                None => Err(HttpError {
                    status: Some(404),
                    message: "404".into(),
                }),
            }
        }
    }

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("sb-polite-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    fn quick() -> Options {
        Options {
            delay: Duration::from_millis(30),
            ..Options::default()
        }
    }

    #[test]
    fn robots_txt_is_read_first_and_obeyed() {
        let fake = Fake::new(&[
            (
                "https://a.example/robots.txt",
                Ok("User-agent: *\nDisallow: /private\n"),
            ),
            ("https://a.example/ok.html", Ok("fine")),
            ("https://a.example/private/x.html", Ok("secret")),
        ]);
        let p = Polite::with(dir("robots"), quick(), fake.clone());
        assert_eq!(p.get("https://a.example/ok.html").unwrap().body, "fine");
        let e = p.get("https://a.example/private/x.html").unwrap_err();
        assert!(e.contains("robots.txt"), "{e}");
        // robots.txt, then the one allowed page: the disallowed one never went out.
        assert_eq!(fake.hits.load(Ordering::SeqCst), 2);
        let urls: Vec<_> = fake
            .stamps
            .lock()
            .unwrap()
            .iter()
            .map(|s| s.0.clone())
            .collect();
        assert_eq!(urls[0], "https://a.example/robots.txt");
        assert!(!urls.iter().any(|u| u.contains("private")));
    }

    #[test]
    fn a_missing_robots_txt_allows_but_an_unreadable_one_forbids() {
        let fake = Fake::new(&[
            ("https://none.example/robots.txt", Err(404)),
            ("https://none.example/p", Ok("x")),
            ("https://down.example/robots.txt", Err(503)),
            ("https://down.example/p", Ok("x")),
        ]);
        let p = Polite::with(dir("missing"), quick(), fake.clone());
        assert!(p.get("https://none.example/p").is_ok());
        assert!(p.get("https://down.example/p").is_err());
    }

    #[test]
    fn requests_to_a_site_are_spaced_by_the_longer_of_our_delay_and_its_crawl_delay() {
        let fake = Fake::new(&[
            (
                "https://slow.example/robots.txt",
                Ok("User-agent: *\nCrawl-delay: 0.3\n"),
            ),
            ("https://slow.example/1", Ok("1")),
            ("https://slow.example/2", Ok("2")),
        ]);
        let p = Polite::with(dir("delay"), quick(), fake.clone());
        p.get("https://slow.example/1").unwrap();
        p.get("https://slow.example/2").unwrap();
        let s = fake.stamps.lock().unwrap();
        assert_eq!(s.len(), 3);
        for w in s.windows(2) {
            assert!(
                w[1].1.duration_since(w[0].1) >= Duration::from_millis(290),
                "spaced by the site's crawl delay"
            );
        }
    }

    #[test]
    fn a_second_run_is_served_from_the_cache() {
        let d = dir("cache");
        let fake = Fake::new(&[
            ("https://c.example/robots.txt", Err(404)),
            ("https://c.example/p", Ok("page")),
        ]);
        let first = Polite::with(d.clone(), quick(), fake.clone());
        assert!(!first.get("https://c.example/p").unwrap().cached);
        let hits = fake.hits.load(Ordering::SeqCst);
        // A new fetcher (a new run) with the same cache dir never asks the site.
        let second = Polite::with(d.clone(), quick(), fake.clone());
        let got = second.get("https://c.example/p").unwrap();
        assert!(got.cached);
        assert_eq!(got.body, "page");
        assert_eq!(fake.hits.load(Ordering::SeqCst), hits);
        assert_eq!(second.network_requests(), 0);
        // An expired cache asks again.
        let expired = Polite::with(
            d,
            Options {
                ttl: Duration::ZERO,
                ..quick()
            },
            fake.clone(),
        );
        assert!(!expired.get("https://c.example/p").unwrap().cached);
    }

    #[test]
    fn a_redirect_is_held_to_the_robots_rules_and_stays_on_the_site() {
        let fake = Fake::new(&[
            (
                "https://a.example/robots.txt",
                Ok("User-agent: *\nDisallow: /private\n"),
            ),
            (
                "https://a.example/ok",
                Ok("REDIRECT https://a.example/fine"),
            ),
            ("https://a.example/fine", Ok("fine")),
            (
                "https://a.example/moved",
                Ok("REDIRECT https://a.example/private/x"),
            ),
            ("https://a.example/private/x", Ok("secret")),
            (
                "https://a.example/away",
                Ok("REDIRECT https://b.example/page"),
            ),
            ("https://b.example/page", Ok("other site")),
        ]);
        let p = Polite::with(dir("redirect"), quick(), fake.clone());
        assert_eq!(p.get("https://a.example/ok").unwrap().body, "fine");
        let e = p.get("https://a.example/moved").unwrap_err();
        assert!(e.contains("robots.txt does not allow /private/x"), "{e}");
        let e = p.get("https://a.example/away").unwrap_err();
        assert!(e.contains("b.example") && e.contains("not followed"), "{e}");
        // Neither forbidden target was fetched.
        let urls: Vec<_> = fake
            .stamps
            .lock()
            .unwrap()
            .iter()
            .map(|s| s.0.clone())
            .collect();
        assert!(
            !urls
                .iter()
                .any(|u| u.contains("private/x") || u.contains("b.example/page")),
            "{urls:?}"
        );
    }

    #[test]
    fn only_public_https_addresses_are_fetched() {
        let fake = Fake::new(&[]);
        let p = Polite::with(dir("urls"), quick(), fake.clone());
        for u in [
            "http://example.org/x",
            "https://10.0.0.1/x",
            "ftp://example.org/x",
            "https://user:pw@example.org/x",
        ] {
            assert!(p.get(u).is_err(), "{u}");
        }
        assert_eq!(fake.hits.load(Ordering::SeqCst), 0);
    }
}
