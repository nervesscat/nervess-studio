//! What the app reports on stderr (the studio's startup line, audio device errors, plugin
//! scans, MCP, panics) is also written to `<data dir>/logs/desktop.log`: started from a launcher
//! or the file manager there is no terminal to read it in. The previous run's log is kept as
//! `desktop.log.1`; Help › Show Log File opens the current one. Stderr itself still gets
//! everything (a terminal, the systemd journal, a script reading it).

use std::path::{Path, PathBuf};

/// `<data dir>/logs/desktop.log` (the data dir is `--data`'s, else the platform's).
pub fn path() -> PathBuf {
    crate::args::data().join("logs").join("desktop.log")
}

/// Tees stderr into the log file. Call first thing in `main`, before other threads.
pub fn tee_stderr() {
    let path = path();
    if let Err(e) = open_rotated(&path).and_then(tee) {
        eprintln!("log file {}: {e}", path.display());
    }
}

/// Creates the log file anew, keeping the previous one as `<name>.1`.
fn open_rotated(path: &Path) -> std::io::Result<std::fs::File> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    if path.exists() {
        let mut old = path.as_os_str().to_owned();
        old.push(".1");
        std::fs::rename(path, old)?;
    }
    std::fs::File::create(path)
}

/// Points fd 2 at a pipe whose reader thread copies everything to the old stderr and the file.
#[cfg(unix)]
fn tee(mut file: std::fs::File) -> std::io::Result<()> {
    use std::io::{Read, Write};
    use std::os::fd::{FromRawFd, OwnedFd};
    let mut fds = [0; 2];
    // SAFETY: plain libc calls on descriptors this function owns; fd 2 is replaced atomically.
    let (reader, original) = unsafe {
        if libc::pipe(fds.as_mut_ptr()) != 0 {
            return Err(std::io::Error::last_os_error());
        }
        let original = libc::dup(2);
        if original < 0 || libc::dup2(fds[1], 2) < 0 {
            return Err(std::io::Error::last_os_error());
        }
        libc::close(fds[1]);
        (
            std::fs::File::from(OwnedFd::from_raw_fd(fds[0])),
            std::fs::File::from(OwnedFd::from_raw_fd(original)),
        )
    };
    std::thread::Builder::new()
        .name("stderr-log".into())
        .spawn(move || {
            let (mut reader, mut original) = (reader, original);
            let mut buf = [0u8; 8192];
            while let Ok(n) = reader.read(&mut buf) {
                if n == 0 {
                    break;
                }
                let _ = original.write_all(&buf[..n]);
                let _ = file.write_all(&buf[..n]);
            }
        })?;
    Ok(())
}

#[cfg(not(unix))]
fn tee(_file: std::fs::File) -> std::io::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_previous_log_is_kept() {
        let dir = std::env::temp_dir().join(format!("nervess-log-test-{}", std::process::id()));
        let log = dir.join("logs").join("desktop.log");
        std::fs::create_dir_all(log.parent().unwrap()).unwrap();
        std::fs::write(&log, "first run").unwrap();
        open_rotated(&log).unwrap();
        let kept = std::fs::read_to_string(dir.join("logs/desktop.log.1")).unwrap();
        assert_eq!(kept, "first run");
        assert_eq!(std::fs::read_to_string(&log).unwrap(), "");
        let _ = std::fs::remove_dir_all(dir);
    }
}
