//! A CLAP plugin's editor (`clap.gui`), embedded in a studio window, and the plugin's timers
//! and file descriptors (`timer-support`, `posix-fd-support`). Main thread only.

use super::plugin::Plugin;
use crate::editor::{Api, Window, WindowEvent, API};
use clap_sys::ext::gui::{clap_plugin_gui, clap_window, clap_window_handle, CLAP_EXT_GUI};
use clap_sys::ext::posix_fd_support::{clap_plugin_posix_fd_support, CLAP_EXT_POSIX_FD_SUPPORT};
use clap_sys::ext::timer_support::{clap_plugin_timer_support, CLAP_EXT_TIMER_SUPPORT};
use std::ffi::CStr;
use std::sync::atomic::Ordering;
use std::time::Instant;

fn api_name() -> Result<&'static CStr, String> {
    match API {
        Some(Api::X11) => Ok(clap_sys::ext::gui::CLAP_WINDOW_API_X11),
        Some(Api::Win32) => Ok(clap_sys::ext::gui::CLAP_WINDOW_API_WIN32),
        None => Err("plugin editors are not supported on this platform yet".into()),
    }
}

fn gui(plugin: &Plugin) -> Option<&clap_plugin_gui> {
    plugin.ext::<clap_plugin_gui>(CLAP_EXT_GUI)
}

/// Whether the plugin has an editor for this platform's window system.
pub(crate) fn has_editor(plugin: &Plugin) -> bool {
    let (Some(gui), Ok(api)) = (gui(plugin), api_name()) else {
        return false;
    };
    gui.is_api_supported
        .is_some_and(|f| unsafe { f(plugin.raw(), api.as_ptr(), false) })
}

pub(crate) struct ClapEditor {
    window: Window,
    resizable: bool,
}

impl ClapEditor {
    /// Creates the plugin's GUI and embeds it in a new window titled `title`.
    pub fn open(plugin: &Plugin, title: &str) -> Result<ClapEditor, String> {
        let api = api_name()?;
        let gui = gui(plugin).ok_or("the plugin has no editor")?;
        if !has_editor(plugin) {
            return Err("the plugin's editor does not support this window system".into());
        }
        let raw = plugin.raw();
        let create = gui.create.ok_or("the plugin's editor is incomplete")?;
        if !unsafe { create(raw, api.as_ptr(), false) } {
            return Err("the plugin could not create its editor".into());
        }
        let destroy = || {
            if let Some(d) = gui.destroy {
                unsafe { d(raw) };
            }
        };
        if let Some(scale) = gui.set_scale {
            unsafe { scale(raw, 1.0) };
        }
        let (mut w, mut h) = (0u32, 0u32);
        let sized = gui
            .get_size
            .is_some_and(|f| unsafe { f(raw, &mut w, &mut h) });
        if !sized || w == 0 || h == 0 {
            (w, h) = (640, 400);
        }
        let resizable = gui.can_resize.is_some_and(|f| unsafe { f(raw) });
        let window = match Window::new(title, w, h, resizable) {
            Ok(win) => win,
            Err(e) => {
                destroy();
                return Err(e);
            }
        };
        let parent = clap_window {
            api: api.as_ptr(),
            specific: match API {
                Some(Api::Win32) => clap_window_handle {
                    win32: window.handle() as *mut std::ffi::c_void,
                },
                _ => clap_window_handle {
                    x11: window.handle() as _,
                },
            },
        };
        let parented = gui.set_parent.is_some_and(|f| unsafe { f(raw, &parent) });
        if !parented {
            destroy();
            return Err("the plugin could not embed its editor".into());
        }
        if let Some(show) = gui.show {
            unsafe { show(raw) };
        }
        plugin.host().gui_closed.store(false, Ordering::Relaxed);
        Ok(ClapEditor { window, resizable })
    }

    /// Window events and resize requests. Returns false once the editor should close.
    pub fn idle(&mut self, plugin: &Plugin) -> bool {
        let Some(gui) = gui(plugin) else {
            return false;
        };
        let raw = plugin.raw();
        if plugin.host().gui_closed.swap(false, Ordering::AcqRel) {
            return false;
        }
        let asked = plugin.host().gui_resize.swap(0, Ordering::AcqRel);
        if asked != 0 {
            let (w, h) = ((asked >> 32) as u32, asked as u32);
            self.window.resize(w, h);
            if let Some(set) = gui.set_size {
                unsafe { set(raw, w, h) };
            }
        }
        for e in self.window.poll() {
            match e {
                WindowEvent::Closed => return false,
                WindowEvent::Resized(mut w, mut h) if self.resizable => {
                    if let Some(adjust) = gui.adjust_size {
                        unsafe { adjust(raw, &mut w, &mut h) };
                    }
                    if let Some(set) = gui.set_size {
                        unsafe { set(raw, w, h) };
                    }
                    if (w, h) != self.window.size() {
                        self.window.resize(w, h);
                    }
                }
                WindowEvent::Resized(..) => {}
            }
        }
        true
    }

    pub fn close(self, plugin: &Plugin) {
        if let Some(gui) = gui(plugin) {
            unsafe {
                if let Some(hide) = gui.hide {
                    hide(plugin.raw());
                }
                if let Some(destroy) = gui.destroy {
                    destroy(plugin.raw());
                }
            }
        }
        drop(self.window);
    }
}

/// Fires the plugin's due timers and ready file descriptors.
pub(crate) fn run_loop(plugin: &Plugin) {
    let (due, ready) = {
        let mut rl = plugin.host().run_loop.lock().unwrap();
        if rl.is_empty() {
            return;
        }
        (rl.due(Instant::now()), rl.ready_fds())
    };
    let raw = plugin.raw();
    if !due.is_empty() {
        if let Some(on_timer) = plugin
            .ext::<clap_plugin_timer_support>(CLAP_EXT_TIMER_SUPPORT)
            .and_then(|t| t.on_timer)
        {
            for (id, ()) in due {
                unsafe { on_timer(raw, id) };
            }
        }
    }
    if !ready.is_empty() {
        if let Some(on_fd) = plugin
            .ext::<clap_plugin_posix_fd_support>(CLAP_EXT_POSIX_FD_SUPPORT)
            .and_then(|t| t.on_fd)
        {
            for (fd, flags, ()) in ready {
                unsafe { on_fd(raw, fd, flags) };
            }
        }
    }
}
