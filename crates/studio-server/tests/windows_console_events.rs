//! On Windows, Ctrl-Break (like closing the console, logging off or shutting down) stops the
//! studio gracefully: it shuts down and exits 0, instead of being ended by Windows' default
//! handler (exit code 0xC000013A, nothing saved).
#![cfg(windows)]

use std::io::{BufRead, BufReader};
use std::os::windows::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;

/// The studio, ended whatever happens to the test.
struct Studio(Child);

impl Drop for Studio {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Running under wine, which delivers no console control events (and where a studio started in
/// its own process group does not come up).
fn under_wine() -> bool {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleA(name: *const u8) -> isize;
        fn GetProcAddress(module: isize, name: *const u8) -> isize;
    }
    // SAFETY: NUL-terminated names; ntdll is loaded in every process.
    unsafe {
        let ntdll = GetModuleHandleA(c"ntdll.dll".as_ptr().cast());
        ntdll != 0 && GetProcAddress(ntdll, c"wine_get_version".as_ptr().cast()) != 0
    }
}

#[test]
fn ctrl_break_shuts_the_studio_down_cleanly() {
    if under_wine() {
        eprintln!("wine delivers no console control events; skipped");
        return;
    }
    let data = std::env::temp_dir().join(format!("studio-ctrl-break-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&data);
    // Its own process group, so the event reaches the studio and not this test.
    let child = Command::new(env!("CARGO_BIN_EXE_nervess-studio"))
        .args(["--port", "0", "--no-audio", "--data"])
        .arg(&data)
        .creation_flags(CREATE_NEW_PROCESS_GROUP)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the studio binary starts");
    let mut studio = Studio(child);
    let child = &mut studio.0;
    // Wait for it to listen, but never forever: read stderr on a thread of its own.
    let stderr = child.stderr.take().unwrap();
    let (started, up) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stderr).lines().map_while(Result::ok) {
            if line.starts_with("nervess-studio on ") {
                let _ = started.send(());
            }
        }
    });
    up.recv_timeout(Duration::from_secs(60))
        .expect("the studio starts within a minute");

    // SAFETY: a plain Win32 call with a process group id.
    let sent = unsafe {
        windows_sys::Win32::System::Console::GenerateConsoleCtrlEvent(
            windows_sys::Win32::System::Console::CTRL_BREAK_EVENT,
            child.id(),
        )
    };
    if sent == 0 {
        // No console to send it through (wine runs tests without one).
        eprintln!("cannot send Ctrl-Break here (no console); skipped");
        return;
    }

    let start = Instant::now();
    let status = loop {
        if let Some(s) = child.try_wait().unwrap() {
            break s;
        }
        if start.elapsed() > Duration::from_secs(20) {
            panic!("the studio did not stop on Ctrl-Break");
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    assert!(
        status.success(),
        "a graceful exit, not Windows' default: {status:?}"
    );
    let _ = std::fs::remove_dir_all(&data);
}
