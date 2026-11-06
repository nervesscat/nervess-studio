//! Real-time safety of studio-io's audio-thread parts: the input callback ([`InputTap`]) and the
//! engine's live hook ([`LiveAudio`]: metronome and input monitoring) must not allocate or free.
//! A counting global allocator (this test binary only) counts what a thread allocates while armed;
//! the count is per thread, so tests running alongside do not show up in each other's counts.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use studio_core::{ClickOutput, ClickSound, Metronome};
use studio_engine::{BlockInfo, LiveHook};
use studio_io::audio::{input, InputChannels, InputMonitor};
use studio_io::hook::live_audio;
use studio_io::metronome::ClickControl;

struct Counting;

thread_local! {
    static ARMED: Cell<bool> = const { Cell::new(false) };
    static ALLOCS: Cell<usize> = const { Cell::new(0) };
}

fn note() {
    if ARMED.try_with(|a| a.get()).unwrap_or(false) {
        let _ = ALLOCS.try_with(|n| n.set(n.get() + 1));
    }
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        note();
        System.alloc(l)
    }
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        note();
        System.alloc_zeroed(l)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        note();
        System.dealloc(p, l)
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        note();
        System.realloc(p, l, n)
    }
}

#[global_allocator]
static GLOBAL: Counting = Counting;

/// Allocations `f` made on this thread.
fn allocations(f: impl FnOnce()) -> usize {
    let before = ALLOCS.with(Cell::get);
    ARMED.with(|a| a.set(true));
    f();
    ARMED.with(|a| a.set(false));
    ALLOCS.with(Cell::get) - before
}

#[test]
fn the_counter_counts() {
    assert!(allocations(|| drop(std::hint::black_box(vec![1u8; 16]))) >= 1);
}

#[test]
fn the_input_callback_and_the_live_hook_do_not_allocate() {
    const RATE: f32 = 48_000.0;
    const FRAMES: usize = 256;
    let click = ClickControl::default();
    let (mut hook, mut ctl) = live_audio(RATE, click.clone());
    let stereo = InputChannels {
        first: 0,
        stereo: true,
    };
    let (mut tap, _input, ring) = input(48_000, stereo);
    ctl.set_monitor(Some(InputMonitor::new(ring)));
    ctl.set_monitor_gain(1.0);
    let captured: Vec<f32> = (0..FRAMES * 2).map(|i| (i as f32 * 0.01).sin()).collect();
    let mut bufs = vec![vec![0f32; FRAMES]; 4];
    let mut run = |hook: &mut dyn LiveHook, tap: &mut studio_io::audio::InputTap, blocks: usize| {
        let mut position = -4.0;
        allocations(|| {
            for b in 0..blocks {
                // Odd sizes too: devices do not always ask for a whole block.
                let frames = if b % 5 == 2 { FRAMES - 37 } else { FRAMES };
                tap.process(&captured[..frames * 2], 2);
                let info = BlockInfo {
                    sample_rate: RATE,
                    frames,
                    playing: true,
                    counting_in: position < 0.0,
                    position_beats: position,
                    beats_per_frame: 2.0 / RATE as f64,
                    tempo_bpm: 120.0,
                    beats_per_bar: 4.0,
                };
                let [l, r, cl, cr] = &mut bufs[..] else {
                    unreachable!()
                };
                hook.process(
                    &info,
                    &mut l[..frames],
                    &mut r[..frames],
                    &mut cl[..frames],
                    &mut cr[..frames],
                );
                position += info.beats_per_frame * frames as f64;
            }
        })
    };
    // Click on the master through a count-in and into the song, every sound, then on a cue pair.
    let mut total = 0;
    for (sound, output) in [
        (ClickSound::Click, ClickOutput::Master),
        (ClickSound::Beep, ClickOutput::Master),
        (ClickSound::Wood, ClickOutput::Cue { first: 2 }),
    ] {
        click.set(&Metronome {
            enabled: true,
            sound,
            output,
            ..Metronome::default()
        });
        // Four seconds: two bars of count-in and clicks, the monitor ring drained throughout.
        let first = run(&mut hook, &mut tap, 1);
        let rest = run(&mut hook, &mut tap, (4.0 * RATE) as usize / FRAMES);
        eprintln!("{sound:?}: first {first} rest {rest}");
        total += first + rest;
    }
    assert_eq!(total, 0, "the audio thread allocated {total} times");
    // Swapping the monitor out on the control side: the hook hands the old one back without
    // freeing it.
    ctl.set_monitor(None);
    let n = run(&mut hook, &mut tap, 4);
    assert_eq!(n, 0, "swapping the monitor allocated {n} times");
}

#[test]
fn the_midi_monitor_records_without_allocating() {
    let mut monitor = studio_io::MidiMonitor::new();
    let port = monitor.port_index("Keys");
    let sysex = [0xf0u8; 64];
    let n = allocations(|| {
        for k in 0..1000u32 {
            monitor.record(port, &[0x90, (k % 128) as u8, 100]);
            monitor.record(port, &[0xf8]);
            monitor.record(port, &sysex);
        }
    });
    assert_eq!(n, 0, "recording a MIDI message allocated {n} times");
    assert_eq!(monitor.since(0).next, 3000);
}
