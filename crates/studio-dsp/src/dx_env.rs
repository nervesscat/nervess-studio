//! The Yamaha DX7 envelope: four rates and four levels (0..99 each). Key on runs L4 → L1 at
//! R1, → L2 at R2, → L3 at R3 and holds L3; key off runs to L4 at R4. It moves in the log
//! (dB) domain, so decays sound exponential, and rising segments jump out of the noise floor
//! and then accelerate, which gives DX attacks their snap.
//!
//! Advance it per block (`advance`) and interpolate the returned gain across the block.

/// dB below full scale that counts as silence.
const FLOOR_DB: f32 = -96.0;
/// A rising segment starting below this jumps straight to it, as on the DX7.
const JUMP_DB: f32 = -40.0;

/// A DX level (0..99) in dB: about 0.75 dB per step from 20 up, steeper below.
pub fn level_db(level: f32) -> f32 {
    let l = level.clamp(0.0, 99.0);
    if l >= 20.0 {
        (l - 99.0) * 0.75
    } else {
        (20.0 - 99.0) * 0.75 - (20.0 - l) * 1.85
    }
}

/// How many dB per second a DX rate (0..99) moves: doubles about every 6 steps, from a
/// ~40 s full sweep at 0 to about a millisecond at 99.
pub fn rate_db_per_second(rate: f32) -> f32 {
    let r = rate.clamp(0.0, 99.0);
    96.0 / (40.0 * (-r * 41.0 / 256.0).exp2())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    Idle,
    /// Running towards level `i` (0..=2) at rate `i`.
    Segment(usize),
    Sustain,
    Release,
}

#[derive(Debug, Clone)]
pub struct DxEnv {
    rates: [f32; 4],
    levels: [f32; 4],
    stage: Stage,
    db: f32,
}

impl Default for DxEnv {
    fn default() -> Self {
        Self {
            rates: [99.0, 99.0, 99.0, 99.0],
            levels: [0.0, 0.0, 0.0, FLOOR_DB],
            stage: Stage::Idle,
            db: FLOOR_DB,
        }
    }
}

impl DxEnv {
    /// `rates` and `levels` as on the DX7 (0..99). `rate_offset` adds to every rate (keyboard
    /// rate scaling).
    pub fn set(&mut self, rates: [f32; 4], levels: [f32; 4], rate_offset: f32) {
        for i in 0..4 {
            self.rates[i] = rate_db_per_second(rates[i] + rate_offset);
            self.levels[i] = if levels[i] <= 0.0 {
                FLOOR_DB
            } else {
                level_db(levels[i])
            };
        }
    }

    pub fn key_on(&mut self) {
        if self.stage == Stage::Idle {
            self.db = self.levels[3];
        }
        self.stage = Stage::Segment(0);
    }

    pub fn key_off(&mut self) {
        if self.stage != Stage::Idle {
            self.stage = Stage::Release;
        }
    }

    pub fn is_active(&self) -> bool {
        self.stage != Stage::Idle
    }

    /// Current level in dB.
    pub fn db(&self) -> f32 {
        self.db
    }

    /// Moves `seconds` along the envelope and returns the linear gain there.
    pub fn advance(&mut self, seconds: f32) -> f32 {
        let (target, rate) = match self.stage {
            Stage::Idle => return 0.0,
            Stage::Segment(i) => (self.levels[i], self.rates[i]),
            Stage::Sustain => (self.levels[2], 0.0),
            Stage::Release => (self.levels[3], self.rates[3]),
        };
        if rate > 0.0 {
            if target > self.db {
                if self.db < JUMP_DB {
                    self.db = JUMP_DB.min(target);
                }
                // Rising accelerates as it nears the top.
                let speed = rate * (1.0 + (self.db - FLOOR_DB) / 24.0);
                self.db = (self.db + speed * seconds).min(target);
            } else {
                self.db = (self.db - rate * seconds).max(target);
            }
        }
        if self.db == target {
            self.stage = match self.stage {
                Stage::Segment(i) if i < 2 => Stage::Segment(i + 1),
                Stage::Segment(_) => Stage::Sustain,
                Stage::Release if target <= FLOOR_DB + 1.0 => Stage::Idle,
                s => s,
            };
        }
        if self.db <= FLOOR_DB + 1.0 {
            0.0
        } else {
            10f32.powf(self.db / 20.0)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_the_segments_holds_l3_and_releases_to_idle() {
        let mut e = DxEnv::default();
        e.set([99.0, 60.0, 50.0, 70.0], [99.0, 80.0, 70.0, 0.0], 0.0);
        e.key_on();
        let dt = 16.0 / 48_000.0;
        let mut peak = 0f32;
        for _ in 0..3_000 {
            peak = peak.max(e.advance(dt));
        }
        assert!(peak > 0.99, "reaches L1");
        // Held: sits at L3.
        assert!((e.db() - level_db(70.0)).abs() < 1e-3, "db {}", e.db());
        e.key_off();
        for _ in 0..3_000 {
            e.advance(dt);
        }
        assert!(!e.is_active());
        assert_eq!(e.advance(dt), 0.0);
        assert!(rate_db_per_second(99.0) > rate_db_per_second(50.0));
    }
}
