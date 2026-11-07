//! Paths as people read them. On Windows `std::fs::canonicalize` answers verbatim paths
//! (`\\?\C:\Users\me\song.nervess`): correct, but they leak into the recent list, the UI and
//! MCP replies, and compare unequal to the same path typed normally. [`canonical`] gives the
//! plain form wherever it means the same file.

use std::path::{Path, PathBuf};

/// `path` made absolute with links resolved, in its plain form (see the module docs); `path`
/// itself when it cannot be resolved (it does not exist, say).
pub fn canonical(path: &Path) -> PathBuf {
    match std::fs::canonicalize(path) {
        Ok(p) => plain(p),
        Err(_) => path.to_path_buf(),
    }
}

/// A verbatim Windows path without its `\\?\` prefix when the plain form names the same file;
/// any other path unchanged. Only Windows makes verbatim paths, so elsewhere this is a no-op.
pub fn plain(path: PathBuf) -> PathBuf {
    if cfg!(windows) {
        if let Some(p) = path.to_str().and_then(strip_verbatim) {
            return PathBuf::from(p);
        }
    }
    path
}

/// `\\?\C:\x` → `C:\x` and `\\?\UNC\server\share\x` → `\\server\share\x`, when the plain form
/// is equivalent: shorter than `MAX_PATH`, and no component a plain path would read
/// differently (a reserved device name like `NUL`, a trailing dot or space, `.` or `..`).
fn strip_verbatim(p: &str) -> Option<String> {
    let rest = p.strip_prefix(r"\\?\")?;
    let plain = if let Some(unc) = rest.strip_prefix(r"UNC\") {
        format!(r"\\{unc}")
    } else {
        let b = rest.as_bytes();
        if b.len() < 3 || !b[0].is_ascii_alphabetic() || b[1] != b':' || b[2] != b'\\' {
            return None;
        }
        rest.to_string()
    };
    if plain.len() >= 260 || rest.contains('/') {
        return None;
    }
    let body = plain.trim_start_matches('\\');
    let ok = body
        .split('\\')
        .skip(1) // the drive (`C:`) or the server
        .all(|c| c.is_empty() || plain_component(c));
    ok.then_some(plain)
}

fn plain_component(c: &str) -> bool {
    if c == "." || c == ".." || c.ends_with('.') || c.ends_with(' ') {
        return false;
    }
    let stem = c.split('.').next().unwrap_or(c).trim_end();
    let upper = stem.to_ascii_uppercase();
    let reserved = matches!(
        upper.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || ((upper.starts_with("COM") || upper.starts_with("LPT"))
        && upper.len() == 4
        && upper.as_bytes()[3].is_ascii_digit());
    !reserved
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verbatim_paths_lose_their_prefix_when_it_means_the_same() {
        let s = |p: &str| strip_verbatim(p);
        assert_eq!(
            s(r"\\?\C:\Users\me\song.nervess").as_deref(),
            Some(r"C:\Users\me\song.nervess")
        );
        assert_eq!(s(r"\\?\d:\").as_deref(), Some(r"d:\"));
        assert_eq!(
            s(r"\\?\UNC\nas\music\a.wav").as_deref(),
            Some(r"\\nas\music\a.wav")
        );
        // Not plain paths, or not the same file once plain.
        assert_eq!(s(r"C:\Users\me"), None);
        assert_eq!(s("/home/me/song.nervess"), None);
        assert_eq!(s(r"\\?\Volume{1234}\x"), None);
        assert_eq!(s(r"\\?\C:\dir\NUL"), None);
        assert_eq!(s(r"\\?\C:\dir\com1.txt"), None);
        assert_eq!(s(r"\\?\C:\dir\trailing."), None);
        assert_eq!(s(r"\\?\C:\dir\space "), None);
        assert_eq!(s(r"\\?\C:\a/b"), None);
        let long = format!(r"\\?\C:\{}", "a".repeat(300));
        assert_eq!(s(&long), None);
        // Names that only look reserved are fine.
        assert!(s(r"\\?\C:\console\com10\nulls.wav").is_some());
    }

    #[test]
    fn canonical_is_absolute_and_plain() {
        let dir = std::env::temp_dir().join(format!("studio-paths-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("x.nervess");
        std::fs::write(&file, "{}").unwrap();
        let c = canonical(&file);
        assert!(c.is_absolute());
        assert!(!c.to_string_lossy().starts_with(r"\\?\"), "{}", c.display());
        assert_eq!(c, canonical(&dir.join(".").join("x.nervess")));
        let missing = dir.join("missing.nervess");
        assert_eq!(canonical(&missing), missing);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
