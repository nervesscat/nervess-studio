//! Disk streaming for long samples: only the first [`HEAD`] frames of a long WAV stay in
//! memory; the rest is read from disk, ahead of playback, by a background thread into a
//! lock-free ring per voice.
//!
//! The audio thread never does I/O, allocates or locks: starting a voice claims a free
//! [`Slot`] (atomics only) and asks the worker to stream the sample from frame [`HEAD`] on;
//! the voice plays its first frames from the head, by when the ring has filled. Loops that
//! reach past the head are unrolled by the worker (it seeks back to the loop start, and
//! crossfades the loop end into the frames before the loop start), so a voice reads its
//! ring strictly in order. If the disk falls behind, the voice holds its position (and the
//! slot counts an underrun) rather than playing out of order.

use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::sampler::SampleBuf;

/// Frames of each streamed sample kept in memory (about 0.7 s at 48 kHz).
pub const HEAD: usize = 32_768;
/// Frames each voice's ring holds.
const RING: usize = 16_384;
/// Voices that can stream at once.
pub const SLOTS: usize = 64;
/// Frames the worker reads at a time.
const CHUNK: usize = 1_024;

const FREE: u8 = 0;
const REQUESTED: u8 = 1;
const STREAMING: u8 = 2;
const STOP: u8 = 3;

/// A long sample on disk.
#[derive(Debug, Clone)]
pub struct Source {
    pub path: PathBuf,
    pub frames: usize,
    pub channels: usize,
    pub rate: f32,
    pub root: Option<u8>,
    pub file_loop: Option<(usize, usize)>,
}

/// What a voice asks the worker to stream.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Request {
    pub source: usize,
    /// Exclusive end of playback (frames).
    pub end: usize,
    /// `[start, end)` loop and its crossfade in frames, if the stream loops.
    pub lp: Option<(usize, usize)>,
    pub xfade: usize,
}

#[derive(Default)]
struct SlotShared {
    state: AtomicU8,
    source: AtomicUsize,
    end: AtomicUsize,
    loop_start: AtomicUsize,
    loop_end: AtomicUsize,
    xfade: AtomicUsize,
    /// Cleared to leave a loop (a sustain loop after the key is let go).
    looping: AtomicBool,
    /// The worker has written the last frame.
    eos: AtomicBool,
    underruns: AtomicU32,
}

struct Shared {
    alive: AtomicBool,
    slots: Vec<SlotShared>,
    sources: Mutex<Vec<Source>>,
    /// Frames the worker has read from disk, for tests and stats.
    read: AtomicU64,
}

/// The audio side of one slot: its ring's reading end.
pub struct Slot {
    rx: rtrb::Consumer<f32>,
}

/// One instrument's streams: the slots, their rings and the worker thread.
pub struct Streamer {
    shared: Arc<Shared>,
    slots: Vec<Slot>,
}

impl Drop for Streamer {
    fn drop(&mut self) {
        self.shared.alive.store(false, Ordering::Release);
    }
}

impl Streamer {
    /// Starts the worker thread. Call off the audio thread.
    pub fn new() -> Self {
        let mut rxs = Vec::with_capacity(SLOTS);
        let mut txs = Vec::with_capacity(SLOTS);
        for _ in 0..SLOTS {
            let (tx, rx) = rtrb::RingBuffer::new(RING * 2);
            txs.push(tx);
            rxs.push(Slot { rx });
        }
        let shared = Arc::new(Shared {
            alive: AtomicBool::new(true),
            slots: (0..SLOTS).map(|_| SlotShared::default()).collect(),
            sources: Mutex::new(Vec::new()),
            read: AtomicU64::new(0),
        });
        let s = Arc::clone(&shared);
        std::thread::Builder::new()
            .name("sample-stream".into())
            .spawn(move || worker(s, txs))
            .expect("spawn the sample streaming thread");
        Self { shared, slots: rxs }
    }

    /// Adds a source; returns its id. Off the audio thread.
    pub fn add(&self, source: Source) -> usize {
        let mut s = self.shared.sources.lock().unwrap();
        s.push(source);
        s.len() - 1
    }

    /// Claims a free slot and asks for a stream. Real-time safe. `None` when every slot is
    /// busy.
    pub fn start(&mut self, req: Request) -> Option<usize> {
        let i = (0..SLOTS).find(|&i| self.shared.slots[i].state.load(Ordering::Acquire) == FREE)?;
        // Anything left from the last stream on this slot.
        let left = self.slots[i].rx.slots();
        if let Ok(c) = self.slots[i].rx.read_chunk(left) {
            c.commit_all();
        }
        let sh = &self.shared.slots[i];
        sh.source.store(req.source, Ordering::Relaxed);
        sh.end.store(req.end, Ordering::Relaxed);
        let (ls, le) = req.lp.unwrap_or((0, 0));
        sh.loop_start.store(ls, Ordering::Relaxed);
        sh.loop_end.store(le, Ordering::Relaxed);
        sh.xfade.store(req.xfade, Ordering::Relaxed);
        sh.looping.store(req.lp.is_some(), Ordering::Relaxed);
        sh.eos.store(false, Ordering::Relaxed);
        sh.state.store(REQUESTED, Ordering::Release);
        Some(i)
    }

    /// Lets the slot go. Real-time safe.
    pub fn stop(&mut self, slot: usize) {
        let sh = &self.shared.slots[slot];
        let _ = sh
            .state
            .compare_exchange(REQUESTED, STOP, Ordering::AcqRel, Ordering::Relaxed);
        let _ = sh
            .state
            .compare_exchange(STREAMING, STOP, Ordering::AcqRel, Ordering::Relaxed);
    }

    /// Leaves the loop: the stream plays on to the end after the current pass.
    pub fn release_loop(&self, slot: usize) {
        self.shared.slots[slot]
            .looping
            .store(false, Ordering::Release);
    }

    /// Pops one stereo frame. `None` if the disk has not caught up (or the stream ended).
    #[inline]
    pub fn pop(&mut self, slot: usize) -> Option<(f32, f32)> {
        let rx = &mut self.slots[slot].rx;
        if rx.slots() < 2 {
            if !self.shared.slots[slot].eos.load(Ordering::Acquire) {
                self.shared.slots[slot]
                    .underruns
                    .fetch_add(1, Ordering::Relaxed);
            }
            return None;
        }
        let l = rx.pop().ok()?;
        let r = rx.pop().ok()?;
        Some((l, r))
    }

    /// The stream has ended and its ring is empty.
    pub fn finished(&self, slot: usize) -> bool {
        self.shared.slots[slot].eos.load(Ordering::Acquire) && self.slots[slot].rx.slots() < 2
    }

    /// Frames read from disk so far, by every slot.
    pub fn frames_read(&self) -> u64 {
        self.shared.read.load(Ordering::Relaxed)
    }

    pub fn underruns(&self) -> u32 {
        self.shared
            .slots
            .iter()
            .map(|s| s.underruns.load(Ordering::Relaxed))
            .sum()
    }
}

impl Default for Streamer {
    fn default() -> Self {
        Self::new()
    }
}

/// An open WAV file, read by frame.
struct Reader {
    file: BufReader<File>,
    data_at: u64,
    frames: usize,
    channels: usize,
    bytes: usize,
    float: bool,
    /// The frame the file position is at.
    at: usize,
}

impl Reader {
    fn open(path: &Path) -> Result<Self, String> {
        let mut f = File::open(path).map_err(|e| e.to_string())?;
        let h = scan(&mut f)?;
        let mut file = BufReader::with_capacity(64 * 1024, f);
        file.seek(SeekFrom::Start(h.data_at))
            .map_err(|e| e.to_string())?;
        Ok(Self {
            file,
            data_at: h.data_at,
            frames: h.frames,
            channels: h.channels,
            bytes: h.bits.div_ceil(8) as usize,
            float: h.float,
            at: 0,
        })
    }

    /// Reads up to `out.len() / 2` stereo frames from `frame` on (mono is doubled).
    fn read(&mut self, frame: usize, out: &mut [f32], raw: &mut Vec<u8>) -> usize {
        let n = (out.len() / 2).min(self.frames.saturating_sub(frame));
        if n == 0 {
            return 0;
        }
        let fb = self.bytes * self.channels;
        if frame != self.at {
            let pos = self.data_at + (frame * fb) as u64;
            if self.file.seek(SeekFrom::Start(pos)).is_err() {
                return 0;
            }
        }
        raw.resize(n * fb, 0);
        if self.file.read_exact(raw).is_err() {
            self.at = usize::MAX;
            return 0;
        }
        self.at = frame + n;
        let ch = self.channels;
        for i in 0..n {
            let base = i * fb;
            let l = self.decode(&raw[base..base + self.bytes]);
            let r = if ch > 1 {
                self.decode(&raw[base + self.bytes..base + 2 * self.bytes])
            } else {
                l
            };
            out[2 * i] = l;
            out[2 * i + 1] = r;
        }
        n
    }

    fn decode(&self, b: &[u8]) -> f32 {
        match (self.float, self.bytes) {
            (true, 4) => f32::from_le_bytes([b[0], b[1], b[2], b[3]]),
            (_, 1) => (b[0] as f32 - 128.0) / 128.0,
            (_, 2) => i16::from_le_bytes([b[0], b[1]]) as f32 / 32_768.0,
            (_, 3) => ((i32::from_le_bytes([0, b[0], b[1], b[2]])) >> 8) as f32 / 8_388_608.0,
            (_, 4) => i32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f32 / 2_147_483_648.0,
            _ => 0.0,
        }
    }
}

struct Header {
    data_at: u64,
    frames: usize,
    channels: usize,
    bits: u16,
    float: bool,
    rate: u32,
    root: Option<u8>,
    file_loop: Option<(usize, usize)>,
}

/// Walks a WAV file's chunks without reading the audio.
fn scan(f: &mut File) -> Result<Header, String> {
    let mut b = [0u8; 12];
    f.read_exact(&mut b).map_err(|e| e.to_string())?;
    if &b[0..4] != b"RIFF" || &b[8..12] != b"WAVE" {
        return Err("not a WAV file".into());
    }
    let mut h = Header {
        data_at: 0,
        frames: 0,
        channels: 0,
        bits: 0,
        float: false,
        rate: 0,
        root: None,
        file_loop: None,
    };
    let mut data_len = 0u64;
    let mut pos = 12u64;
    let mut c = [0u8; 8];
    while f.read_exact(&mut c).is_ok() {
        let size = u32::from_le_bytes([c[4], c[5], c[6], c[7]]) as u64;
        let body = pos + 8;
        match &c[0..4] {
            b"fmt " => {
                let mut fmt = vec![0u8; size.min(64) as usize];
                f.read_exact(&mut fmt).map_err(|e| e.to_string())?;
                let tag = u16::from_le_bytes([fmt[0], fmt[1]]);
                h.channels = u16::from_le_bytes([fmt[2], fmt[3]]) as usize;
                h.rate = u32::from_le_bytes([fmt[4], fmt[5], fmt[6], fmt[7]]);
                h.bits = u16::from_le_bytes([fmt[14], fmt[15]]);
                let sub = if tag == 0xfffe && fmt.len() >= 26 {
                    u16::from_le_bytes([fmt[24], fmt[25]])
                } else {
                    tag
                };
                h.float = sub == 3;
            }
            b"data" => {
                h.data_at = body;
                data_len = size;
            }
            b"smpl" if size >= 36 => {
                let mut s = vec![0u8; size.min(36 + 24) as usize];
                f.read_exact(&mut s).map_err(|e| e.to_string())?;
                let u = |i: usize| u32::from_le_bytes([s[i], s[i + 1], s[i + 2], s[i + 3]]);
                let unity = u(12);
                h.root = (unity <= 127).then_some(unity as u8);
                if u(28) > 0 && s.len() >= 60 {
                    h.file_loop = Some((u(44) as usize, u(48) as usize + 1));
                }
            }
            _ => {}
        }
        pos = body + size + (size & 1);
        f.seek(SeekFrom::Start(pos)).map_err(|e| e.to_string())?;
    }
    let fb = h.bits.div_ceil(8) as u64 * h.channels as u64;
    if h.data_at == 0 || fb == 0 || h.rate == 0 {
        return Err("no audio".into());
    }
    h.frames = (data_len / fb) as usize;
    h.file_loop = h.file_loop.filter(|&(s, e)| s < e && e <= h.frames);
    Ok(h)
}

/// The length of a WAV file in frames and its rate, read from its header.
pub fn wav_length(path: &Path) -> Result<(usize, f32), String> {
    let mut f = File::open(path).map_err(|e| e.to_string())?;
    let h = scan(&mut f)?;
    Ok((h.frames, h.rate as f32))
}

/// Opens a long WAV for streaming: its [`Source`] and its first [`HEAD`] frames in memory.
pub fn open(path: &Path) -> Result<(Source, Arc<SampleBuf>), String> {
    let mut f = File::open(path).map_err(|e| e.to_string())?;
    let h = scan(&mut f)?;
    let mut r = Reader::open(path)?;
    let n = HEAD.min(h.frames);
    let mut inter = vec![0.0f32; n * 2];
    let mut raw = Vec::new();
    let got = r.read(0, &mut inter, &mut raw);
    if got < n {
        return Err("could not read the start".into());
    }
    let stereo = h.channels > 1;
    let left: Vec<f32> = inter.iter().step_by(2).copied().collect();
    let right: Vec<f32> = if stereo {
        inter.iter().skip(1).step_by(2).copied().collect()
    } else {
        Vec::new()
    };
    let src = Source {
        path: path.to_path_buf(),
        frames: h.frames,
        channels: h.channels,
        rate: h.rate as f32,
        root: h.root,
        file_loop: h.file_loop,
    };
    let head = SampleBuf {
        left,
        right,
        rate: h.rate as f32,
        file_loop: h.file_loop,
        file_root: h.root,
    };
    Ok((src, Arc::new(head)))
}

/// What the worker keeps per slot.
#[derive(Default)]
struct Cursor {
    /// The next source frame to read.
    next: usize,
    source: usize,
}

fn worker(shared: Arc<Shared>, mut txs: Vec<rtrb::Producer<f32>>) {
    let mut readers: Vec<Option<Reader>> = Vec::new();
    let mut cursors: Vec<Cursor> = (0..SLOTS).map(|_| Cursor::default()).collect();
    let mut buf = vec![0.0f32; CHUNK * 2];
    let mut back = vec![0.0f32; CHUNK * 2];
    let mut raw = Vec::new();
    while shared.alive.load(Ordering::Acquire) {
        let mut busy = false;
        for (i, sh) in shared.slots.iter().enumerate() {
            match sh.state.load(Ordering::Acquire) {
                REQUESTED => {
                    cursors[i] = Cursor {
                        next: HEAD,
                        source: sh.source.load(Ordering::Relaxed),
                    };
                    sh.state
                        .compare_exchange(REQUESTED, STREAMING, Ordering::AcqRel, Ordering::Relaxed)
                        .ok();
                    busy = true;
                }
                STOP => {
                    sh.state.store(FREE, Ordering::Release);
                }
                STREAMING if !sh.eos.load(Ordering::Relaxed) => {
                    let tx = &mut txs[i];
                    let room = tx.slots() / 2;
                    if room < CHUNK {
                        continue;
                    }
                    let cur = &mut cursors[i];
                    let id = cur.source;
                    if readers.len() <= id {
                        readers.resize_with(id + 1, || None);
                    }
                    if readers[id].is_none() {
                        let path = shared
                            .sources
                            .lock()
                            .unwrap()
                            .get(id)
                            .map(|s| s.path.clone());
                        readers[id] = path.and_then(|p| Reader::open(&p).ok());
                    }
                    let Some(rd) = readers[id].as_mut() else {
                        sh.eos.store(true, Ordering::Release);
                        continue;
                    };
                    let end = sh.end.load(Ordering::Relaxed).min(rd.frames);
                    let looping = sh.looping.load(Ordering::Acquire);
                    let (ls, le) = (
                        sh.loop_start.load(Ordering::Relaxed),
                        sh.loop_end.load(Ordering::Relaxed).min(rd.frames),
                    );
                    let xf = sh.xfade.load(Ordering::Relaxed).min(ls);
                    let looping = looping && le > ls + 1;
                    if looping && cur.next >= le {
                        cur.next = ls + (cur.next - le) % (le - ls);
                    }
                    let stop = if looping { le } else { end };
                    if cur.next >= stop {
                        sh.eos.store(true, Ordering::Release);
                        continue;
                    }
                    let n = CHUNK.min(stop - cur.next);
                    let got = rd.read(cur.next, &mut buf[..n * 2], &mut raw);
                    if got == 0 {
                        sh.eos.store(true, Ordering::Release);
                        continue;
                    }
                    // Crossfade the loop's end into the frames before its start.
                    if looping && xf > 0 && cur.next + got > le - xf {
                        let from = (le - xf).max(cur.next);
                        let k = cur.next + got - from;
                        let b = rd.read(from - (le - ls), &mut back[..k * 2], &mut raw);
                        for j in 0..b {
                            let f = from + j;
                            let t = (f - (le - xf)) as f32 / xf as f32;
                            let o = (f - cur.next) * 2;
                            buf[o] = buf[o] * (1.0 - t) + back[2 * j] * t;
                            buf[o + 1] = buf[o + 1] * (1.0 - t) + back[2 * j + 1] * t;
                        }
                    }
                    if let Ok(mut c) = tx.write_chunk_uninit(got * 2) {
                        let (a, b) = c.as_mut_slices();
                        let (x, y) = buf[..got * 2].split_at(a.len());
                        for (d, s) in a.iter_mut().zip(x) {
                            d.write(*s);
                        }
                        for (d, s) in b.iter_mut().zip(y) {
                            d.write(*s);
                        }
                        // SAFETY: every slot of the chunk was written above.
                        unsafe { c.commit_all() };
                    }
                    cur.next += got;
                    shared.read.fetch_add(got as u64, Ordering::Relaxed);
                    busy = true;
                }
                _ => {}
            }
        }
        if !busy {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Writes a mono 16-bit WAV of `frames` frames of a ramp-free sine at `hz`.
    pub(crate) fn write_sine(path: &Path, frames: usize, hz: f32, rate: u32) {
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: rate,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut w = hound::WavWriter::create(path, spec).unwrap();
        for i in 0..frames {
            let x = (i as f32 * hz / rate as f32 * std::f32::consts::TAU).sin();
            w.write_sample((x * 16_000.0) as i16).unwrap();
        }
        w.finalize().unwrap();
    }

    fn wait_for(mut f: impl FnMut() -> bool) {
        for _ in 0..2_000 {
            if f() {
                return;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        panic!("timed out");
    }

    #[test]
    fn streams_the_rest_of_a_file_in_order() {
        let p = std::env::temp_dir().join(format!("stream-{}.wav", std::process::id()));
        let frames = HEAD + 50_000;
        write_sine(&p, frames, 100.0, 48_000);
        let (src, head) = open(&p).unwrap();
        assert_eq!(head.len(), HEAD);
        assert_eq!(src.frames, frames);
        let mut s = Streamer::new();
        let id = s.add(src);
        let slot = s
            .start(Request {
                source: id,
                end: frames,
                lp: None,
                xfade: 0,
            })
            .unwrap();
        let mut got = Vec::new();
        let mut tries = 0;
        while got.len() < 50_000 && tries < 200_000 {
            match s.pop(slot) {
                Some((l, r)) => {
                    assert_eq!(l, r);
                    got.push(l);
                }
                None => {
                    if s.finished(slot) {
                        break;
                    }
                    tries += 1;
                    std::thread::sleep(Duration::from_micros(50));
                }
            }
        }
        assert_eq!(got.len(), 50_000);
        for (j, x) in got.iter().enumerate().step_by(997) {
            let i = HEAD + j;
            let want = ((i as f32 * 100.0 / 48_000.0 * std::f32::consts::TAU).sin() * 16_000.0)
                as i16 as f32
                / 32_768.0;
            assert!((x - want).abs() < 1e-4, "frame {i}: {x} vs {want}");
        }
        wait_for(|| s.finished(slot));
        s.stop(slot);
        wait_for(|| s.shared.slots[slot].state.load(Ordering::Acquire) == FREE);
        std::fs::remove_file(p).ok();
    }

    #[test]
    fn unrolls_loops_past_the_head() {
        let p = std::env::temp_dir().join(format!("stream-loop-{}.wav", std::process::id()));
        let frames = HEAD + 10_000;
        write_sine(&p, frames, 50.0, 48_000);
        let (src, _) = open(&p).unwrap();
        let mut s = Streamer::new();
        let id = s.add(src);
        let (ls, le) = (HEAD - 1_000, HEAD + 2_000);
        let slot = s
            .start(Request {
                source: id,
                end: frames,
                lp: Some((ls, le)),
                xfade: 0,
            })
            .unwrap();
        // HEAD..le, then the loop again and again: more frames than the file has after HEAD.
        let mut n = 0;
        let mut tries = 0;
        while n < 20_000 && tries < 200_000 {
            if s.pop(slot).is_some() {
                n += 1;
            } else {
                tries += 1;
                std::thread::sleep(Duration::from_micros(50));
            }
        }
        assert_eq!(n, 20_000);
        assert!(!s.finished(slot));
        s.release_loop(slot);
        // Plays out to the end, then finishes.
        let mut tries = 0;
        while !s.finished(slot) && tries < 400_000 {
            if s.pop(slot).is_none() {
                tries += 1;
                std::thread::sleep(Duration::from_micros(20));
            }
        }
        assert!(s.finished(slot));
        std::fs::remove_file(p).ok();
    }

    #[test]
    fn reads_wav_headers() {
        let p = std::env::temp_dir().join(format!("stream-len-{}.wav", std::process::id()));
        write_sine(&p, 12_345, 440.0, 44_100);
        assert_eq!(wav_length(&p).unwrap(), (12_345, 44_100.0));
        std::fs::remove_file(p).ok();
    }
}
