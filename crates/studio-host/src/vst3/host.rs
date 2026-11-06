//! The host's COM objects: the application context plugins are initialised with, the component
//! handler, memory streams for state, and the event and parameter-change lists handed to
//! `process`. The lists are preallocated: nothing here allocates on the audio thread.

use crate::live::Shared;
use std::cell::{Cell, RefCell, UnsafeCell};
use std::ffi::{c_char, c_void};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use vst3::Steinberg::Vst::{
    Event, IComponentHandler, IComponentHandlerTrait, IEventList, IEventListTrait,
    IHostApplication, IHostApplicationTrait, IParamValueQueue, IParamValueQueueTrait,
    IParameterChanges, IParameterChangesTrait, ParamID, ParamValue, String128, TChar,
};
use vst3::Steinberg::{
    int32, int64, kInvalidArgument, kNotImplemented, kResultFalse, kResultOk, tresult, IBStream,
    IBStreamTrait, IBStream_::IStreamSeekMode_, TUID,
};
use vst3::{Class, ComWrapper};

/// A fixed-size C string field as a `String`.
pub(crate) fn c_text(buf: &[c_char]) -> String {
    let bytes: Vec<u8> = buf
        .iter()
        .take_while(|c| **c != 0)
        .map(|c| *c as u8)
        .collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

/// A UTF-16 `String128` as a `String`.
pub(crate) fn w_text(buf: &[TChar]) -> String {
    let n = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..n])
}

pub(crate) fn write_w(dst: &mut [TChar], s: &str) {
    let mut n = 0;
    for (d, c) in dst.iter_mut().zip(s.encode_utf16()) {
        *d = c;
        n += 1;
    }
    if let Some(end) = dst.get_mut(n.min(dst.len().saturating_sub(1))) {
        *end = 0;
    }
}

pub(crate) struct HostApp;

impl Class for HostApp {
    type Interfaces = (IHostApplication,);
}

impl IHostApplicationTrait for HostApp {
    unsafe fn getName(&self, name: *mut String128) -> tresult {
        write_w(&mut *name, "nervess-studio");
        kResultOk
    }

    unsafe fn createInstance(
        &self,
        _cid: *mut TUID,
        _iid: *mut TUID,
        obj: *mut *mut c_void,
    ) -> tresult {
        // No host-made IMessage / IAttributeList yet: plugins fall back to not messaging.
        if !obj.is_null() {
            *obj = std::ptr::null_mut();
        }
        kNotImplemented
    }
}

/// Receives edits the plugin makes on its own (from its editor) and restart requests.
#[derive(Default)]
pub(crate) struct Handler {
    pub restart: AtomicBool,
    /// The running device's shared state, once there is one (not while scanning).
    pub shared: OnceLock<Arc<Shared>>,
}

/// Restart reasons that need the component deactivated and activated again.
const RESTART_FLAGS: int32 = vst3::Steinberg::Vst::RestartFlags_::kReloadComponent
    | vst3::Steinberg::Vst::RestartFlags_::kIoChanged
    | vst3::Steinberg::Vst::RestartFlags_::kLatencyChanged;

impl Class for Handler {
    type Interfaces = (IComponentHandler,);
}

impl IComponentHandlerTrait for Handler {
    unsafe fn beginEdit(&self, _id: ParamID) -> tresult {
        kResultOk
    }
    unsafe fn performEdit(&self, id: ParamID, value: ParamValue) -> tresult {
        // The edit reaches the controller only: the processor gets it in its next block.
        if let Some(s) = self.shared.get() {
            s.edits.record(id, value, true);
        }
        kResultOk
    }
    unsafe fn endEdit(&self, _id: ParamID) -> tresult {
        kResultOk
    }
    unsafe fn restartComponent(&self, flags: int32) -> tresult {
        if flags & RESTART_FLAGS != 0 {
            self.restart.store(true, Ordering::Release);
        }
        kResultOk
    }
}

/// An in-memory `IBStream`, for moving state between component, controller and project.
#[derive(Default)]
pub(crate) struct MemStream {
    pub data: RefCell<Vec<u8>>,
    pos: Cell<usize>,
}

impl MemStream {
    pub fn new(data: Vec<u8>) -> ComWrapper<MemStream> {
        ComWrapper::new(MemStream {
            data: RefCell::new(data),
            pos: Cell::new(0),
        })
    }

    pub fn rewind(&self) {
        self.pos.set(0);
    }
}

impl Class for MemStream {
    type Interfaces = (IBStream,);
}

impl IBStreamTrait for MemStream {
    unsafe fn read(&self, buffer: *mut c_void, n: int32, read: *mut int32) -> tresult {
        let data = self.data.borrow();
        let pos = self.pos.get().min(data.len());
        let n = (n.max(0) as usize).min(data.len() - pos);
        if n > 0 {
            std::ptr::copy_nonoverlapping(data[pos..].as_ptr(), buffer as *mut u8, n);
        }
        self.pos.set(pos + n);
        if !read.is_null() {
            *read = n as int32;
        }
        kResultOk
    }

    unsafe fn write(&self, buffer: *mut c_void, n: int32, written: *mut int32) -> tresult {
        if n < 0 || (n > 0 && buffer.is_null()) {
            return kInvalidArgument;
        }
        let mut data = self.data.borrow_mut();
        let pos = self.pos.get();
        let n = n as usize;
        if data.len() < pos + n {
            data.resize(pos + n, 0);
        }
        if n > 0 {
            std::ptr::copy_nonoverlapping(buffer as *const u8, data[pos..].as_mut_ptr(), n);
        }
        self.pos.set(pos + n);
        if !written.is_null() {
            *written = n as int32;
        }
        kResultOk
    }

    unsafe fn seek(&self, pos: int64, mode: int32, result: *mut int64) -> tresult {
        let len = self.data.borrow().len() as i64;
        let base = match mode as u32 {
            m if m == IStreamSeekMode_::kIBSeekSet as u32 => 0,
            m if m == IStreamSeekMode_::kIBSeekCur as u32 => self.pos.get() as i64,
            m if m == IStreamSeekMode_::kIBSeekEnd as u32 => len,
            _ => return kInvalidArgument,
        };
        let to = (base + pos).max(0);
        self.pos.set(to as usize);
        if !result.is_null() {
            *result = to;
        }
        kResultOk
    }

    unsafe fn tell(&self, pos: *mut int64) -> tresult {
        if pos.is_null() {
            return kInvalidArgument;
        }
        *pos = self.pos.get() as int64;
        kResultOk
    }
}

/// Events for one block. Input lists are filled by the host; output lists accept and drop.
pub(crate) struct EventList {
    events: UnsafeCell<Vec<Event>>,
    output: bool,
}

impl EventList {
    pub fn new(capacity: usize, output: bool) -> ComWrapper<EventList> {
        ComWrapper::new(EventList {
            events: UnsafeCell::new(Vec::with_capacity(capacity)),
            output,
        })
    }

    /// Queues an event; dropped when the list is full.
    pub fn push(&self, e: Event) {
        // SAFETY: the list is only touched by its owner and by the plugin during `process`,
        // never at the same time.
        let v = unsafe { &mut *self.events.get() };
        if v.len() < v.capacity() {
            v.push(e);
        }
    }

    pub fn clear(&self) {
        unsafe { &mut *self.events.get() }.clear();
    }
}

impl Class for EventList {
    type Interfaces = (IEventList,);
}

impl IEventListTrait for EventList {
    unsafe fn getEventCount(&self) -> int32 {
        (&*self.events.get()).len() as int32
    }

    unsafe fn getEvent(&self, index: int32, e: *mut Event) -> tresult {
        match (&*self.events.get()).get(index as usize) {
            Some(ev) if !e.is_null() => {
                *e = *ev;
                kResultOk
            }
            _ => kInvalidArgument,
        }
    }

    unsafe fn addEvent(&self, _e: *mut Event) -> tresult {
        if self.output {
            kResultOk
        } else {
            kResultFalse
        }
    }
}

/// One parameter's change in a block: a single point at offset 0 (the device traits have no
/// sample offsets).
pub(crate) struct ParamQueue {
    id: Cell<ParamID>,
    value: Cell<ParamValue>,
}

impl Class for ParamQueue {
    type Interfaces = (IParamValueQueue,);
}

impl IParamValueQueueTrait for ParamQueue {
    unsafe fn getParameterId(&self) -> ParamID {
        self.id.get()
    }
    unsafe fn getPointCount(&self) -> int32 {
        1
    }
    unsafe fn getPoint(&self, index: int32, offset: *mut int32, value: *mut ParamValue) -> tresult {
        if index != 0 || offset.is_null() || value.is_null() {
            return kInvalidArgument;
        }
        *offset = 0;
        *value = self.value.get();
        kResultOk
    }
    unsafe fn addPoint(&self, _offset: int32, value: ParamValue, index: *mut int32) -> tresult {
        // Output queues keep the latest point: the block's final value is what the host reports.
        self.value.set(value);
        if !index.is_null() {
            *index = 0;
        }
        kResultOk
    }
}

/// The parameter changes of one block, from a fixed pool of queues. Output lists collect the
/// changes the processor reports (one queue per parameter, its last value) for
/// [`ParamChanges::drain`]; past the pool's size further parameters are dropped.
pub(crate) struct ParamChanges {
    queues: Vec<ComWrapper<ParamQueue>>,
    used: Cell<usize>,
    output: bool,
}

impl ParamChanges {
    pub fn new(capacity: usize, output: bool) -> ComWrapper<ParamChanges> {
        let queues = (0..capacity.max(1))
            .map(|_| {
                ComWrapper::new(ParamQueue {
                    id: Cell::new(0),
                    value: Cell::new(0.0),
                })
            })
            .collect();
        ComWrapper::new(ParamChanges {
            queues,
            used: Cell::new(0),
            output,
        })
    }

    /// Sets a parameter's value for the next block; a value already queued is replaced.
    pub fn set(&self, id: ParamID, value: ParamValue) {
        let used = self.used.get();
        if let Some(q) = self.queues[..used].iter().find(|q| q.id.get() == id) {
            q.value.set(value);
            return;
        }
        if let Some(q) = self.queues.get(used) {
            q.id.set(id);
            q.value.set(value);
            self.used.set(used + 1);
        }
    }

    pub fn clear(&self) {
        self.used.set(0);
    }

    /// The `(id, value)` of every queue in use, then clears (no allocation).
    pub fn drain(&self, mut f: impl FnMut(ParamID, ParamValue)) {
        for q in &self.queues[..self.used.get()] {
            f(q.id.get(), q.value.get());
        }
        self.clear();
    }

    fn queue_ptr(&self, i: usize) -> *mut IParamValueQueue {
        self.queues[i]
            .as_com_ref::<IParamValueQueue>()
            .map_or(std::ptr::null_mut(), |r| r.as_ptr())
    }
}

impl Class for ParamChanges {
    type Interfaces = (IParameterChanges,);
}

impl IParameterChangesTrait for ParamChanges {
    unsafe fn getParameterCount(&self) -> int32 {
        self.used.get() as int32
    }

    unsafe fn getParameterData(&self, index: int32) -> *mut IParamValueQueue {
        if index < 0 || index as usize >= self.used.get() {
            return std::ptr::null_mut();
        }
        self.queue_ptr(index as usize)
    }

    unsafe fn addParameterData(
        &self,
        id: *const ParamID,
        index: *mut int32,
    ) -> *mut IParamValueQueue {
        if !self.output || id.is_null() {
            return std::ptr::null_mut();
        }
        let used = self.used.get();
        let i = match self.queues[..used].iter().position(|q| q.id.get() == *id) {
            Some(i) => i,
            None if used < self.queues.len() => {
                self.queues[used].id.set(*id);
                self.used.set(used + 1);
                used
            }
            None => return std::ptr::null_mut(),
        };
        if !index.is_null() {
            *index = i as int32;
        }
        self.queue_ptr(i)
    }
}
