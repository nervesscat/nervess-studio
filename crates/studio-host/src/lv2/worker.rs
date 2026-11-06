//! The LV2 worker (`worker:schedule`): a plugin's `schedule_work` from `run` puts a request in
//! a ring the control side drains on its idle, calling the plugin's `work` there; responses come
//! back through a second ring and are handed to `work_response` on the audio thread after the
//! next `run`, followed by `end_run`. Both rings are fixed-size single-producer /
//! single-consumer byte queues: the audio thread never allocates or locks.
//!
//! Outside `run` (while instantiating or restoring state, on the main thread) scheduled work
//! runs at once, as the spec allows; its responses still go through the ring.

use super::ffi::{
    LV2_Handle, LV2_Worker_Interface, LV2_Worker_Schedule, LV2_Worker_Status,
    LV2_WORKER_ERR_NO_SPACE, LV2_WORKER_ERR_UNKNOWN, LV2_WORKER_SUCCESS,
};
use std::cell::UnsafeCell;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicUsize, Ordering};

/// Bytes per ring.
const RING: usize = 1 << 16;
/// Most bytes in one message.
const MAX_MESSAGE: usize = 1 << 14;

/// A single-producer, single-consumer queue of length-prefixed messages.
pub(crate) struct Ring {
    buf: UnsafeCell<Box<[u8]>>,
    /// Total bytes written / read (wrapping positions).
    write: AtomicUsize,
    read: AtomicUsize,
}

// SAFETY: one producer and one consumer, synchronised through the two positions.
unsafe impl Sync for Ring {}
unsafe impl Send for Ring {}

impl Ring {
    pub fn new() -> Ring {
        Ring {
            buf: UnsafeCell::new(vec![0u8; RING].into_boxed_slice()),
            write: AtomicUsize::new(0),
            read: AtomicUsize::new(0),
        }
    }

    fn copy_in(&self, at: usize, data: &[u8]) {
        // SAFETY: only the producer writes, into space the consumer has released.
        let buf = unsafe { &mut *self.buf.get() };
        for (i, b) in data.iter().enumerate() {
            buf[(at + i) % RING] = *b;
        }
    }

    fn copy_out(&self, at: usize, out: &mut [u8]) {
        // SAFETY: only the consumer reads, from space the producer has published.
        let buf = unsafe { &*self.buf.get() };
        for (i, b) in out.iter_mut().enumerate() {
            *b = buf[(at + i) % RING];
        }
    }

    /// Producer: queues a message, or returns false when it does not fit.
    pub fn push(&self, data: &[u8]) -> bool {
        let w = self.write.load(Ordering::Relaxed);
        let r = self.read.load(Ordering::Acquire);
        let need = 4 + data.len();
        if data.len() > MAX_MESSAGE || RING - (w - r) < need {
            return false;
        }
        self.copy_in(w, &(data.len() as u32).to_le_bytes());
        self.copy_in(w + 4, data);
        self.write.store(w + need, Ordering::Release);
        true
    }

    /// Consumer: takes the next message into `out` (at least [`MAX_MESSAGE`] bytes), returning
    /// its length.
    pub fn pop(&self, out: &mut [u8]) -> Option<usize> {
        let r = self.read.load(Ordering::Relaxed);
        let w = self.write.load(Ordering::Acquire);
        if w == r {
            return None;
        }
        let mut len = [0u8; 4];
        self.copy_out(r, &mut len);
        let len = u32::from_le_bytes(len) as usize;
        self.copy_out(r + 4, &mut out[..len]);
        self.read.store(r + 4 + len, Ordering::Release);
        Some(len)
    }
}

/// One instance's worker. Boxed: the plugin holds a pointer to `schedule`.
pub(crate) struct Worker {
    pub schedule: LV2_Worker_Schedule,
    iface: AtomicPtr<LV2_Worker_Interface>,
    handle: AtomicPtr<c_void>,
    requests: Ring,
    responses: Ring,
    /// The plugin is inside `run`: work is queued, not run at once.
    pub running: AtomicBool,
    /// Scratch for one message on the audio side.
    audio_buf: UnsafeCell<Box<[u8]>>,
}

// SAFETY: the rings are SPSC (audio thread ↔ control side); `audio_buf` is used only on the
// audio side (or the main thread while the audio side is not running the plugin).
unsafe impl Send for Worker {}
unsafe impl Sync for Worker {}

impl Worker {
    pub fn new() -> Box<Worker> {
        let mut w = Box::new(Worker {
            schedule: LV2_Worker_Schedule {
                handle: std::ptr::null_mut(),
                schedule_work: Some(schedule_work),
            },
            iface: AtomicPtr::new(std::ptr::null_mut()),
            handle: AtomicPtr::new(std::ptr::null_mut()),
            requests: Ring::new(),
            responses: Ring::new(),
            running: AtomicBool::new(false),
            audio_buf: UnsafeCell::new(vec![0u8; MAX_MESSAGE].into_boxed_slice()),
        });
        let me: *mut Worker = &mut *w;
        w.schedule.handle = me.cast();
        w
    }

    /// Connects the instance once it exists (its `worker:interface`, if any).
    pub fn attach(&self, handle: LV2_Handle, iface: *const LV2_Worker_Interface) {
        self.handle.store(handle, Ordering::Release);
        self.iface.store(iface.cast_mut(), Ordering::Release);
    }

    fn iface(&self) -> Option<&LV2_Worker_Interface> {
        // SAFETY: extension data is static in the plugin library.
        unsafe { self.iface.load(Ordering::Acquire).as_ref() }
    }

    /// Control side: runs the queued requests.
    pub fn work(&self) {
        let Some(work) = self.iface().and_then(|i| i.work) else {
            return;
        };
        let mut buf = vec![0u8; MAX_MESSAGE];
        let me = self as *const Worker as *mut c_void;
        while let Some(n) = self.requests.pop(&mut buf) {
            // SAFETY: the instance is alive while its worker is.
            unsafe {
                work(
                    self.handle.load(Ordering::Acquire),
                    respond,
                    me,
                    n as u32,
                    buf.as_ptr().cast(),
                )
            };
        }
    }

    /// Audio side, after `run`: hands responses to the plugin, then ends the run.
    pub fn deliver(&self) {
        let Some(iface) = self.iface() else {
            return;
        };
        let handle = self.handle.load(Ordering::Acquire);
        if let Some(response) = iface.work_response {
            // SAFETY: the audio side is the only user of `audio_buf`.
            let buf = unsafe { &mut *self.audio_buf.get() };
            while let Some(n) = self.responses.pop(buf) {
                unsafe { response(handle, n as u32, buf.as_ptr().cast()) };
            }
        }
        if let Some(end) = iface.end_run {
            unsafe { end(handle) };
        }
    }
}

/// `worker:schedule`, from the plugin.
unsafe extern "C" fn schedule_work(
    handle: *mut c_void,
    size: u32,
    data: *const c_void,
) -> LV2_Worker_Status {
    let Some(w) = (handle as *const Worker).as_ref() else {
        return LV2_WORKER_ERR_UNKNOWN;
    };
    let bytes: &[u8] = if size == 0 || data.is_null() {
        &[]
    } else {
        std::slice::from_raw_parts(data.cast(), size as usize)
    };
    if w.running.load(Ordering::Acquire) {
        return if w.requests.push(bytes) {
            LV2_WORKER_SUCCESS
        } else {
            LV2_WORKER_ERR_NO_SPACE
        };
    }
    // Not in `run` (main thread): do the work now; its responses reach the plugin after its
    // next `run`, from the audio side, which stays the rings' only consumer.
    let Some(work) = w.iface().and_then(|i| i.work) else {
        return LV2_WORKER_ERR_UNKNOWN;
    };
    work(
        w.handle.load(Ordering::Acquire),
        respond,
        handle,
        size,
        data,
    )
}

/// The respond function handed to `work`.
unsafe extern "C" fn respond(
    handle: *mut c_void,
    size: u32,
    data: *const c_void,
) -> LV2_Worker_Status {
    let Some(w) = (handle as *const Worker).as_ref() else {
        return LV2_WORKER_ERR_UNKNOWN;
    };
    let bytes: &[u8] = if size == 0 || data.is_null() {
        &[]
    } else {
        std::slice::from_raw_parts(data.cast(), size as usize)
    };
    if w.responses.push(bytes) {
        LV2_WORKER_SUCCESS
    } else {
        LV2_WORKER_ERR_NO_SPACE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ring_keeps_messages_in_order_across_the_wrap() {
        let r = Ring::new();
        let mut out = vec![0u8; MAX_MESSAGE];
        for round in 0..100u32 {
            let msg: Vec<u8> = (0..(1000 + round)).map(|i| (i + round) as u8).collect();
            assert!(r.push(&msg));
            assert!(r.push(b"x"));
            let n = r.pop(&mut out).unwrap();
            assert_eq!(&out[..n], &msg[..]);
            assert_eq!(r.pop(&mut out), Some(1));
            assert_eq!(r.pop(&mut out), None);
        }
        assert!(!r.push(&vec![0u8; MAX_MESSAGE + 1]), "too big");
        let mut pushed = 0;
        while r.push(&[0u8; 1000]) {
            pushed += 1;
        }
        assert_eq!(pushed, RING / 1004, "fills up, then refuses");
    }
}
