//! Audio clip sources as written in a project file, found on whichever system opens it.
//!
//! A project saved on Windows may say `samples\kick.wav` or `C:\Users\me\song\samples\kick.wav`;
//! one saved on Linux says `samples/kick.wav` or `/home/me/song/samples/kick.wav`. Either opens
//! on the other:
//!
//! - Both `/` and `\` separate folders in a relative source (Windows reads `/` itself; elsewhere
//!   a `\` is read as a separator unless a file with that literal name is there).
//! - An absolute source that is not there, or is absolute only on the other system (a drive
//!   letter on Linux, `/home/...` on Windows), is looked for under the project's folder by its
//!   trailing folders: `.../song/samples/kick.wav` is found as `samples/kick.wav`, then
//!   `kick.wav`, next to the project. So a project folder copied between machines keeps its
//!   audio.
//!
//! Writers should store relative sources with `/` ([`portable`]), which every system reads.

use std::path::{Component, Path, PathBuf};

/// Where the file `source` names is, given the folder relative sources resolve against (the
/// project's). When nothing is found, the path it would be at, for the error message.
pub fn resolve(base: Option<&Path>, source: &str) -> PathBuf {
    let literal = Path::new(source);
    if foreign_absolute(source) || literal.is_absolute() {
        if literal.is_absolute() && literal.exists() {
            return literal.to_path_buf();
        }
        return base
            .and_then(|b| find_by_tail(b, &parts(source)))
            .unwrap_or_else(|| native(source));
    }
    let Some(base) = base else {
        return native(source);
    };
    if cfg!(not(windows)) && source.contains('\\') {
        let as_is = base.join(literal);
        if as_is.exists() {
            return as_is;
        }
    }
    base.join(native(source))
}

/// `path` as a source to store: relative paths with `/` between folders, so a project saved
/// here opens anywhere; absolute paths as this system writes them.
pub fn portable(path: &Path) -> String {
    if path.is_absolute() || path.has_root() {
        return path.to_string_lossy().into_owned();
    }
    path.components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

/// Absolute on the other system: a drive (`C:\`, `C:/`) or a UNC share (`\\server\share`) on
/// anything but Windows, a root without a drive (`/home/me`) on Windows.
fn foreign_absolute(source: &str) -> bool {
    let b = source.as_bytes();
    if cfg!(windows) {
        b.first() == Some(&b'/') && b.get(1) != Some(&b'/')
    } else {
        let drive = b.len() >= 3
            && b[0].is_ascii_alphabetic()
            && b[1] == b':'
            && (b[2] == b'\\' || b[2] == b'/');
        drive || source.starts_with(r"\\")
    }
}

/// The folder and file names in `source`, split at either separator, without the root, the
/// drive or `.`/`..`.
fn parts(source: &str) -> Vec<&str> {
    let mut parts: Vec<&str> = source
        .split(['/', '\\'])
        .filter(|p| !p.is_empty() && *p != "." && *p != "..")
        .collect();
    if parts
        .first()
        .is_some_and(|p| p.len() == 2 && p.ends_with(':'))
    {
        parts.remove(0);
    }
    parts
}

/// The longest tail of `parts` that names a file under `base`.
fn find_by_tail(base: &Path, parts: &[&str]) -> Option<PathBuf> {
    (0..parts.len())
        .map(|skip| parts[skip..].iter().collect::<PathBuf>())
        .map(|tail| base.join(tail))
        .find(|p| p.is_file())
}

/// `source` with this system's separator.
fn native(source: &str) -> PathBuf {
    if cfg!(windows) {
        return PathBuf::from(source);
    }
    let p = PathBuf::from(source.replace('\\', "/"));
    // Keep `..` and `.` as they were written (they are meaningful relative to the base).
    p.components().filter(|c| *c != Component::CurDir).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("studio-srcpaths-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("samples").join("drums")).unwrap();
        std::fs::write(d.join("samples").join("drums").join("kick.wav"), b"x").unwrap();
        std::fs::write(d.join("pad.wav"), b"x").unwrap();
        d
    }

    #[test]
    fn relative_sources_read_either_separator() {
        let d = folder("rel");
        let kick = d.join("samples").join("drums").join("kick.wav");
        for s in [
            "samples/drums/kick.wav",
            r"samples\drums\kick.wav",
            r"./samples\drums/kick.wav",
        ] {
            let r = resolve(Some(&d), s);
            assert!(r.is_file(), "{s} -> {}", r.display());
            assert_eq!(
                std::fs::canonicalize(&r).unwrap(),
                std::fs::canonicalize(&kick).unwrap()
            );
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn absolute_sources_from_the_other_system_are_found_by_their_tail() {
        let d = folder("abs");
        for s in [
            r"C:\Users\me\Music\song\samples\drums\kick.wav",
            "D:/old/song/samples/drums/kick.wav",
            r"\\nas\music\song\samples\drums\kick.wav",
            "/home/me/song/samples/drums/kick.wav",
        ] {
            let r = resolve(Some(&d), s);
            assert!(r.is_file(), "{s} -> {}", r.display());
            assert!(r.ends_with(Path::new("samples").join("drums").join("kick.wav")));
        }
        // Only the file name in common: next to the project.
        let r = resolve(Some(&d), r"C:\elsewhere\pad.wav");
        assert_eq!(r, d.join("pad.wav"));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn existing_and_missing_sources_stay_where_they_say() {
        let d = folder("keep");
        let kick = d.join("samples").join("drums").join("kick.wav");
        // An absolute path that is there is used as is.
        assert_eq!(resolve(None, kick.to_str().unwrap()), kick);
        // Nothing found: where it would be, for the error message.
        let missing = resolve(Some(&d), r"samples\gone.wav");
        assert_eq!(missing, d.join("samples").join("gone.wav"));
        assert!(!resolve(Some(&d), r"C:\x\gone.wav").exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn stored_relative_sources_use_forward_slashes() {
        let p: PathBuf = ["samples", "drums", "kick.wav"].iter().collect();
        assert_eq!(portable(&p), "samples/drums/kick.wav");
        assert_eq!(portable(Path::new("kick.wav")), "kick.wav");
        let abs = std::env::temp_dir().join("x.wav");
        assert_eq!(portable(&abs), abs.to_string_lossy());
    }
}
