//! Editor windows on X11 (also XWayland): a plain top-level window per editor, on its own
//! connection, that the plugin embeds its view into by window id.

use super::WindowEvent;
use x11rb::connection::Connection;
use x11rb::properties::WmSizeHints;
use x11rb::protocol::xproto::{
    AtomEnum, ConfigureWindowAux, ConnectionExt, CreateWindowAux, EventMask, PropMode, WindowClass,
};
use x11rb::protocol::Event;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

pub(crate) fn display_available() -> bool {
    std::env::var_os("DISPLAY").is_some_and(|d| !d.is_empty())
}

pub(crate) struct Window {
    conn: RustConnection,
    id: u32,
    delete: u32,
}

fn err(e: impl std::fmt::Display) -> String {
    format!("X11: {e}")
}

fn intern(conn: &RustConnection, name: &str) -> Result<u32, String> {
    Ok(conn
        .intern_atom(false, name.as_bytes())
        .map_err(err)?
        .reply()
        .map_err(err)?
        .atom)
}

impl Window {
    pub fn new(title: &str, width: u32, height: u32, resizable: bool) -> Result<Window, String> {
        if !display_available() {
            return Err("no X display (DISPLAY is not set)".into());
        }
        let (conn, screen) = x11rb::connect(None).map_err(err)?;
        let root = conn.setup().roots[screen].root;
        let id = conn.generate_id().map_err(err)?;
        conn.create_window(
            x11rb::COPY_DEPTH_FROM_PARENT,
            id,
            root,
            0,
            0,
            width as u16,
            height as u16,
            0,
            WindowClass::INPUT_OUTPUT,
            x11rb::COPY_FROM_PARENT,
            &CreateWindowAux::new().event_mask(EventMask::STRUCTURE_NOTIFY),
        )
        .map_err(err)?;
        let utf8 = intern(&conn, "UTF8_STRING")?;
        let net_name = intern(&conn, "_NET_WM_NAME")?;
        let protocols = intern(&conn, "WM_PROTOCOLS")?;
        let delete = intern(&conn, "WM_DELETE_WINDOW")?;
        conn.change_property8(
            PropMode::REPLACE,
            id,
            AtomEnum::WM_NAME,
            AtomEnum::STRING,
            title.as_bytes(),
        )
        .map_err(err)?;
        conn.change_property8(PropMode::REPLACE, id, net_name, utf8, title.as_bytes())
            .map_err(err)?;
        conn.change_property32(PropMode::REPLACE, id, protocols, AtomEnum::ATOM, &[delete])
            .map_err(err)?;
        let w = Window { conn, id, delete };
        w.set_hints(width, height, resizable)?;
        w.conn.map_window(id).map_err(err)?;
        w.conn.flush().map_err(err)?;
        Ok(w)
    }

    fn set_hints(&self, width: u32, height: u32, resizable: bool) -> Result<(), String> {
        let mut hints = WmSizeHints::new();
        if !resizable {
            hints.min_size = Some((width as i32, height as i32));
            hints.max_size = Some((width as i32, height as i32));
        }
        hints.set_normal_hints(&self.conn, self.id).map_err(err)?;
        Ok(())
    }

    pub fn handle(&self) -> usize {
        self.id as usize
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        let _ = self.conn.configure_window(
            self.id,
            &ConfigureWindowAux::new().width(width).height(height),
        );
        let _ = self.conn.flush();
    }

    pub fn poll(&mut self) -> Vec<WindowEvent> {
        let mut out = Vec::new();
        loop {
            match self.conn.poll_for_event() {
                Ok(Some(Event::ClientMessage(m)))
                    if m.window == self.id && m.data.as_data32()[0] == self.delete =>
                {
                    out.push(WindowEvent::Closed)
                }
                Ok(Some(Event::ConfigureNotify(c))) if c.window == self.id => {
                    out.push(WindowEvent::Resized(c.width as u32, c.height as u32))
                }
                Ok(Some(Event::DestroyNotify(d))) if d.window == self.id => {
                    out.push(WindowEvent::Closed)
                }
                Ok(Some(_)) => {}
                Ok(None) => break,
                // The X server went away: the editor is gone.
                Err(_) => {
                    out.push(WindowEvent::Closed);
                    break;
                }
            }
        }
        out
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        let _ = self.conn.destroy_window(self.id);
        let _ = self.conn.flush();
    }
}
