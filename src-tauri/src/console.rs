//! The release app on Windows is a GUI program (`windows_subsystem = "windows"`): it starts
//! with no console, so `--help` and `--version` typed in a terminal printed nothing. Before
//! printing, it attaches to the console of the terminal that started it, when there is one and
//! output is not already redirected (to a file or a pipe, which works as is).

/// Makes stdout reach the parent terminal on Windows; nothing elsewhere.
pub fn attach_parent() {
    #[cfg(windows)]
    {
        const ATTACH_PARENT_PROCESS: u32 = u32::MAX; // (DWORD)-1
        const STD_OUTPUT_HANDLE: u32 = -11i32 as u32;
        #[link(name = "kernel32")]
        extern "system" {
            fn GetStdHandle(which: u32) -> isize;
            fn AttachConsole(pid: u32) -> i32;
        }
        // SAFETY: plain Win32 calls on this process's own standard handles and console.
        unsafe {
            let out = GetStdHandle(STD_OUTPUT_HANDLE);
            // 0: no handle at all; -1: INVALID_HANDLE_VALUE. Either way, nothing redirected.
            if out == 0 || out == -1 {
                // Fails when started from Explorer (no parent console): then there is no one
                // to print to anyway.
                AttachConsole(ATTACH_PARENT_PROCESS);
            }
        }
    }
}
