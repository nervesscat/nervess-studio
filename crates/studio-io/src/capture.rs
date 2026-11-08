//! Capture MIDI (retrospective recording): the studio remembers the notes played live while it
//! is not recording, and a capture turns the most recent phrase into a clip, as one
//! `RecordMidi` per target track (one undo step when the studio runs them as a batch).
//!
//! - [`CaptureBuffer`] keeps the last [`MAX_NOTES`] notes of the last [`MAX_AGE_SECONDS`],
//!   timed by the clock's seconds and, while the transport played, by its beat.
//! - The last phrase is the run of notes after a silence of at least [`PHRASE_GAP_SECONDS`]
//!   with nothing held. A transport start or stop, or a jump back (a loop wrap, a seek), also
//!   starts a new phrase, so a phrase is timed one way only.
//! - [`place`] puts a phrase on the timeline: at the beats it was played at if the transport
//!   played, else at the project's tempo from an anchor beat (the playhead). Quantise from the
//!   record settings applies; the clip spans whole bars.
//!
//! Not audio-thread code: [`crate::live::Live`] feeds the buffer under its lock.

use crate::quantize::Quantize;
use std::collections::VecDeque;
use studio_core::{Beats, NoteSpec, Project};

/// Silence (with nothing held) that ends a phrase.
pub const PHRASE_GAP_SECONDS: f64 = 2.0;
/// The most notes remembered.
pub const MAX_NOTES: usize = 2000;
/// How long a finished note is remembered.
pub const MAX_AGE_SECONDS: f64 = 600.0;

const EPS: Beats = 1e-9;
const MIN_LENGTH: Beats = 1.0 / 64.0;

/// One note heard live: when (clock seconds) and, if the transport played, at which beat.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HeardNote {
    pub pitch: u8,
    pub velocity: f32,
    pub on: f64,
    /// When it was released; `None` while held.
    pub off: Option<f64>,
    pub on_beat: Option<Beats>,
    pub off_beat: Option<Beats>,
}

/// The notes played recently, oldest first.
#[derive(Debug, Clone, Default)]
pub struct CaptureBuffer {
    notes: VecDeque<HeardNote>,
}

impl CaptureBuffer {
    pub fn note_on(&mut self, pitch: u8, velocity: f32, at: f64, beat: Option<Beats>) {
        // A retrigger of a held pitch ends the earlier note.
        self.note_off(pitch, at, beat);
        while self
            .notes
            .front()
            .is_some_and(|n| n.off.is_some_and(|off| off < at - MAX_AGE_SECONDS))
        {
            self.notes.pop_front();
        }
        if self.notes.len() >= MAX_NOTES {
            self.notes.pop_front();
        }
        self.notes.push_back(HeardNote {
            pitch,
            velocity: velocity.clamp(0.0, 1.0),
            on: at,
            off: None,
            on_beat: beat,
            off_beat: None,
        });
    }

    pub fn note_off(&mut self, pitch: u8, at: f64, beat: Option<Beats>) {
        if let Some(n) = self
            .notes
            .iter_mut()
            .rev()
            .find(|n| n.pitch == pitch && n.off.is_none())
        {
            n.off = Some(at.max(n.on));
            n.off_beat = beat;
        }
    }

    /// Notes remembered, in every phrase.
    pub fn len(&self) -> usize {
        self.notes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.notes.is_empty()
    }

    pub fn clear(&mut self) {
        self.notes.clear();
    }

    /// Where the last phrase starts in the buffer, as of `now` (held notes count as sounding).
    fn phrase_start(&self, now: f64) -> usize {
        let mut start = 0;
        let mut held_until = f64::NEG_INFINITY;
        let mut prev: Option<&HeardNote> = None;
        for (i, n) in self.notes.iter().enumerate() {
            if let Some(p) = prev {
                let gap = n.on - held_until >= PHRASE_GAP_SECONDS;
                let mode_changed = n.on_beat.is_some() != p.on_beat.is_some();
                let jumped_back =
                    matches!((n.on_beat, p.on_beat), (Some(b), Some(pb)) if b + EPS < pb);
                if gap || mode_changed || jumped_back {
                    start = i;
                }
            }
            held_until = held_until.max(n.off.unwrap_or(now));
            prev = Some(n);
        }
        start
    }

    /// How many notes a capture at `now` would take.
    pub fn phrase_len(&self, now: f64) -> usize {
        self.notes.len() - self.phrase_start(now)
    }

    /// Takes the last phrase out of the buffer (what came before it stays). Notes still held
    /// end at `now` / `now_beat`.
    pub fn take_phrase(&mut self, now: f64, now_beat: Option<Beats>) -> Vec<HeardNote> {
        let start = self.phrase_start(now);
        self.notes
            .drain(start..)
            .map(|mut n| {
                if n.off.is_none() {
                    n.off = Some(now.max(n.on));
                    n.off_beat = now_beat;
                }
                n
            })
            .collect()
    }
}

/// A phrase placed on the timeline: a clip span in beats and its notes relative to `start`.
#[derive(Debug, Clone, PartialEq)]
pub struct Placed {
    pub start: Beats,
    pub length: Beats,
    pub notes: Vec<NoteSpec>,
    /// Whether the notes kept the transport beats they were played at.
    pub at_transport_beats: bool,
}

/// Places `phrase` (one [`CaptureBuffer::take_phrase`]). Played with the transport running, its
/// notes keep their beats; else the first lands on `anchor` and the rest follow at the
/// project's tempo (its tempo changes included). Then `quantize`, and a clip of whole bars.
pub fn place(
    phrase: &[HeardNote],
    project: &Project,
    anchor: Beats,
    quantize: Option<Quantize>,
) -> Option<Placed> {
    let first = phrase.first()?;
    let at_transport_beats = phrase.iter().all(|n| n.on_beat.is_some());
    let anchor = anchor.max(0.0);
    let anchor_seconds = project.beats_to_seconds(anchor);
    let at_tempo = |seconds: f64| {
        let dt = seconds - first.on;
        if dt <= 0.0 {
            anchor
        } else {
            project.seconds_to_beats(anchor_seconds + dt)
        }
    };
    let q = quantize.filter(Quantize::valid);
    let mut spans: Vec<(u8, f32, Beats, Beats)> = phrase
        .iter()
        .map(|n| {
            let off = n.off.unwrap_or(n.on);
            let (s, e) = match (at_transport_beats, n.on_beat) {
                (true, Some(b)) => {
                    let e = match n.off_beat {
                        Some(e) if e >= b => e,
                        // Released after the transport stopped or wrapped: keep its duration.
                        _ => {
                            let s = project.beats_to_seconds(b);
                            project.seconds_to_beats(s + off - n.on)
                        }
                    };
                    (b, e)
                }
                _ => (at_tempo(n.on), at_tempo(off)),
            };
            let (mut s, mut len) = (s.max(0.0), (e - s).max(0.0));
            if let Some(q) = q {
                (s, len) = q.apply(s, len);
            }
            (n.pitch, n.velocity, s.max(0.0), len.max(MIN_LENGTH))
        })
        .collect();
    spans.sort_by(|a, b| a.2.total_cmp(&b.2).then(a.0.cmp(&b.0)));
    let (num, den) = project.time_signature;
    let bar = num.max(1) as f64 * 4.0 / den.max(1) as f64;
    let lo = spans.iter().map(|s| s.2).fold(f64::INFINITY, f64::min);
    let hi = spans
        .iter()
        .map(|s| s.2 + s.3)
        .fold(f64::NEG_INFINITY, f64::max);
    let start = ((lo + EPS) / bar).floor() * bar;
    let end = (((hi - EPS) / bar).ceil() * bar).max(start + bar);
    let notes = spans
        .into_iter()
        .map(|(pitch, velocity, s, len)| NoteSpec {
            pitch,
            // Rounding must not put a note just before the clip.
            start: (s - start).max(0.0),
            length: len,
            velocity,
        })
        .collect();
    Some(Placed {
        start,
        length: end - start,
        notes,
        at_transport_beats,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn play(b: &mut CaptureBuffer, pitch: u8, on: f64, off: f64, beats: Option<(Beats, Beats)>) {
        b.note_on(pitch, 0.8, on, beats.map(|x| x.0));
        b.note_off(pitch, off, beats.map(|x| x.1));
    }

    #[test]
    fn the_last_phrase_starts_after_a_silence_with_nothing_held() {
        let mut b = CaptureBuffer::default();
        play(&mut b, 60, 0.0, 0.5, None);
        play(&mut b, 62, 0.6, 1.0, None);
        // A long note bridges what would be a gap.
        play(&mut b, 64, 10.0, 13.0, None);
        play(&mut b, 65, 14.5, 15.0, None);
        play(&mut b, 67, 15.5, 16.0, None);
        assert_eq!(b.phrase_len(20.0), 3);
        let p = b.take_phrase(20.0, None);
        assert_eq!(p.iter().map(|n| n.pitch).collect::<Vec<_>>(), [64, 65, 67]);
        assert_eq!(b.len(), 2, "the earlier phrase stays");
        // A held note ends at the capture.
        b.note_on(72, 1.0, 30.0, None);
        let p = b.take_phrase(31.0, None);
        assert_eq!((p.len(), p[0].off), (1, Some(31.0)));
        // Then the phrase before is the last one.
        assert_eq!(b.take_phrase(40.0, None).len(), 2);
        assert!(b.take_phrase(40.0, None).is_empty());
    }

    #[test]
    fn a_transport_start_or_a_jump_back_starts_a_phrase_and_the_buffer_is_bounded() {
        let mut b = CaptureBuffer::default();
        play(&mut b, 60, 0.0, 0.2, None);
        play(&mut b, 62, 0.3, 0.5, Some((4.0, 4.4)));
        play(&mut b, 64, 0.6, 0.8, Some((4.6, 5.0)));
        assert_eq!(b.phrase_len(1.0), 2);
        play(&mut b, 65, 0.9, 1.0, Some((0.2, 0.4))); // the loop wrapped
        assert_eq!(b.phrase_len(1.0), 1);
        for i in 0..(MAX_NOTES + 10) {
            let t = 2.0 + i as f64 * 0.01;
            play(&mut b, 60, t, t + 0.005, None);
        }
        assert_eq!(b.len(), MAX_NOTES);
    }

    #[test]
    fn stopped_phrases_play_at_the_tempo_from_the_anchor_on_whole_bars() {
        let project = Project {
            tempo_bpm: 120.0,
            ..Project::default()
        };
        let mut b = CaptureBuffer::default();
        // Two beats a second at 120 bpm.
        play(&mut b, 60, 100.0, 100.5, None);
        play(&mut b, 64, 101.0, 101.25, None);
        play(&mut b, 67, 102.6, 103.0, None);
        let phrase = b.take_phrase(110.0, None);
        let p = place(&phrase, &project, 6.0, None).unwrap();
        assert!(!p.at_transport_beats);
        assert_eq!((p.start, p.length), (4.0, 8.0));
        let n: Vec<_> = p
            .notes
            .iter()
            .map(|n| (n.pitch, n.start, n.length))
            .collect();
        let want = [(60, 2.0, 1.0), (64, 4.0, 0.5), (67, 7.2, 0.8)];
        for (got, want) in n.iter().zip(want) {
            assert_eq!(got.0, want.0);
            assert!(
                (got.1 - want.1).abs() < 1e-9 && (got.2 - want.2).abs() < 1e-9,
                "{n:?}"
            );
        }
        let q = Quantize {
            grid: 0.5,
            strength: 1.0,
            ends: false,
        };
        let p = place(&phrase, &project, 6.0, Some(q)).unwrap();
        assert!((p.notes[2].start - 7.0).abs() < 1e-9);
    }

    #[test]
    fn phrases_played_along_keep_their_transport_beats() {
        let project = Project {
            tempo_bpm: 120.0,
            ..Project::default()
        };
        let mut b = CaptureBuffer::default();
        play(&mut b, 60, 0.0, 0.4, Some((9.0, 9.5)));
        play(&mut b, 62, 0.5, 2.0, Some((10.0, 11.5)));
        // Released after the transport stopped: keeps its duration.
        b.note_on(64, 0.5, 2.1, Some(11.6));
        b.note_off(64, 2.3, None);
        let phrase = b.take_phrase(3.0, None);
        let p = place(&phrase, &project, 0.0, None).unwrap();
        assert!(p.at_transport_beats);
        assert_eq!((p.start, p.length), (8.0, 4.0));
        assert_eq!(p.notes[0].start, 1.0);
        assert_eq!(p.notes[1].length, 1.5);
        assert!((p.notes[2].length - 0.4).abs() < 1e-9);
    }
}
