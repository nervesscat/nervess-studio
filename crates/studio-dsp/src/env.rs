//! Envelopes.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    Idle,
    Attack,
    Decay,
    Sustain,
    Release,
}

/// Time constant of the declick smoother on every envelope's output, seconds.
///
/// The stages themselves have corners (the start of a 0.5 ms attack, a release starting at full
/// slope); multiplying a held note by a corner spreads its low harmonics up into a click. A
/// sub-millisecond one-pole rounds the corners, as an analog VCA's slew does, without changing
/// any audible time.
pub const DECLICK_TAU: f32 = 0.0007;

/// Linear-attack, exponential decay/release ADSR. Times in seconds, sustain 0..1.
///
/// Its output is smoothed by a one-pole of [`DECLICK_TAU`], so even the shortest attack and
/// release, and a retrigger from any level, ramp instead of stepping.
#[derive(Debug, Clone)]
pub struct Adsr {
    stage: Stage,
    value: f32,
    out: f32,
    smooth: f32,
    attack_step: f32,
    decay_coef: f32,
    release_coef: f32,
    sustain: f32,
}

impl Default for Adsr {
    fn default() -> Self {
        Self {
            stage: Stage::Idle,
            value: 0.0,
            out: 0.0,
            smooth: 1.0,
            attack_step: 1.0,
            decay_coef: 0.0,
            release_coef: 0.0,
            sustain: 1.0,
        }
    }
}

impl Adsr {
    pub fn set(&mut self, attack: f32, decay: f32, sustain: f32, release: f32, sample_rate: f32) {
        self.attack_step = 1.0 / (attack.max(0.0005) * sample_rate);
        self.decay_coef = coef(decay, sample_rate);
        self.release_coef = coef(release, sample_rate);
        self.sustain = sustain.clamp(0.0, 1.0);
        self.smooth = 1.0 - (-1.0 / (DECLICK_TAU * sample_rate)).exp();
    }

    pub fn gate_on(&mut self) {
        self.stage = Stage::Attack;
    }

    pub fn gate_off(&mut self) {
        if self.stage != Stage::Idle {
            self.stage = Stage::Release;
        }
    }

    pub fn is_active(&self) -> bool {
        self.stage != Stage::Idle
    }

    /// Silences the envelope at once, for a voice that starts afresh (a stolen voice after its
    /// [`StealFade`]): the next attack starts from zero.
    pub fn reset(&mut self) {
        self.stage = Stage::Idle;
        self.value = 0.0;
        self.out = 0.0;
    }

    #[inline]
    pub fn next(&mut self) -> f32 {
        match self.stage {
            Stage::Idle => {}
            Stage::Attack => {
                self.value += self.attack_step;
                if self.value >= 1.0 {
                    self.value = 1.0;
                    self.stage = Stage::Decay;
                }
            }
            Stage::Decay => {
                self.value = self.sustain + (self.value - self.sustain) * self.decay_coef;
                if (self.value - self.sustain).abs() < 1e-4 {
                    self.stage = Stage::Sustain;
                }
            }
            Stage::Sustain => self.value = self.sustain,
            Stage::Release => {
                self.value *= self.release_coef;
                if self.value < 1e-4 && self.out < 1e-4 {
                    self.value = 0.0;
                    self.out = 0.0;
                    self.stage = Stage::Idle;
                }
            }
        }
        self.out += (self.value - self.out) * self.smooth;
        self.out
    }
}

/// How long a stolen voice takes to fade out, seconds.
pub const STEAL_FADE: f32 = 0.003;

/// The fade-out of a stolen voice. A synth that runs out of voices moves the voice it steals
/// to a spare slot, where it fades out over [`STEAL_FADE`] along a smoothstep (no corner at
/// either end), while the new note starts afresh from zero in the slot it left: a crossfade,
/// where hijacking the voice would step its pitch, phase and level.
#[derive(Debug, Clone, Copy)]
pub struct StealFade {
    /// 1 → 0 along the fade; 1 when not fading.
    t: f32,
    step: f32,
}

impl Default for StealFade {
    fn default() -> Self {
        Self { t: 1.0, step: 0.0 }
    }
}

impl StealFade {
    /// Starts fading out.
    pub fn start(&mut self, sample_rate: f32) {
        self.t = 1.0;
        self.step = 1.0 / (STEAL_FADE * sample_rate);
    }

    /// Back to full level, not fading: for the voice that takes the new note.
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn is_fading(&self) -> bool {
        self.step > 0.0
    }

    /// The fade has reached silence: the voice can stop.
    pub fn is_done(&self) -> bool {
        self.step > 0.0 && self.t <= 0.0
    }

    /// How far along the fade is, 0 (not fading) to 1 (silent): the spare slot to reuse is the
    /// one furthest along.
    pub fn progress(&self) -> f32 {
        if self.step > 0.0 {
            1.0 - self.t
        } else {
            0.0
        }
    }

    /// The gain for the next sample.
    #[inline]
    pub fn next(&mut self) -> f32 {
        if self.step == 0.0 {
            return 1.0;
        }
        self.t = (self.t - self.step).max(0.0);
        self.t * self.t * (3.0 - 2.0 * self.t)
    }
}

/// One-pole coefficient reaching -80 dB in `seconds`.
fn coef(seconds: f32, sample_rate: f32) -> f32 {
    (-9.21 / (seconds.max(0.001) * sample_rate)).exp()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shortest_attack_and_release_ramp_without_a_step() {
        let sr = 48_000.0;
        let mut e = Adsr::default();
        e.set(0.0, 0.1, 0.8, 0.0, sr);
        e.gate_on();
        let on: Vec<f32> = (0..480).map(|_| e.next()).collect();
        e.gate_off();
        let off: Vec<f32> = (0..480).map(|_| e.next()).collect();
        let mut prev = 0.0;
        for v in on.iter().chain(&off) {
            // A step would jump by the whole level; the smoother keeps it to a few percent.
            assert!((v - prev).abs() < 0.05, "{prev} -> {v}");
            prev = *v;
        }
        assert!(on[479] > 0.8, "reaches the peak: {}", on[479]);
        assert_eq!(off[479], 0.0);
        assert!(!e.is_active());
    }

    #[test]
    fn a_steal_fade_ramps_to_silence_in_three_ms() {
        let sr = 48_000.0;
        let mut f = StealFade::default();
        assert_eq!(f.next(), 1.0);
        f.start(sr);
        let g: Vec<f32> = (0..200).map(|_| f.next()).collect();
        assert!(g.windows(2).all(|w| w[1] <= w[0] && w[0] - w[1] < 0.02));
        assert_eq!(g[150], 0.0);
        assert!(f.is_done());
        f.clear();
        assert!(!f.is_fading() && f.next() == 1.0);
    }

    #[test]
    fn reset_starts_the_next_attack_from_zero() {
        let mut e = Adsr::default();
        e.set(0.01, 0.1, 0.5, 0.5, 48_000.0);
        e.gate_on();
        for _ in 0..4_800 {
            e.next();
        }
        e.reset();
        assert!(!e.is_active());
        e.gate_on();
        assert!(e.next() < 0.01);
    }

    #[test]
    fn a_retrigger_restarts_the_attack_from_the_current_level() {
        let sr = 48_000.0;
        let mut e = Adsr::default();
        e.set(0.01, 0.1, 0.5, 0.5, sr);
        e.gate_on();
        for _ in 0..4_800 {
            e.next();
        }
        e.gate_off();
        let before = (0..480).map(|_| e.next()).last().unwrap();
        e.gate_on();
        let after = e.next();
        assert!(
            before > 0.3 && (after - before).abs() < 0.01,
            "{before} -> {after}"
        );
    }
}
