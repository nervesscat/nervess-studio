//! Step input: with the transport stopped, each note or chord played lands in a MIDI clip at
//! a cursor that then moves on by one step. The keys can be played as slowly as you like; what
//! is pressed together (until every key is up) is one chord on one step.

use serde::{Deserialize, Serialize};
use studio_core::{Beats, Command, Id, NoteSpec};

/// Where step input writes and how far it moves.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct StepInput {
    pub clip: Id,
    /// The cursor, in beats from the clip's start.
    pub cursor: Beats,
    /// How far the cursor moves after each step (0.25 = sixteenths).
    pub step: Beats,
    /// The length of the notes written, as a share of the step (1 = legato, 0.5 = staccato).
    #[serde(default = "full")]
    pub gate: f64,
}

fn full() -> f64 {
    1.0
}

impl StepInput {
    /// Whether the settings make sense (the clip is checked by the caller).
    pub fn valid(&self) -> bool {
        self.cursor.is_finite()
            && self.cursor >= 0.0
            && self.step.is_finite()
            && self.step > 0.0
            && self.gate.is_finite()
            && self.gate > 0.0
            && self.gate <= 4.0
    }
}

/// Step input in progress: the chord being played and where it goes.
#[derive(Debug, Clone, PartialEq)]
pub struct Stepper {
    pub input: StepInput,
    /// Pitches pressed since the last step, with their velocity.
    chord: Vec<(u8, f32)>,
    /// Keys down now.
    down: Vec<u8>,
}

impl Stepper {
    pub fn new(input: StepInput) -> Self {
        Self {
            input,
            chord: Vec::new(),
            down: Vec::new(),
        }
    }

    pub fn note_on(&mut self, pitch: u8, velocity: f32) {
        if !self.down.contains(&pitch) {
            self.down.push(pitch);
        }
        if let Some(c) = self.chord.iter_mut().find(|c| c.0 == pitch) {
            c.1 = velocity;
        } else {
            self.chord.push((pitch, velocity));
        }
    }

    /// A key came up; when it was the last one the chord is written: the command that adds it,
    /// and the cursor moves on.
    pub fn note_off(&mut self, pitch: u8) -> Option<Command> {
        self.down.retain(|p| *p != pitch);
        if !self.down.is_empty() || self.chord.is_empty() {
            return None;
        }
        let chord = std::mem::take(&mut self.chord);
        let length = self.input.step * self.input.gate;
        let notes = chord
            .into_iter()
            .map(|(pitch, velocity)| NoteSpec {
                pitch,
                start: self.input.cursor,
                length,
                velocity: velocity.clamp(0.0, 1.0),
            })
            .collect();
        self.input.cursor += self.input.step;
        Some(Command::AddNotes {
            clip: self.input.clip,
            notes,
        })
    }

    /// Moves the cursor by `steps` (negative goes back), not before the clip's start. A rest is
    /// one step on.
    pub fn advance(&mut self, steps: i32) {
        self.input.cursor = (self.input.cursor + steps as f64 * self.input.step).max(0.0);
        self.chord.clear();
        self.down.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stepper() -> Stepper {
        Stepper::new(StepInput {
            clip: 7,
            cursor: 1.0,
            step: 0.5,
            gate: 0.5,
        })
    }

    fn added(c: Option<Command>) -> Vec<(u8, f64, f64)> {
        match c {
            Some(Command::AddNotes { clip: 7, notes }) => {
                notes.iter().map(|n| (n.pitch, n.start, n.length)).collect()
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_chord_is_one_step_and_the_cursor_moves_on() {
        let mut s = stepper();
        s.note_on(60, 0.8);
        s.note_on(64, 0.8);
        assert!(s.note_off(60).is_none(), "64 still held");
        s.note_on(67, 0.6);
        assert!(s.note_off(64).is_none());
        let notes = added(s.note_off(67));
        assert_eq!(
            notes,
            vec![(60, 1.0, 0.25), (64, 1.0, 0.25), (67, 1.0, 0.25)]
        );
        assert_eq!(s.input.cursor, 1.5);
        s.note_on(62, 0.8);
        assert_eq!(added(s.note_off(62)), vec![(62, 1.5, 0.25)]);
    }

    #[test]
    fn rests_and_steps_back_move_the_cursor_and_stay_in_the_clip() {
        let mut s = stepper();
        s.advance(1);
        assert_eq!(s.input.cursor, 1.5);
        s.advance(-10);
        assert_eq!(s.input.cursor, 0.0);
        assert!(s.note_off(60).is_none(), "a stray key-up writes nothing");
        assert!(!StepInput {
            step: 0.0,
            ..s.input
        }
        .valid());
    }
}
