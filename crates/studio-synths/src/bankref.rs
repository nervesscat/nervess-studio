//! `soundbank:<id>[/<path>]`: a path into the soundbank library.
//!
//! A project links a bank by id, not by where it sits on this machine, so the same project opens
//! on another machine (or after the data dir moved) and finds its bank again. The studio, the
//! offline tools and the plugin install a resolver once at start-up (`studio-soundbank` has the
//! one that reads the library); the multisampler resolves its `sf2`, `sfz` and `folder` data
//! through [`resolve`] when it loads them, off the audio thread.

use std::path::PathBuf;
use std::sync::{Arc, RwLock};

/// The scheme prefix of a library path.
pub const SCHEME: &str = "soundbank:";

/// Maps a bank id and a path inside it (empty: the bank's main file) to a file on disk.
pub type Resolver = dyn Fn(&str, &str) -> Option<PathBuf> + Send + Sync;

static RESOLVER: RwLock<Option<Arc<Resolver>>> = RwLock::new(None);

/// Installs the resolver (replacing any earlier one).
pub fn set_resolver(f: impl Fn(&str, &str) -> Option<PathBuf> + Send + Sync + 'static) {
    *RESOLVER.write().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(f));
}

/// Splits `soundbank:<id>[/<path>]`; `None` for any other value.
pub fn parse(value: &str) -> Option<(&str, &str)> {
    let rest = value.trim().strip_prefix(SCHEME)?;
    Some(match rest.split_once('/') {
        Some((id, path)) => (id, path),
        None => (rest, ""),
    })
}

/// The path a data value stands for: a `soundbank:` path through the resolver, anything else
/// (and a bank the resolver cannot find) as it is, so the loader reports a missing file.
pub fn resolve(value: &str) -> String {
    let Some((id, path)) = parse(value) else {
        return value.to_string();
    };
    let r = RESOLVER.read().unwrap_or_else(|e| e.into_inner()).clone();
    match r.and_then(|r| r(id, path)) {
        Some(p) => p.to_string_lossy().into_owned(),
        None => value.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_resolves() {
        assert_eq!(parse("soundbank:xylo/a/b.sfz"), Some(("xylo", "a/b.sfz")));
        assert_eq!(parse("soundbank:xylo"), Some(("xylo", "")));
        assert_eq!(parse("/tmp/x.sf2"), None);
        assert_eq!(resolve("/tmp/x.sf2"), "/tmp/x.sf2");
        set_resolver(|id, p| (id == "xylo").then(|| PathBuf::from("/banks/xylo").join(p)));
        assert_eq!(resolve("soundbank:xylo/a.sfz"), "/banks/xylo/a.sfz");
        // An unknown bank stays as written so the loader says what it looked for.
        assert_eq!(resolve("soundbank:nope/a.sfz"), "soundbank:nope/a.sfz");
    }
}
