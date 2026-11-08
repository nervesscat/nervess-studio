//! Describing plugin files in a subprocess, so a plugin that crashes or hangs while it loads
//! cannot take the studio down with it.
//!
//! The scanner is any executable that answers `<exe> --scan-plugin <clap|vst3> <path>`: the
//! `nervess-plugin-scan` binary of this crate, or a studio executable that calls
//! [`serve_scans`] first thing in `main`. It describes the file in its own process and prints
//! one result line, `nervess-scan-result:` followed by the JSON of a
//! `Result<Vec<PluginDesc>, String>`. Anything else it prints (plugins log to stdout) is
//! ignored. No result line (it crashed, or was killed after the timeout) means the file is
//! blocked; see [`crate::scan`].

use crate::scan::{self, ScanFailure};
use crate::{Format, PluginDesc};
use std::ffi::OsString;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// The argument that asks an executable to scan one file.
pub const SCANNER_ARG: &str = "--scan-plugin";
/// The scanner binary's name (without `.exe`); looked for next to the running executable.
pub const SCANNER_BIN: &str = "nervess-plugin-scan";
/// Path of the scanner to use instead of looking for one.
pub const SCANNER_ENV: &str = "NERVESS_STUDIO_PLUGIN_SCANNER";
/// Seconds a scan of one file may take before the scanner is killed (default 60).
pub const TIMEOUT_ENV: &str = "NERVESS_STUDIO_SCAN_TIMEOUT_SECS";
const RESULT_MARK: &str = "nervess-scan-result:";
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(60);

static SELF_SCANNER: AtomicBool = AtomicBool::new(false);

/// Makes the running executable its own scanner and plugin host ([`crate::sandbox`]). Call it
/// first thing in `main`: when the process was started as a scanner it scans and exits (as a
/// host, it hosts and exits); otherwise it returns, and later scans
/// run this executable again with [`SCANNER_ARG`].
pub fn serve_scans() {
    let args: Vec<OsString> = std::env::args_os().collect();
    if args.get(1).is_some_and(|a| a == SCANNER_ARG) {
        std::process::exit(scanner_main(&args[2..]));
    }
    if args.get(1).is_some_and(|a| a == crate::sandbox::HOST_ARG) {
        std::process::exit(crate::sandbox::child::main());
    }
    SELF_SCANNER.store(true, Ordering::Relaxed);
}

/// Whether the running executable called [`serve_scans`], so it can be run as a scanner or a
/// plugin host.
pub fn serves_itself() -> bool {
    SELF_SCANNER.load(Ordering::Relaxed)
}

/// The scanner side: `args` are `<clap|vst3> <path>`. Prints the result line; returns the exit
/// code (0 when there is a result, even a failure to describe).
pub fn scanner_main(args: &[OsString]) -> i32 {
    no_error_dialogs();
    let format = args
        .first()
        .and_then(|f| f.to_str())
        .and_then(|f| Format::ALL.into_iter().find(|x| x.prefix() == f));
    let (Some(format), Some(path)) = (format, args.get(1)) else {
        eprintln!("usage: {SCANNER_ARG} <clap|vst3> <plugin path>");
        return 2;
    };
    let result = scan::describe(format, Path::new(path));
    let json = serde_json::to_string(&result).unwrap_or_else(|e| {
        serde_json::to_string(&Err::<(), _>(format!("could not encode: {e}"))).unwrap()
    });
    // One write, flushed before the plugin's static destructors run (some crash at exit).
    use std::io::Write;
    let mut out = std::io::stdout().lock();
    let ok = writeln!(out, "\n{RESULT_MARK}{json}").and_then(|_| out.flush());
    if ok.is_ok() {
        0
    } else {
        3
    }
}

/// On Windows, a plugin that crashes the scanner, or needs a DLL that is not there, would
/// otherwise put up a system dialog ("... has stopped working", "The code execution cannot
/// proceed") and hold the scan until someone clicks it or the timeout kills it. With these
/// error modes the scanner just fails, and the failure is reported like any other.
fn no_error_dialogs() {
    #[cfg(windows)]
    {
        const SEM_FAILCRITICALERRORS: u32 = 0x0001;
        const SEM_NOGPFAULTERRORBOX: u32 = 0x0002;
        const SEM_NOOPENFILEERRORBOX: u32 = 0x8000;
        #[link(name = "kernel32")]
        extern "system" {
            fn SetErrorMode(mode: u32) -> u32;
        }
        // SAFETY: sets this process's error mode; no pointers involved.
        unsafe {
            SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX | SEM_NOOPENFILEERRORBOX);
        }
    }
}

/// The scanner to run, if there is one: [`SCANNER_ENV`], else [`SCANNER_BIN`] next to the
/// running executable (or one folder up, where cargo puts binaries next to test executables),
/// else the running executable when it called [`serve_scans`].
pub fn find_scanner() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os(SCANNER_ENV).filter(|p| !p.is_empty()) {
        return Some(PathBuf::from(p));
    }
    let exe = std::env::current_exe().ok()?;
    let name = format!("{SCANNER_BIN}{}", std::env::consts::EXE_SUFFIX);
    let mut dir = exe.parent();
    for _ in 0..2 {
        let Some(d) = dir else { break };
        let candidate = d.join(&name);
        if candidate.is_file() {
            return Some(candidate);
        }
        dir = d.parent();
    }
    SELF_SCANNER.load(Ordering::Relaxed).then_some(exe)
}

fn timeout() -> Duration {
    std::env::var(TIMEOUT_ENV)
        .ok()
        .and_then(|s| s.trim().parse::<f64>().ok())
        .filter(|s| *s > 0.0 && s.is_finite())
        .map_or(DEFAULT_TIMEOUT, Duration::from_secs_f64)
}

/// Describes one file in the scanner subprocess, or in this process when there is no scanner.
pub fn describe_isolated(format: Format, path: &Path) -> Result<Vec<PluginDesc>, ScanFailure> {
    match find_scanner() {
        Some(exe) => describe_with(&exe, format, path, timeout()),
        None => scan::describe(format, path).map_err(ScanFailure::from),
    }
}

fn drain(mut r: impl Read + Send + 'static) -> std::thread::JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = r.read_to_end(&mut buf);
        buf
    })
}

/// Runs `scanner` on one file, killing it after `timeout`.
pub fn describe_with(
    scanner: &Path,
    format: Format,
    path: &Path,
    timeout: Duration,
) -> Result<Vec<PluginDesc>, ScanFailure> {
    let mut command = Command::new(scanner);
    command
        .arg(SCANNER_ARG)
        .arg(format.prefix())
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    // The scanner is a console program: from the desktop app (no console) Windows would open a
    // console window for every plugin scanned.
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = command.spawn().map_err(|e| {
        format!(
            "could not start the plugin scanner {}: {e}",
            scanner.display()
        )
    })?;
    let out = drain(child.stdout.take().expect("piped"));
    let err = drain(child.stderr.take().expect("piped"));
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if start.elapsed() < timeout => std::thread::sleep(Duration::from_millis(5)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    let stdout = out.join().unwrap_or_default();
    let stderr = err.join().unwrap_or_default();
    let stdout = String::from_utf8_lossy(&stdout);
    // The result line counts even if the process crashed afterwards, on its way out.
    if let Some(line) = stdout
        .lines()
        .rev()
        .find_map(|l| l.strip_prefix(RESULT_MARK))
    {
        return match serde_json::from_str::<Result<Vec<PluginDesc>, String>>(line) {
            Ok(Ok(plugins)) => Ok(plugins),
            Ok(Err(e)) => Err(e.into()),
            Err(e) => Err(format!("unreadable scanner result: {e}").into()),
        };
    }
    let last_words = String::from_utf8_lossy(&stderr)
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .map(|l| format!(": {}", l.trim()))
        .unwrap_or_default();
    Err(ScanFailure::crashed(match status {
        None => format!(
            "the plugin hung the scanner (no answer in {:.0} s)",
            timeout.as_secs_f64()
        ),
        Some(s) => format!("the plugin crashed the scanner ({s}){last_words}"),
    }))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn script(dir: &Path, name: &str, body: &str) -> PathBuf {
        let p = dir.join(name);
        std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        p
    }

    fn temp_dir(name: &str) -> PathBuf {
        let d =
            std::env::temp_dir().join(format!("studio-host-scanner-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn results_crashes_and_hangs() {
        let d = temp_dir("run");
        let plugin = Path::new("/nowhere/x.clap");
        let t = Duration::from_secs(5);

        // Plugin chatter on stdout is ignored; the result line counts even if exit crashes.
        let ok = script(
            &d,
            "ok",
            r#"echo "loading $3"; echo 'nervess-scan-result:{"Ok":[]}'; kill -SEGV $$"#,
        );
        assert_eq!(describe_with(&ok, Format::Clap, plugin, t), Ok(vec![]));

        let refused = script(
            &d,
            "refused",
            r#"echo 'nervess-scan-result:{"Err":"no entry"}'"#,
        );
        let e = describe_with(&refused, Format::Vst3, plugin, t).unwrap_err();
        assert_eq!(e, ScanFailure::from("no entry".to_string()));

        let crash = script(&d, "crash", "echo 'segfault in plugin' >&2; kill -SEGV $$");
        let e = describe_with(&crash, Format::Clap, plugin, t).unwrap_err();
        assert!(e.crashed, "{e:?}");
        assert!(e.message.contains("crashed"), "{}", e.message);
        assert!(e.message.contains("segfault in plugin"), "{}", e.message);

        let hang = script(&d, "hang", "exec sleep 30");
        let start = Instant::now();
        let e = describe_with(&hang, Format::Clap, plugin, Duration::from_millis(200)).unwrap_err();
        assert!(e.crashed && e.message.contains("hung"), "{e:?}");
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "the scanner is killed"
        );

        let e = describe_with(&d.join("missing"), Format::Clap, plugin, t).unwrap_err();
        assert!(!e.crashed && e.message.contains("could not start"), "{e:?}");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn scanner_main_answers_for_files_that_are_not_plugins() {
        let d = temp_dir("main");
        let f = d.join("junk.clap");
        std::fs::write(&f, b"not a library").unwrap();
        let args = [OsString::from("clap"), f.into_os_string()];
        assert_eq!(scanner_main(&args), 0);
        assert_eq!(scanner_main(&[OsString::from("au")]), 2);
    }
}

#[cfg(all(test, windows))]
mod windows_tests {
    #[test]
    fn the_scanner_turns_off_crash_and_missing_dll_dialogs() {
        #[link(name = "kernel32")]
        extern "system" {
            fn GetErrorMode() -> u32;
        }
        super::no_error_dialogs();
        // SAFETY: reads this process's error mode.
        let mode = unsafe { GetErrorMode() };
        assert_eq!(mode & 0x8003, 0x8003, "error mode {mode:#x}");
    }
}
