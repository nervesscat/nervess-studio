//! The audio thread's error queue is real-time safe: queueing an event (and a full ring's drop)
//! neither allocates nor makes a system call.

use studio_bench::rt::{guarded, CountingAlloc};
use studio_errors::AudioKind;

#[global_allocator]
static A: CountingAlloc = CountingAlloc;

#[test]
fn queueing_an_event_does_not_allocate_or_block() {
    // The ring is made off the audio thread, as the engine does.
    let tx = studio_errors::audio::channel(64);
    let (_tx, report) = guarded(tx, |tx| {
        for i in 0..50 {
            tx.send(AudioKind::NonFinite, 0, i);
        }
    });
    assert!(report.is_clean(), "{report}");
}

#[test]
fn a_full_ring_drops_without_allocating() {
    let tx = studio_errors::audio::channel(2);
    let (_tx, report) = guarded(tx, |tx| {
        for _ in 0..10 {
            tx.send(AudioKind::PluginHang, 1, 1);
        }
    });
    assert!(report.is_clean(), "{report}");
}
