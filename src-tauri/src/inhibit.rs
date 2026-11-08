//! Keeps the screen awake and the machine from suspending while the transport plays or records
//! on Linux, as media players do: a take is not cut short by the screen locker or a suspend.
//!
//! It asks the XDG desktop portal (`org.freedesktop.portal.Inhibit`, which GNOME, KDE and
//! xdg-desktop-portal-hyprland implement) and, where there is no portal, the
//! `org.freedesktop.ScreenSaver` service (which hypridle, swayidle helpers, KDE and Xfce answer).
//! The hold is released as soon as the transport stops. Without a session bus or either service
//! it does nothing.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use studio_server::state::AppState;
use tauri::{AppHandle, Manager};
use zbus::zvariant::{OwnedObjectPath, Value};
use zbus::Connection;

const REASON: &str = "Playing or recording in nervess studio";
/// Portal flags: 4 = suspend, 8 = idle (screen blank and lock).
const SUSPEND_AND_IDLE: u32 = 4 | 8;

pub fn start(app: &AppHandle) {
    let state = app.state::<crate::Shell>().state.clone();
    tauri::async_runtime::spawn(async move {
        let Ok(conn) = Connection::session().await else {
            return;
        };
        watch(conn, state).await;
    });
}

/// A hold on idle and suspend, released with [`release`].
enum Hold {
    Portal(OwnedObjectPath),
    ScreenSaver(u32),
}

async fn watch(conn: Connection, state: AppState) {
    let mut hold: Option<Hold> = None;
    loop {
        tokio::time::sleep(Duration::from_millis(500)).await;
        let playing = state.audio.lock().unwrap().status().playing;
        match (playing, hold.is_some()) {
            (true, false) => hold = acquire(&conn).await,
            (false, true) => {
                if let Some(h) = hold.take() {
                    release(&conn, h).await;
                }
            }
            _ => {}
        }
    }
}

/// A service that never answers (a portal without a working backend) must not hold up the
/// next try.
const ANSWER_WITHIN: Duration = Duration::from_secs(3);

async fn within<T>(f: impl std::future::Future<Output = zbus::Result<T>>) -> Result<T, String> {
    match tokio::time::timeout(ANSWER_WITHIN, f).await {
        Ok(r) => r.map_err(|e| e.to_string()),
        Err(_) => Err("no answer".into()),
    }
}

/// Set once the portal failed: later plays go straight to the ScreenSaver service.
static NO_PORTAL: AtomicBool = AtomicBool::new(false);

async fn acquire(conn: &Connection) -> Option<Hold> {
    if !NO_PORTAL.load(Ordering::Relaxed) {
        match within(portal_inhibit(conn)).await {
            Ok(handle) => return Some(Hold::Portal(handle)),
            Err(e) => {
                NO_PORTAL.store(true, Ordering::Relaxed);
                eprintln!("idle inhibit: no portal ({e}); using org.freedesktop.ScreenSaver");
            }
        }
    }
    match within(screensaver_inhibit(conn)).await {
        Ok(cookie) => Some(Hold::ScreenSaver(cookie)),
        Err(e) => {
            eprintln!("idle inhibit: unavailable ({e})");
            None
        }
    }
}

async fn portal_inhibit(conn: &Connection) -> zbus::Result<OwnedObjectPath> {
    let proxy = zbus::Proxy::new(
        conn,
        "org.freedesktop.portal.Desktop",
        "/org/freedesktop/portal/desktop",
        "org.freedesktop.portal.Inhibit",
    )
    .await?;
    let mut options: HashMap<&str, Value<'_>> = HashMap::new();
    options.insert("reason", Value::from(REASON));
    // The parent window is "" (the portal then asks nobody; Wayland handles need a protocol
    // WebKitGTK does not expose).
    proxy
        .call("Inhibit", &("", SUSPEND_AND_IDLE, options))
        .await
}

async fn screensaver_inhibit(conn: &Connection) -> zbus::Result<u32> {
    let proxy = zbus::Proxy::new(
        conn,
        "org.freedesktop.ScreenSaver",
        "/org/freedesktop/ScreenSaver",
        "org.freedesktop.ScreenSaver",
    )
    .await?;
    proxy.call("Inhibit", &("nervess studio", REASON)).await
}

async fn release(conn: &Connection, hold: Hold) {
    let result = match hold {
        Hold::Portal(handle) => {
            match zbus::Proxy::new(
                conn,
                "org.freedesktop.portal.Desktop",
                handle,
                "org.freedesktop.portal.Request",
            )
            .await
            {
                Ok(p) => p.call::<_, _, ()>("Close", &()).await,
                Err(e) => Err(e),
            }
        }
        Hold::ScreenSaver(cookie) => {
            match zbus::Proxy::new(
                conn,
                "org.freedesktop.ScreenSaver",
                "/org/freedesktop/ScreenSaver",
                "org.freedesktop.ScreenSaver",
            )
            .await
            {
                Ok(p) => p.call::<_, _, ()>("UnInhibit", &(cookie,)).await,
                Err(e) => Err(e),
            }
        }
    };
    if let Err(e) = result {
        eprintln!("idle inhibit: release failed ({e})");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_service_that_never_answers_gives_up() {
        tauri::async_runtime::block_on(async {
            let never = std::future::pending::<zbus::Result<u32>>();
            assert_eq!(within(never).await, Err("no answer".to_string()));
        });
    }
}
