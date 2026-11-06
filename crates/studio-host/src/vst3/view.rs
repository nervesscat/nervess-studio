//! A VST3 plugin's editor (`IPlugView`), embedded in a studio window. The host's `IPlugFrame`
//! takes the view's resize requests and, on Linux, is also the `IRunLoop` the view registers its
//! timers and file descriptors with. Main thread only.

use super::plugin::Plugin;
use crate::editor::{Api, Window, WindowEvent, API};
use std::cell::RefCell;
use std::ffi::c_void;
use std::ptr;
use vst3::Steinberg::Vst::IEditControllerTrait;
use vst3::Steinberg::{
    kPlatformTypeHWND, kPlatformTypeX11EmbedWindowID, kResultFalse, kResultOk, kResultTrue,
    tresult, FIDString, IPlugFrame, IPlugFrameTrait, IPlugView, IPlugViewTrait, ViewRect,
};
use vst3::{Class, ComPtr, ComWrapper};
#[cfg(target_os = "linux")]
use {
    crate::editor::RunLoop,
    vst3::ComRef,
    vst3::Steinberg::Linux::{
        FileDescriptor, IEventHandler, IEventHandlerTrait, IRunLoop, IRunLoopTrait, ITimerHandler,
        ITimerHandlerTrait, TimerInterval,
    },
};

fn platform_type() -> Result<FIDString, String> {
    match API {
        Some(Api::X11) => Ok(kPlatformTypeX11EmbedWindowID),
        Some(Api::Win32) => Ok(kPlatformTypeHWND),
        None => Err("plugin editors are not supported on this platform yet".into()),
    }
}

fn rect(w: u32, h: u32) -> ViewRect {
    ViewRect {
        left: 0,
        top: 0,
        right: w as i32,
        bottom: h as i32,
    }
}

fn size_of(r: &ViewRect) -> (u32, u32) {
    (
        (r.right - r.left).max(0) as u32,
        (r.bottom - r.top).max(0) as u32,
    )
}

/// What the view sees of its host window.
struct Frame {
    window: RefCell<Option<Window>>,
    #[cfg(target_os = "linux")]
    run_loop: RefCell<RunLoop<ComPtr<ITimerHandler>, ComPtr<IEventHandler>>>,
}

#[cfg(target_os = "linux")]
impl Class for Frame {
    type Interfaces = (IPlugFrame, IRunLoop);
}

#[cfg(not(target_os = "linux"))]
impl Class for Frame {
    type Interfaces = (IPlugFrame,);
}

impl IPlugFrameTrait for Frame {
    unsafe fn resizeView(&self, view: *mut IPlugView, new_size: *mut ViewRect) -> tresult {
        let (Some(r), false) = (new_size.as_mut(), view.is_null()) else {
            return kResultFalse;
        };
        let (w, h) = size_of(r);
        if let Some(win) = self.window.borrow_mut().as_mut() {
            win.resize(w, h);
        }
        // The window has its new size: tell the view (as hosts do, from within the request).
        ((*(*view).vtbl).onSize)(view, r);
        kResultTrue
    }
}

#[cfg(target_os = "linux")]
impl IRunLoopTrait for Frame {
    unsafe fn registerEventHandler(
        &self,
        handler: *mut IEventHandler,
        fd: FileDescriptor,
    ) -> tresult {
        let Some(h) = ComRef::from_raw(handler) else {
            return vst3::Steinberg::kInvalidArgument;
        };
        self.run_loop
            .borrow_mut()
            .set_fd(fd, crate::editor::FD_READ, h.to_com_ptr());
        kResultTrue
    }
    unsafe fn unregisterEventHandler(&self, handler: *mut IEventHandler) -> tresult {
        let removed = self
            .run_loop
            .borrow_mut()
            .remove_fds_where(|h| h.as_ptr() == handler);
        if removed {
            kResultTrue
        } else {
            kResultFalse
        }
    }
    unsafe fn registerTimer(
        &self,
        handler: *mut ITimerHandler,
        milliseconds: TimerInterval,
    ) -> tresult {
        let Some(h) = ComRef::from_raw(handler) else {
            return vst3::Steinberg::kInvalidArgument;
        };
        self.run_loop
            .borrow_mut()
            .add_timer(milliseconds, h.to_com_ptr());
        kResultTrue
    }
    unsafe fn unregisterTimer(&self, handler: *mut ITimerHandler) -> tresult {
        let removed = self
            .run_loop
            .borrow_mut()
            .remove_timers_where(|h| h.as_ptr() == handler);
        if removed {
            kResultTrue
        } else {
            kResultFalse
        }
    }
}

/// Whether the plugin's controller makes an editor view for this platform.
pub(crate) fn has_editor(plugin: &Plugin) -> bool {
    let (Some(c), Ok(ptype)) = (&plugin.controller, platform_type()) else {
        return false;
    };
    let Some(view) = (unsafe { ComPtr::from_raw(c.createView(c"editor".as_ptr())) }) else {
        return false;
    };
    unsafe { view.isPlatformTypeSupported(ptype) == kResultTrue }
}

pub(crate) struct Vst3Editor {
    view: ComPtr<IPlugView>,
    frame: ComWrapper<Frame>,
    resizable: bool,
}

// SAFETY: used under the plugins' main-thread lock only.
unsafe impl Send for Vst3Editor {}

impl Vst3Editor {
    pub fn open(plugin: &Plugin, title: &str) -> Result<Vst3Editor, String> {
        let ptype = platform_type()?;
        let c = plugin
            .controller
            .as_ref()
            .ok_or("the plugin has no edit controller")?;
        let view = unsafe { ComPtr::from_raw(c.createView(c"editor".as_ptr())) }
            .ok_or("the plugin has no editor")?;
        if unsafe { view.isPlatformTypeSupported(ptype) } != kResultTrue {
            return Err("the plugin's editor does not support this window system".into());
        }
        let frame = ComWrapper::new(Frame {
            window: RefCell::new(None),
            #[cfg(target_os = "linux")]
            run_loop: RefCell::new(RunLoop::default()),
        });
        let frame_ptr = frame
            .as_com_ref::<IPlugFrame>()
            .map_or(ptr::null_mut(), |r| r.as_ptr());
        unsafe { view.setFrame(frame_ptr) };
        let mut r = rect(0, 0);
        let sized = unsafe { view.getSize(&mut r) } == kResultOk;
        let (mut w, mut h) = size_of(&r);
        if !sized || w == 0 || h == 0 {
            (w, h) = (640, 400);
        }
        let resizable = unsafe { view.canResize() } == kResultTrue;
        let window = match Window::new(title, w, h, resizable) {
            Ok(win) => win,
            Err(e) => {
                unsafe { view.setFrame(ptr::null_mut()) };
                return Err(e);
            }
        };
        let handle = window.handle() as *mut c_void;
        *frame.window.borrow_mut() = Some(window);
        if unsafe { view.attached(handle, ptype) } != kResultOk {
            unsafe { view.setFrame(ptr::null_mut()) };
            return Err("the plugin could not embed its editor".into());
        }
        Ok(Vst3Editor {
            view,
            frame,
            resizable,
        })
    }

    /// Timers, fds and window events. Returns false once the editor should close.
    pub fn idle(&mut self) -> bool {
        #[cfg(target_os = "linux")]
        {
            let (due, ready) = {
                let mut rl = self.frame.run_loop.borrow_mut();
                (rl.due(std::time::Instant::now()), rl.ready_fds())
            };
            for (_, t) in due {
                unsafe { t.onTimer() };
            }
            for (fd, _, h) in ready {
                unsafe { h.onFDIsSet(fd) };
            }
        }
        let events = match self.frame.window.borrow_mut().as_mut() {
            Some(w) => w.poll(),
            None => return false,
        };
        for e in events {
            match e {
                WindowEvent::Closed => return false,
                WindowEvent::Resized(w, h) if self.resizable => {
                    let mut r = rect(w, h);
                    unsafe {
                        self.view.checkSizeConstraint(&mut r);
                        self.view.onSize(&mut r);
                    }
                    let (cw, ch) = size_of(&r);
                    if (cw, ch) != (w, h) {
                        if let Some(win) = self.frame.window.borrow_mut().as_mut() {
                            win.resize(cw, ch);
                        }
                    }
                }
                WindowEvent::Resized(..) => {}
            }
        }
        true
    }

    pub fn close(self) {
        unsafe {
            self.view.removed();
            self.view.setFrame(ptr::null_mut());
        }
        drop(self.view);
        self.frame.window.borrow_mut().take();
    }
}
