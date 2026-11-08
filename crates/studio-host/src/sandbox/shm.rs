//! The memory a sandboxed plugin and the studio share: one mapped file holding a [`Header`]
//! (block handshake, the plugin's latency, an event ring) followed by the audio buffers.
//!
//! Both processes map the same file; everything they both touch is an atomic or a plain `f32`
//! that only one side writes at a time (the handshake in [`Header::req`] / [`Header::done`]
//! says whose turn it is). The layout is `repr(C)` and versioned by [`MAGIC`] so a studio and a
//! host binary from different builds refuse each other instead of misreading.

use memmap2::MmapMut;
use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

/// "NVH" + layout version.
pub const MAGIC: u32 = 0x4e56_4801;
/// Frames the buffers hold; blocks longer than this are processed in pieces.
pub const MAX_FRAMES: usize = 2048;
/// Events (notes, parameter values, ...) the ring holds between two blocks.
pub const RING: usize = 1024;

/// Header flags for the block about to be processed.
pub const FLAG_SIDECHAIN: u32 = 1;

/// One event from the studio to the plugin, applied before the next block.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Event {
    pub kind: u32,
    /// Pitch, or parameter index in the device info.
    pub a: u32,
    pub value: f64,
}

pub mod ev {
    pub const NOTE_ON: u32 = 1;
    pub const NOTE_OFF: u32 = 2;
    pub const ALL_NOTES_OFF: u32 = 3;
    pub const PARAM: u32 = 4;
    pub const PITCH_BEND: u32 = 5;
    pub const MOD_WHEEL: u32 = 6;
    pub const TEMPO: u32 = 7;
    pub const POSITION: u32 = 8;
    pub const RESET: u32 = 9;
}

#[repr(C)]
struct Slot {
    kind: AtomicU32,
    a: AtomicU32,
    value: AtomicU64,
}

/// Single-producer single-consumer ring of [`Event`]s: the studio's audio thread pushes, the
/// plugin's processing thread pops. Lock-free and allocation-free on both sides.
#[repr(C)]
pub struct Ring {
    head: AtomicU32,
    tail: AtomicU32,
    slots: [Slot; RING],
}

impl Ring {
    /// Pushes an event; `false` (and the event is dropped) when the ring is full.
    pub fn push(&self, e: Event) -> bool {
        let head = self.head.load(Ordering::Relaxed);
        let tail = self.tail.load(Ordering::Acquire);
        if head.wrapping_sub(tail) as usize >= RING {
            return false;
        }
        let s = &self.slots[head as usize % RING];
        s.kind.store(e.kind, Ordering::Relaxed);
        s.a.store(e.a, Ordering::Relaxed);
        s.value.store(e.value.to_bits(), Ordering::Relaxed);
        self.head.store(head.wrapping_add(1), Ordering::Release);
        true
    }

    pub fn pop(&self) -> Option<Event> {
        let tail = self.tail.load(Ordering::Relaxed);
        let head = self.head.load(Ordering::Acquire);
        if head == tail {
            return None;
        }
        let s = &self.slots[tail as usize % RING];
        let e = Event {
            kind: s.kind.load(Ordering::Relaxed),
            a: s.a.load(Ordering::Relaxed),
            value: f64::from_bits(s.value.load(Ordering::Relaxed)),
        };
        self.tail.store(tail.wrapping_add(1), Ordering::Release);
        Some(e)
    }
}

#[repr(C)]
pub struct Header {
    pub magic: AtomicU32,
    pub max_frames: AtomicU32,
    /// Blocks the studio has asked for: it bumps this once the inputs and `frames` are in place.
    pub req: AtomicU32,
    /// The last block the plugin finished (equal to `req` when it is the studio's turn).
    pub done: AtomicU32,
    pub frames: AtomicU32,
    pub flags: AtomicU32,
    /// The plugin's latency in samples, after the last block.
    pub latency: AtomicU32,
    /// `f32` bits: the plugin's gain reduction in dB, after the last block.
    pub gain_reduction: AtomicU32,
    /// Set by the studio to make the processing thread exit.
    pub shutdown: AtomicU32,
    pub ring: Ring,
}

const HEADER: usize = std::mem::size_of::<Header>().div_ceil(64) * 64;
/// Buffers after the header: io left/right, key left/right.
const BUFFERS: usize = 4;

pub fn size() -> usize {
    HEADER + BUFFERS * MAX_FRAMES * std::mem::size_of::<f32>()
}

/// A mapping of the shared file. The studio [`create`](Shared::create)s it; the plugin host
/// [`open`](Shared::open)s it by path.
pub struct Shared {
    map: MmapMut,
    path: PathBuf,
    owner: bool,
}

// The mapping is only accessed through atomics and the raw buffer pointers below, whose use is
// coordinated by the handshake.
unsafe impl Send for Shared {}
unsafe impl Sync for Shared {}

impl Shared {
    /// Makes a new zeroed shared file (in `/dev/shm` where there is one) and maps it.
    pub fn create() -> std::io::Result<Shared> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let dir = if Path::new("/dev/shm").is_dir() {
            PathBuf::from("/dev/shm")
        } else {
            std::env::temp_dir()
        };
        let path = dir.join(format!(
            "nervess-plugin-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&path)?;
        file.set_len(size() as u64)?;
        let shared = Shared::map(&file, path, true)?;
        let h = shared.header();
        h.max_frames.store(MAX_FRAMES as u32, Ordering::Relaxed);
        h.magic.store(MAGIC, Ordering::Release);
        Ok(shared)
    }

    /// Maps a file the studio made, checking it was laid out by this build.
    pub fn open(path: &Path) -> std::io::Result<Shared> {
        let file = OpenOptions::new().read(true).write(true).open(path)?;
        if file.metadata()?.len() < size() as u64 {
            return Err(std::io::Error::other("shared memory is too small"));
        }
        let shared = Shared::map(&file, path.to_owned(), false)?;
        let h = shared.header();
        if h.magic.load(Ordering::Acquire) != MAGIC
            || h.max_frames.load(Ordering::Relaxed) as usize != MAX_FRAMES
        {
            return Err(std::io::Error::other(
                "shared memory is from another version of the studio",
            ));
        }
        Ok(shared)
    }

    fn map(file: &File, path: PathBuf, owner: bool) -> std::io::Result<Shared> {
        let map = unsafe { MmapMut::map_mut(file)? };
        Ok(Shared { map, path, owner })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Removes the file (the mappings stay valid where the platform allows it, as on unix).
    pub fn unlink(&self) {
        let _ = std::fs::remove_file(&self.path);
    }

    pub fn header(&self) -> &Header {
        // The mapping is page-aligned and at least `size()` long.
        unsafe { &*(self.map.as_ptr() as *const Header) }
    }

    /// Buffer `i` (0 io left, 1 io right, 2 key left, 3 key right) as a raw pointer to
    /// [`MAX_FRAMES`] samples. Whoever's turn the handshake says it is may read and write it.
    pub fn buffer(&self, i: usize) -> *mut f32 {
        assert!(i < BUFFERS);
        unsafe {
            (self.map.as_ptr() as *mut u8)
                .add(HEADER + i * MAX_FRAMES * std::mem::size_of::<f32>())
                .cast()
        }
    }

    /// Buffer `i`'s first `n` samples. Only for the side whose turn it is.
    #[allow(clippy::mut_from_ref)]
    pub unsafe fn slice(&self, i: usize, n: usize) -> &mut [f32] {
        std::slice::from_raw_parts_mut(self.buffer(i), n.min(MAX_FRAMES))
    }
}

impl Drop for Shared {
    fn drop(&mut self) {
        if self.owner {
            self.unlink();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ring_round_trips_and_fills_up() {
        let s = Shared::create().unwrap();
        let other = Shared::open(s.path()).unwrap();
        let r = &s.header().ring;
        let e = |i: u32| Event {
            kind: ev::PARAM,
            a: i,
            value: i as f64 * 0.5,
        };
        for i in 0..RING as u32 {
            assert!(r.push(e(i)));
        }
        assert!(!r.push(e(9999)), "a full ring drops");
        // The other mapping sees the same ring.
        for i in 0..RING as u32 {
            assert_eq!(other.header().ring.pop(), Some(e(i)));
        }
        assert_eq!(r.pop(), None);
        assert!(r.push(e(1)), "wraps around");
        assert_eq!(r.pop(), Some(e(1)));

        unsafe { s.slice(1, 4) }.copy_from_slice(&[1.0, 2.0, 3.0, 4.0]);
        assert_eq!(unsafe { other.slice(1, 4) }, &[1.0, 2.0, 3.0, 4.0]);
    }

    #[test]
    fn refuses_foreign_files() {
        let dir = std::env::temp_dir().join(format!("nervess-shm-test-{}", std::process::id()));
        std::fs::write(&dir, vec![0u8; size()]).unwrap();
        assert!(Shared::open(&dir).is_err());
        std::fs::remove_file(&dir).unwrap();
    }
}
