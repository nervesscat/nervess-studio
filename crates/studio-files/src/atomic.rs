//! Crash-safe file writes: the bytes go to a temporary file next to the target, are flushed to
//! the disk (`fsync`), and only then replace the target with a rename, after which the folder
//! is flushed too so the rename itself survives a power cut. Whatever moment the process dies
//! or the machine loses power, the target is either the old file or the new one, whole.
//!
//! Each write uses its own temporary name (process id and a counter), so two writers saving
//! the same file at once never write into each other's temporary file; the last rename wins.
//! A write that fails removes its temporary file. A target that is a symbolic link is written
//! through: the file it points at is replaced, the link stays. The permissions of the file
//! being replaced are kept.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

/// The suffix temporary files end with: `<name>.<pid>-<n>.tmp`.
pub const TMP_SUFFIX: &str = ".tmp";

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// Writes `bytes` to `path` as described in the module docs. Creates the parent directory.
pub fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let path = resolve_link(path);
    let dir = path
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(dir)?;
    let tmp = tmp_path(&path);
    let result = write_tmp(&tmp, bytes, &path).and_then(|()| replace(&tmp, &path));
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result?;
    sync_dir(dir);
    Ok(())
}

/// Renames `tmp` over `path`. On Windows that fails with "access denied" for as long as
/// another writer's rename onto the same file is in flight, or a reader (a virus scanner, a
/// backup or sync tool) has it open without delete sharing: those pass within milliseconds, so
/// it is retried for up to about a second before the error is given back (at once when the
/// target is a folder, which no wait fixes).
fn replace(tmp: &Path, path: &Path) -> io::Result<()> {
    let mut wait = std::time::Duration::from_millis(1);
    let mut waited = std::time::Duration::ZERO;
    loop {
        match fs::rename(tmp, path) {
            Err(e)
                if cfg!(windows)
                    && e.kind() == io::ErrorKind::PermissionDenied
                    && !path.is_dir()
                    && waited < std::time::Duration::from_secs(1) =>
            {
                std::thread::sleep(wait);
                waited += wait;
                wait = (wait * 2).min(std::time::Duration::from_millis(50));
            }
            result => return result,
        }
    }
}

/// The temporary files writers left behind next to `path` (a crash between writing and
/// renaming, or a writer killed mid-write). They are never the real file; safe to delete.
pub fn leftovers(path: &Path) -> Vec<PathBuf> {
    let path = resolve_link(path);
    let (Some(dir), Some(name)) = (path.parent(), path.file_name()) else {
        return Vec::new();
    };
    let dir = if dir.as_os_str().is_empty() {
        Path::new(".")
    } else {
        dir
    };
    let prefix = format!("{}.", name.to_string_lossy());
    // `<name>.tmp`, what writes before this module left.
    let bare = format!("{}{TMP_SUFFIX}", name.to_string_lossy());
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<PathBuf> = entries
        .flatten()
        .filter(|e| {
            let n = e.file_name();
            let n = n.to_string_lossy();
            n.strip_prefix(&prefix)
                .and_then(|rest| rest.strip_suffix(TMP_SUFFIX))
                .is_some_and(is_tmp_tag)
                || *n == *bare
        })
        .map(|e| e.path())
        .collect();
    out.sort();
    out
}

/// Deletes the [`leftovers`] of `path` last written at least `age` ago (so a writer busy right
/// now keeps its temporary file); returns how many went.
pub fn clean_leftovers(path: &Path, age: Duration) -> usize {
    let now = SystemTime::now();
    leftovers(path)
        .into_iter()
        .filter(|p| {
            fs::metadata(p)
                .and_then(|m| m.modified())
                .is_ok_and(|t| now.duration_since(t).unwrap_or_default() >= age)
        })
        .filter(|p| fs::remove_file(p).is_ok())
        .count()
}

/// `<pid>-<n>`.
fn is_tmp_tag(tag: &str) -> bool {
    tag.split_once('-')
        .is_some_and(|(a, b)| is_digits(a) && is_digits(b))
}

fn is_digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

fn tmp_path(path: &Path) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(format!(".{}-{n}{TMP_SUFFIX}", std::process::id()));
    PathBuf::from(tmp)
}

fn write_tmp(tmp: &Path, bytes: &[u8], target: &Path) -> io::Result<()> {
    let mut f = File::create(tmp)?;
    f.write_all(bytes)?;
    if let Ok(meta) = fs::metadata(target) {
        let _ = f.set_permissions(meta.permissions());
    }
    f.sync_all()
}

/// Follows a symbolic link (and links to links) to the file it names, so a write replaces that
/// file rather than the link. Anything else, a missing file included, is `path` itself.
fn resolve_link(path: &Path) -> PathBuf {
    let mut path = path.to_path_buf();
    for _ in 0..16 {
        match fs::read_link(&path) {
            Ok(to) => {
                path = match path.parent() {
                    Some(dir) if to.is_relative() => dir.join(to),
                    _ => to,
                }
            }
            Err(_) => break,
        }
    }
    path
}

/// Flushes a folder's entries (the rename) to the disk. Folders cannot be opened for that on
/// Windows, where the rename is already durable once it returns, so failure is ignored.
fn sync_dir(dir: &Path) {
    if let Ok(d) = File::open(dir) {
        let _ = d.sync_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nervess-atomic-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn writes_replaces_and_leaves_no_temporary_file() {
        let d = dir("basic");
        let f = d.join("sub").join("a.nervess");
        write(&f, b"one").unwrap();
        write(&f, b"two").unwrap();
        assert_eq!(fs::read(&f).unwrap(), b"two");
        assert!(leftovers(&f).is_empty());
        assert_eq!(fs::read_dir(d.join("sub")).unwrap().count(), 1);
    }

    #[test]
    fn a_failed_write_keeps_the_old_file_and_cleans_up() {
        let d = dir("fail");
        // The target is a folder: the rename fails after the temporary file was written.
        let f = d.join("taken");
        fs::create_dir_all(f.join("inside")).unwrap();
        assert!(write(&f, b"x").is_err());
        assert!(f.is_dir());
        assert!(leftovers(&f).is_empty());
    }

    #[test]
    fn leftovers_are_found_and_cleaned_but_nothing_else() {
        let d = dir("left");
        let f = d.join("song.nervess");
        write(&f, b"real").unwrap();
        for n in [
            "song.nervess.tmp",
            "song.nervess.123-4.tmp",
            "song.nervess.notes.tmp",
            "other.nervess.1-1.tmp",
        ] {
            fs::write(d.join(n), b"half").unwrap();
        }
        let names: Vec<String> = leftovers(&f)
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["song.nervess.123-4.tmp", "song.nervess.tmp"]);
        assert_eq!(clean_leftovers(&f, Duration::from_secs(3600)), 0);
        assert_eq!(clean_leftovers(&f, Duration::ZERO), 2);
        assert!(d.join("song.nervess.notes.tmp").exists());
        assert!(d.join("other.nervess.1-1.tmp").exists());
        assert_eq!(fs::read(&f).unwrap(), b"real");
    }

    #[cfg(unix)]
    #[test]
    fn writes_through_a_symbolic_link_and_keeps_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let d = dir("link");
        let real = d.join("real.nervess");
        fs::write(&real, b"old").unwrap();
        fs::set_permissions(&real, fs::Permissions::from_mode(0o640)).unwrap();
        let link = d.join("link.nervess");
        std::os::unix::fs::symlink("real.nervess", &link).unwrap();
        write(&link, b"new").unwrap();
        assert!(fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink());
        assert_eq!(fs::read(&real).unwrap(), b"new");
        let mode = fs::metadata(&real).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o640);
    }

    #[test]
    fn writers_at_once_never_mix_their_bytes() {
        let d = dir("race");
        let f = d.join("shared.nervess");
        let threads: Vec<_> = (0..4u8)
            .map(|i| {
                let f = f.clone();
                std::thread::spawn(move || {
                    let bytes = vec![b'a' + i; 64 * 1024];
                    for _ in 0..20 {
                        write(&f, &bytes).unwrap();
                    }
                })
            })
            .collect();
        for t in threads {
            t.join().unwrap();
        }
        let got = fs::read(&f).unwrap();
        assert_eq!(got.len(), 64 * 1024);
        assert!(got.iter().all(|&b| b == got[0]));
        assert!(leftovers(&f).is_empty());
    }
}
