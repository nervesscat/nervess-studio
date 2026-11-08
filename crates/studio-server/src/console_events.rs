//! Windows' ways of ending a console program besides Ctrl-C: Ctrl-Break, closing its console
//! window, the user logging off and the system shutting down. Each is a reason to stop
//! gracefully (save, then close sockets), like SIGTERM on Unix.
//!
//! Windows ends the process once the handler returns, or after its grace period (about 5 s for
//! a closed window, longer at shutdown); tokio holds the handler until the process exits, so
//! the shutdown runs in that time.

/// Resolves on the first of Ctrl-Break, console close, logoff or shutdown; never elsewhere, or
/// when the events cannot be listened for (no console).
pub async fn ended() {
    #[cfg(windows)]
    {
        use tokio::signal::windows;
        let (brk, close, logoff, shutdown) = (
            windows::ctrl_break(),
            windows::ctrl_close(),
            windows::ctrl_logoff(),
            windows::ctrl_shutdown(),
        );
        // Each event has its own type; listen to each the same way.
        macro_rules! on {
            ($r:expr) => {
                async {
                    match $r {
                        Ok(mut s) => {
                            s.recv().await;
                        }
                        Err(_) => std::future::pending::<()>().await,
                    }
                }
            };
        }
        tokio::select! {
            _ = on!(brk) => {}
            _ = on!(close) => {}
            _ = on!(logoff) => {}
            _ = on!(shutdown) => {}
        }
    }
    #[cfg(not(windows))]
    std::future::pending::<()>().await
}
