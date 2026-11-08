//! The audio-thread error queue. The audio thread never formats, allocates, locks or blocks:
//! it pushes a fixed-size [`Event`] into a wait-free single-producer ring ([`Sender::send`]),
//! and a drainer thread turns the events into records ([`drain`], run every
//! [`DRAIN_EVERY`] by [`spawn_drainer`]). When a ring is full the event is counted as dropped
//! and the drainer reports the count.

use crate::record::now_ms;
use crate::{action_link, report, Level, Record, Source};
use rtrb::{Consumer, Producer, RingBuffer};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::Mutex;
use std::time::Duration;

/// How often the drainer thread empties the rings.
pub const DRAIN_EVERY: Duration = Duration::from_millis(500);

/// What went wrong on the audio side.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    /// A block with a NaN or infinity in it was muted.
    NonFinite,
    /// A hosted plugin stopped finishing blocks and was marked crashed (label: the plugin host).
    PluginHang,
}

/// One event, copied through the ring. Plain data: no heap.
#[derive(Debug, Clone, Copy)]
pub struct Event {
    pub kind: Kind,
    /// An index from [`label`], or 0 for none.
    pub label: u32,
    pub count: u64,
    /// When it happened (unix ms), and the action-log seq at that moment (0 = none).
    pub at_ms: u64,
    pub action_seq: u64,
    pub action_paused: bool,
}

/// The audio side's end of one ring. Owned by the thread that renders.
pub struct Sender {
    tx: Producer<Event>,
}

/// Events the rings could not take, since the drainer last reported.
static DROPPED: AtomicU64 = AtomicU64::new(0);
/// The rings the drainer empties (one per [`channel`]); dropped when their sender is gone.
static RINGS: Mutex<Vec<Consumer<Event>>> = Mutex::new(Vec::new());
/// Names for [`Event::label`]s; index = label - 1.
static LABELS: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// A new ring of `capacity` events, registered with the drainer. Call off the audio thread.
pub fn channel(capacity: usize) -> Sender {
    let (tx, rx) = RingBuffer::new(capacity.max(1));
    RINGS.lock().unwrap_or_else(|e| e.into_inner()).push(rx);
    Sender { tx }
}

/// Names something (a plugin host, a device) for events to refer to. Returns its label, which
/// is never 0. Call off the audio thread.
pub fn label(name: &str) -> u32 {
    let mut labels = LABELS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(i) = labels.iter().position(|l| l == name) {
        return i as u32 + 1;
    }
    labels.push(name.to_string());
    labels.len() as u32
}

fn label_name(id: u32) -> Option<String> {
    let labels = LABELS.lock().unwrap_or_else(|e| e.into_inner());
    labels.get((id as usize).checked_sub(1)?).cloned()
}

impl Sender {
    /// Queues an event, stamped with the time and the action-log link as they are now. Never
    /// blocks: a full ring drops the event and counts it.
    pub fn send(&mut self, kind: Kind, label: u32, count: u64) {
        let (seq, paused) = action_link();
        let event = Event {
            kind,
            label,
            count,
            at_ms: now_ms(),
            action_seq: seq.unwrap_or(0),
            action_paused: paused,
        };
        if self.tx.push(event).is_err() {
            DROPPED.fetch_add(1, Relaxed);
        }
    }
}

/// Empties every ring into records, one per (kind, label) with the counts summed, and reports
/// the dropped count. Returns how many records were reported. Runs off the audio thread.
pub fn drain() -> usize {
    let mut rings = RINGS.lock().unwrap_or_else(|e| e.into_inner());
    let mut groups: BTreeMap<(Kind, u32), (u64, Event)> = BTreeMap::new();
    for ring in rings.iter_mut() {
        while let Ok(ev) = ring.pop() {
            let g = groups.entry((ev.kind, ev.label)).or_insert((0, ev));
            g.0 += ev.count;
            g.1 = ev; // the latest event sets the time and action link
        }
    }
    rings.retain(|r| !r.is_abandoned() || !r.is_empty());
    drop(rings);
    let mut reported = 0;
    for ((kind, label), (count, last)) in groups {
        report(record_for(kind, label, count, &last));
        reported += 1;
    }
    let dropped = DROPPED.swap(0, Relaxed);
    if dropped > 0 {
        report(
            Record::new(
                Level::Warn,
                Source::AudioThread,
                "audio error queue full: events dropped",
            )
            .with("dropped", dropped),
        );
        reported += 1;
    }
    reported
}

fn record_for(kind: Kind, label: u32, count: u64, last: &Event) -> Record {
    let rec = match kind {
        Kind::NonFinite => Record::new(
            Level::Error,
            Source::AudioThread,
            "non-finite samples: block muted",
        )
        .with("blocks", count),
        Kind::PluginHang => Record::new(
            Level::Error,
            Source::Host,
            "plugin host stopped finishing blocks: marked crashed",
        )
        .with("plugin", label_name(label).unwrap_or_default())
        .with("blocks", count),
    };
    rec.at(last.at_ms).linked(
        (last.action_seq > 0).then_some(last.action_seq),
        last.action_paused,
    )
}

/// Starts the drainer thread (once per process; later calls do nothing).
pub fn spawn_drainer() {
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        let _ = std::thread::Builder::new()
            .name("error-drain".into())
            .spawn(|| loop {
                std::thread::sleep(DRAIN_EVERY);
                drain();
            });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_become_grouped_records_with_their_link() {
        let _g = crate::test_lock();
        let dir = std::env::temp_dir().join(format!("errqueue-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        crate::open(&dir.join("errors.jsonl")).unwrap();
        crate::note_action(12);
        let mut tx = channel(8);
        let host = label("plugin host (pid 99)");
        tx.send(Kind::NonFinite, 0, 1);
        tx.send(Kind::NonFinite, 0, 2);
        tx.send(Kind::PluginHang, host, 1);
        assert_eq!(drain(), 2);
        let recs = crate::file::read_all(&dir.join("errors.jsonl")).unwrap();
        assert_eq!(recs.len(), 2);
        let nan = recs
            .iter()
            .find(|r| r.source == Source::AudioThread)
            .unwrap();
        assert_eq!(nan.context["blocks"], 3);
        assert_eq!(nan.action_seq, Some(12));
        let hang = recs.iter().find(|r| r.source == Source::Host).unwrap();
        assert_eq!(hang.context["plugin"], "plugin host (pid 99)");
        crate::close();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_full_ring_counts_what_it_drops() {
        let _g = crate::test_lock();
        let dir = std::env::temp_dir().join(format!("errfull-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        crate::open(&dir.join("errors.jsonl")).unwrap();
        let mut tx = channel(2);
        for _ in 0..5 {
            tx.send(Kind::NonFinite, 0, 1);
        }
        drain();
        let recs = crate::file::read_all(&dir.join("errors.jsonl")).unwrap();
        let dropped = recs
            .iter()
            .find(|r| r.message.contains("queue full"))
            .unwrap();
        assert_eq!(dropped.context["dropped"], 3);
        crate::close();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
