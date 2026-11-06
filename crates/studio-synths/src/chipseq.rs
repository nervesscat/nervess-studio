//! What the chip instruments (`synth.chip`, `synth.gameboy`) share, the way a sound driver does
//! it: a fixed-size held-note stack for mono/legato last-note priority, portamento in the chip's
//! own period-register domain, and the tracker arpeggio sequencer (shape or held notes, octave
//! range, direction, a rate in Hz or in 60 Hz frames) and the duty macro that steps a pulse
//! channel's duty every few frames. Nothing here allocates.

use studio_device::{ParamInfo, Unit};

/// The shared parameter descriptions, appended to both instruments' param lists.
pub(crate) const VOICE_MODES: &[&str] = &["Poly", "Mono", "Legato"];
pub(crate) const P_GLIDE: ParamInfo =
    ParamInfo::new("glide", "Glide", 0.0, 2.0, 0.0, Unit::Seconds).group("Glide");
pub(crate) const P_GLIDE_MODE: ParamInfo =
    ParamInfo::choice("glide_mode", "Glide Mode", &["Always", "Legato only"], 0).group("Glide");
pub(crate) const P_ARP_MODE: ParamInfo =
    ParamInfo::choice("arp_mode", "Arp Notes", &["Chord Shape", "Held Notes"], 0).group("Arp");
pub(crate) const P_ARP_DIR: ParamInfo = ParamInfo::choice(
    "arp_dir",
    "Arp Direction",
    &["Up", "Down", "Up-Down", "Random"],
    0,
)
.group("Arp");
pub(crate) const P_ARP_OCTAVES: ParamInfo =
    ParamInfo::new("arp_octaves", "Arp Octaves", 1.0, 3.0, 1.0, Unit::Generic).group("Arp");
pub(crate) const P_ARP_SYNC: ParamInfo =
    ParamInfo::choice("arp_sync", "Arp Clock", &["Hz", "Frames (60 Hz)"], 0).group("Arp");
pub(crate) const P_ARP_FRAMES: ParamInfo = ParamInfo::new(
    "arp_frames",
    "Arp Frames/Step",
    1.0,
    8.0,
    2.0,
    Unit::Generic,
)
.group("Arp");
pub(crate) const P_ARP_RETRIG: ParamInfo =
    ParamInfo::new("arp_retrig", "Arp Retrigger", 0.0, 1.0, 1.0, Unit::Toggle).group("Arp");

/// The frame rate a console sound driver ticks at (NTSC vblank).
pub(crate) const FRAME_HZ: f32 = 60.0;

/// Duty sequences over the four pulse duties (12.5, 25, 50, 75%): duty indices stepped every
/// `duty_frames` frames from the note's start. One-shot sequences hold their last step; looping
/// ones repeat.
const DUTY_SEQ_NAMES: &[&str] = &[
    "Off",
    "Pluck 12.5-25-50",
    "Pluck 25-50",
    "Swell 50-25-12.5",
    "Wobble 25/50",
    "Shimmer 12.5/25",
    "Cycle 12.5-25-50-25",
];
const DUTY_SEQS: [(&[usize], bool); 7] = [
    (&[], false),
    (&[0, 1, 2], false),
    (&[1, 2], false),
    (&[2, 1, 0], false),
    (&[1, 2], true),
    (&[0, 1], true),
    (&[0, 1, 2, 1], true),
];
pub(crate) const P_DUTY_SEQ: ParamInfo =
    ParamInfo::choice("duty_seq", "Duty Sequence", DUTY_SEQ_NAMES, 0).group("Pulse");
pub(crate) const P_DUTY_FRAMES: ParamInfo = ParamInfo::new(
    "duty_frames",
    "Duty Frames/Step",
    1.0,
    8.0,
    2.0,
    Unit::Generic,
)
.group("Pulse");

/// The duty macro's settings, shared by every voice of an instrument.
#[derive(Debug, Clone, Copy)]
pub(crate) struct DutySeq {
    seq: usize,
    frames: f32,
}

impl Default for DutySeq {
    fn default() -> Self {
        Self {
            seq: 0,
            frames: 2.0,
        }
    }
}

impl DutySeq {
    /// Handles `duty_seq` and `duty_frames`; returns false for any other id.
    pub(crate) fn set_param(&mut self, id: &str, value: f32) -> bool {
        match id {
            "duty_seq" => self.seq = (value.round().max(0.0) as usize).min(DUTY_SEQS.len() - 1),
            "duty_frames" => self.frames = value.round().clamp(1.0, 8.0),
            _ => return false,
        }
        true
    }

    /// The duty index a voice plays `t` seconds after its note started; `base` when off.
    pub(crate) fn duty_at(&self, base: usize, t: f32) -> usize {
        let (steps, looped) = DUTY_SEQS[self.seq];
        if steps.is_empty() {
            return base;
        }
        let k = (t * FRAME_HZ / self.frames) as usize;
        steps[if looped {
            k % steps.len()
        } else {
            k.min(steps.len() - 1)
        }]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum VoiceMode {
    Poly,
    /// One voice, last-note priority, every new key retriggers the envelope.
    Mono,
    /// One voice, last-note priority, overlapping keys only change pitch.
    Legato,
}

impl VoiceMode {
    pub(crate) fn from_index(i: usize) -> Self {
        match i {
            1 => Self::Mono,
            2 => Self::Legato,
            _ => Self::Poly,
        }
    }
}

pub(crate) const MAX_HELD: usize = 16;

/// The keys currently down, in the order they were pressed (last = newest), plus the same set
/// sorted by pitch for the held-notes arpeggio.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct HeldNotes {
    order: [u8; MAX_HELD],
    sorted: [u8; MAX_HELD],
    len: usize,
}

impl HeldNotes {
    pub(crate) fn push(&mut self, pitch: u8) {
        self.remove(pitch);
        if self.len == MAX_HELD {
            // Full: forget the oldest key.
            self.order.copy_within(1.., 0);
            self.len -= 1;
        }
        self.order[self.len] = pitch;
        self.len += 1;
        self.resort();
    }

    /// Returns whether the key was held.
    pub(crate) fn remove(&mut self, pitch: u8) -> bool {
        let Some(i) = self.order[..self.len].iter().position(|&p| p == pitch) else {
            return false;
        };
        self.order.copy_within(i + 1..self.len, i);
        self.len -= 1;
        self.resort();
        true
    }

    pub(crate) fn clear(&mut self) {
        self.len = 0;
    }

    pub(crate) fn last(&self) -> Option<u8> {
        self.len.checked_sub(1).map(|i| self.order[i])
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Held pitches, lowest first.
    pub(crate) fn sorted(&self) -> &[u8] {
        &self.sorted[..self.len]
    }

    fn resort(&mut self) {
        self.sorted = self.order;
        self.sorted[..self.len].sort_unstable();
    }
}

/// Portamento in a period-register domain: the value moves linearly from where it is to the
/// target over the glide time, and the chip only ever hears whole register values when
/// `quantise` is set, so pitch steps the way a driver's slide effect does.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Glide {
    cur: f32,
    target: f32,
    /// Register units per second.
    speed: f32,
}

impl Glide {
    pub(crate) fn jump(&mut self, to: f32) {
        self.cur = to;
        self.target = to;
        self.speed = 0.0;
    }

    pub(crate) fn start(&mut self, from: f32, to: f32, time: f32) {
        self.cur = from;
        self.target = to;
        self.speed = (to - from).abs() / time.max(1e-3);
    }

    /// The current value (mid-slide or settled), to glide on from.
    pub(crate) fn current(&self) -> f32 {
        self.cur
    }

    pub(crate) fn gliding(&self) -> bool {
        self.cur != self.target
    }

    pub(crate) fn tick(&mut self, dt: f32) {
        let step = self.speed * dt;
        let d = self.target - self.cur;
        self.cur = if d.abs() <= step {
            self.target
        } else {
            self.cur + step * d.signum()
        };
    }

    pub(crate) fn value(&self, quantise: bool) -> f32 {
        if quantise {
            self.cur.round()
        } else {
            self.cur
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ArpDir {
    Up,
    Down,
    UpDown,
    Random,
}

/// Arpeggio settings shared by every voice of an instrument.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Arp {
    pub(crate) held: bool,
    pub(crate) dir: ArpDir,
    pub(crate) octaves: usize,
    pub(crate) rate_hz: f32,
    /// Clocked in 60 Hz frames (`frames` per step) instead of `rate_hz`.
    pub(crate) sync: bool,
    pub(crate) frames: f32,
    pub(crate) retrig: bool,
}

impl Arp {
    pub(crate) fn new(rate_hz: f32) -> Self {
        Self {
            held: false,
            dir: ArpDir::Up,
            octaves: 1,
            rate_hz,
            sync: false,
            frames: 2.0,
            retrig: true,
        }
    }

    /// Handles the shared `arp_*` params; returns false for any other id.
    pub(crate) fn set_param(&mut self, id: &str, value: f32) -> bool {
        let i = value.round().max(0.0) as usize;
        match id {
            "arp_rate" => self.rate_hz = value.max(0.1),
            "arp_mode" => self.held = i == 1,
            "arp_dir" => {
                self.dir = match i {
                    1 => ArpDir::Down,
                    2 => ArpDir::UpDown,
                    3 => ArpDir::Random,
                    _ => ArpDir::Up,
                }
            }
            "arp_octaves" => self.octaves = i.clamp(1, 3),
            "arp_sync" => self.sync = i == 1,
            "arp_frames" => self.frames = value.round().clamp(1.0, 8.0),
            "arp_retrig" => self.retrig = value >= 0.5,
            _ => return false,
        }
        true
    }

    /// Seconds per arp step.
    pub(crate) fn period(&self) -> f32 {
        if self.sync {
            self.frames / FRAME_HZ
        } else {
            1.0 / self.rate_hz
        }
    }

    /// Steps in one full cycle over `n` elements (Up-Down does not repeat its ends).
    fn cycle(&self, n: usize) -> usize {
        match self.dir {
            ArpDir::UpDown if n > 1 => 2 * n - 2,
            _ => n.max(1),
        }
    }

    /// Semitones above `pitch` for the voice's current step: `shape` offsets, or the held keys
    /// (lowest first, relative to `pitch`), repeated over the octave range.
    pub(crate) fn offset(&self, st: &ArpState, shape: &[f32], held: &[u8], pitch: u8) -> f32 {
        let base = if self.held { held.len() } else { shape.len() };
        if base == 0 {
            return 0.0;
        }
        let n = base * self.octaves;
        let k = match self.dir {
            ArpDir::Up => st.step % n,
            ArpDir::Down => n - 1 - st.step % n,
            ArpDir::UpDown => {
                let j = st.step % self.cycle(n);
                if j < n {
                    j
                } else {
                    self.cycle(n) - j
                }
            }
            ArpDir::Random => st.pos % n,
        };
        let (oct, idx) = (k / base, k % base);
        let note = if self.held {
            held[idx] as f32 - pitch as f32
        } else {
            shape[idx]
        };
        note + 12.0 * oct as f32
    }

    /// Advances the voice's arp clock by `dt` seconds. `shape_len` is the chord shape's length
    /// (1 = off); `held_len` the number of held keys.
    pub(crate) fn advance(&self, st: &mut ArpState, dt: f32, shape_len: usize, held_len: usize) {
        let base = if self.held { held_len } else { shape_len };
        let on = if self.held { base > 0 } else { base > 1 };
        if !on {
            return;
        }
        let n = base * self.octaves;
        if n <= 1 {
            return;
        }
        st.t += dt;
        let period = self.period();
        while st.t >= period {
            st.t -= period;
            st.step = (st.step + 1) % self.cycle(n);
            if self.dir == ArpDir::Random {
                // xorshift32; never the same element twice in a row.
                st.rng ^= st.rng << 13;
                st.rng ^= st.rng >> 17;
                st.rng ^= st.rng << 5;
                let jump = 1 + st.rng as usize % (n - 1);
                st.pos = (st.pos + jump) % n;
            }
        }
    }
}

/// One voice's position in the arpeggio.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ArpState {
    step: usize,
    pos: usize,
    t: f32,
    rng: u32,
}

impl ArpState {
    pub(crate) fn new(seed: u32) -> Self {
        Self {
            step: 0,
            pos: 0,
            t: 0.0,
            rng: 0x9E37_79B9 ^ seed.wrapping_mul(0x85EB_CA6B),
        }
    }

    pub(crate) fn reset(&mut self) {
        self.step = 0;
        self.pos = 0;
        self.t = 0.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn held_notes_keep_press_order_and_sort() {
        let mut h = HeldNotes::default();
        for p in [64, 60, 67] {
            h.push(p);
        }
        assert_eq!(h.last(), Some(67));
        assert_eq!(h.sorted(), &[60, 64, 67]);
        assert!(h.remove(67));
        assert_eq!(h.last(), Some(60));
        for p in 0..40 {
            h.push(p);
        }
        assert_eq!(h.sorted().len(), MAX_HELD);
        assert_eq!(h.last(), Some(39));
    }

    #[test]
    fn up_down_and_octaves_walk_the_sequence() {
        let mut a = Arp::new(10.0);
        a.dir = ArpDir::UpDown;
        a.octaves = 2;
        let shape = [0.0, 7.0];
        let mut st = ArpState::new(1);
        let mut seq = vec![];
        for _ in 0..7 {
            seq.push(a.offset(&st, &shape, &[], 60));
            a.advance(&mut st, 0.1, shape.len(), 0);
        }
        assert_eq!(seq, [0.0, 7.0, 12.0, 19.0, 12.0, 7.0, 0.0]);
    }
}
