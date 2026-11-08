//! Soft takeover for knobs and faders that do not move by themselves: when a hardware control
//! sits somewhere other than the value it now controls (the page changed, the mouse moved the
//! parameter), moving it must not make the value jump.

use serde::{Deserialize, Serialize};

/// What a control does when its position and its target's value disagree.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Takeover {
    /// The value jumps to the control (motorised faders, or by choice).
    Jump,
    /// Nothing happens until the control passes the value, then it follows.
    #[default]
    Pickup,
    /// The value moves towards the end the control is moving to, proportionally, meeting it
    /// there; from then on it follows.
    Scale,
}

/// Positions closer than this (about one CC step and a half) count as the same.
const NEAR: f32 = 1.5 / 127.0;

/// One control's takeover state. Positions and values are 0..1.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Pickup {
    /// The control's previous position.
    last: Option<f32>,
    /// Following the control.
    engaged: bool,
    /// What this control last set, to notice when something else changed the value.
    sent: Option<f32>,
}

impl Pickup {
    /// The control now controls something else: wait for it again.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Whether the control currently follows (for the settings page's pickup indicator).
    pub fn engaged(&self) -> bool {
        self.engaged
    }

    /// The control moved to `pos`; the target is at `current`. Returns the value to set, or
    /// `None` to leave it.
    pub fn apply(&mut self, mode: Takeover, pos: f32, current: f32) -> Option<f32> {
        let pos = pos.clamp(0.0, 1.0);
        let current = current.clamp(0.0, 1.0);
        let last = self.last.replace(pos);
        // Something else (the mouse, an agent, undo) moved the value since we set it.
        if self.sent.is_some_and(|s| (s - current).abs() > NEAR / 2.0) {
            self.engaged = false;
        }
        let out = match mode {
            Takeover::Jump => Some(pos),
            _ if self.engaged => Some(pos),
            Takeover::Pickup => {
                let crossed =
                    last.is_some_and(|l| (l - current) * (pos - current) <= 0.0 && l != pos);
                if (pos - current).abs() <= NEAR || crossed {
                    self.engaged = true;
                    Some(pos)
                } else {
                    None
                }
            }
            Takeover::Scale => match last {
                // The first move only tells us where the control is.
                None if (pos - current).abs() > NEAR => None,
                None => {
                    self.engaged = true;
                    Some(pos)
                }
                Some(l) => {
                    let v = if pos > l {
                        current + (pos - l) * (1.0 - current) / (1.0 - l).max(1e-6)
                    } else if pos < l {
                        current - (l - pos) * current / l.max(1e-6)
                    } else {
                        current
                    };
                    let v = v.clamp(0.0, 1.0);
                    // Engaged once the value and the control meet (or cross).
                    if (l - current) * (pos - v) <= 0.0 {
                        self.engaged = true;
                        Some(pos)
                    } else {
                        Some(v)
                    }
                }
            },
        };
        if let Some(v) = out {
            self.sent = Some(v);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sweep(p: &mut Pickup, mode: Takeover, from: u8, to: u8, current: &mut f32) -> Vec<f32> {
        let mut out = Vec::new();
        let step: i16 = if to >= from { 1 } else { -1 };
        let mut v = from as i16;
        loop {
            if let Some(x) = p.apply(mode, v as f32 / 127.0, *current) {
                *current = x;
                out.push(x);
            }
            if v == to as i16 {
                break;
            }
            v += step;
        }
        out
    }

    #[test]
    fn pickup_waits_until_the_knob_passes_the_value_then_follows() {
        let mut p = Pickup::default();
        let mut value = 0.5;
        // Knob at the bottom turned up to a quarter: nothing happens.
        assert!(sweep(&mut p, Takeover::Pickup, 0, 32, &mut value).is_empty());
        assert_eq!(value, 0.5);
        // Past the middle it picks up and follows, without a jump.
        let moved = sweep(&mut p, Takeover::Pickup, 33, 100, &mut value);
        assert!((moved[0] - 0.5).abs() < 2.0 / 127.0, "{}", moved[0]);
        assert!((value - 100.0 / 127.0).abs() < 1e-6);
        assert!(p.engaged());
        // Something else moves the value: the knob lets go until it reaches it again.
        value = 0.1;
        assert_eq!(p.apply(Takeover::Pickup, 101.0 / 127.0, value), None);
        // A jump across the value (a fast turn skips CC values) still picks up.
        assert!(p.apply(Takeover::Pickup, 0.0, value).is_some());
    }

    #[test]
    fn scale_converges_and_jump_jumps() {
        let mut p = Pickup::default();
        let mut value = 0.8;
        p.apply(Takeover::Scale, 0.2, value);
        let moved = sweep(&mut p, Takeover::Scale, 26, 127, &mut value);
        // Moves up the whole way without jumping and meets the top with the knob.
        assert!(
            moved.windows(2).all(|w| w[1] >= w[0] && w[1] - w[0] < 0.05),
            "{moved:?}"
        );
        assert!((value - 1.0).abs() < 1e-6);
        let mut j = Pickup::default();
        assert_eq!(j.apply(Takeover::Jump, 0.0, 0.9), Some(0.0));
    }
}
