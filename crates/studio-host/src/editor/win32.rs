//! Editor windows on Windows: a top-level `HWND` per editor that the plugin parents its view
//! to. Messages are pumped for the whole thread in `poll`, which also serves the plugin's own
//! child windows.

use super::WindowEvent;
use std::cell::RefCell;
use std::sync::Once;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AdjustWindowRectEx, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
    LoadCursorW, PeekMessageW, RegisterClassW, SetWindowPos, ShowWindow, TranslateMessage,
    CS_HREDRAW, CS_VREDRAW, CW_USEDEFAULT, IDC_ARROW, MSG, PM_REMOVE, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOZORDER, SW_SHOW, WM_CLOSE, WM_SIZE, WNDCLASSW, WS_CAPTION, WS_CLIPCHILDREN,
    WS_MINIMIZEBOX, WS_OVERLAPPEDWINDOW, WS_SYSMENU,
};

const CLASS: &str = "NervessStudioPluginEditor";

thread_local! {
    /// Events the window procedure saw, by window, until `poll` collects them.
    static EVENTS: RefCell<Vec<(HWND, WindowEvent)>> = const { RefCell::new(Vec::new()) };
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        // Closing is the host's call (it tears the plugin view down first).
        WM_CLOSE => {
            EVENTS.with(|e| e.borrow_mut().push((hwnd, WindowEvent::Closed)));
            0
        }
        WM_SIZE => {
            let (w, h) = ((lp & 0xffff) as u32, ((lp >> 16) & 0xffff) as u32);
            EVENTS.with(|e| e.borrow_mut().push((hwnd, WindowEvent::Resized(w, h))));
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

fn register_class() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| unsafe {
        let name = wide(CLASS);
        let class = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: GetModuleHandleW(std::ptr::null()),
            hIcon: std::ptr::null_mut(),
            hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
            hbrBackground: std::ptr::null_mut(),
            lpszMenuName: std::ptr::null(),
            lpszClassName: name.as_ptr(),
        };
        RegisterClassW(&class);
    });
}

pub(crate) struct Window {
    hwnd: HWND,
    style: u32,
}

// SAFETY: used under the plugins' main-thread lock only, from the thread that made it.
unsafe impl Send for Window {}

fn outer_size(style: u32, width: u32, height: u32) -> (i32, i32) {
    let mut r = RECT {
        left: 0,
        top: 0,
        right: width as i32,
        bottom: height as i32,
    };
    unsafe { AdjustWindowRectEx(&mut r, style, 0, 0) };
    (r.right - r.left, r.bottom - r.top)
}

impl Window {
    pub fn new(title: &str, width: u32, height: u32, resizable: bool) -> Result<Window, String> {
        register_class();
        let style = if resizable {
            WS_OVERLAPPEDWINDOW
        } else {
            WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX
        } | WS_CLIPCHILDREN;
        let (w, h) = outer_size(style, width, height);
        let class = wide(CLASS);
        let title = wide(title);
        let hwnd = unsafe {
            CreateWindowExW(
                0,
                class.as_ptr(),
                title.as_ptr(),
                style,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                w,
                h,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                GetModuleHandleW(std::ptr::null()),
                std::ptr::null(),
            )
        };
        if hwnd.is_null() {
            return Err("could not create the editor window".into());
        }
        unsafe { ShowWindow(hwnd, SW_SHOW) };
        Ok(Window { hwnd, style })
    }

    pub fn handle(&self) -> usize {
        self.hwnd as usize
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        let (w, h) = outer_size(self.style, width, height);
        unsafe {
            SetWindowPos(
                self.hwnd,
                std::ptr::null_mut(),
                0,
                0,
                w,
                h,
                SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
            )
        };
    }

    pub fn poll(&mut self) -> Vec<WindowEvent> {
        unsafe {
            let mut msg: MSG = std::mem::zeroed();
            while PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        EVENTS.with(|e| {
            let mut all = e.borrow_mut();
            let mine = all
                .iter()
                .filter(|(h, _)| *h == self.hwnd)
                .map(|(_, ev)| *ev)
                .collect();
            all.retain(|(h, _)| *h != self.hwnd);
            mine
        })
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        unsafe { DestroyWindow(self.hwnd) };
        EVENTS.with(|e| e.borrow_mut().retain(|(h, _)| *h != self.hwnd));
    }
}
