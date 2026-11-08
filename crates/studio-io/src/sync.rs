//! MIDI sync with external gear, as plain state machines (no ports, no threads), so the timing
//! can be tested with exact, jittery or drifting input:
//!
//! - [`ClockFollower`]: follows incoming MIDI clock (24 ticks a beat), Start / Continue / Stop
//!   and Song Position Pointer: whether the master runs, where it is, and its tempo, smoothed so
//!   a jittery USB interface does not wobble the tempo, yet a real tempo change is followed
//!   within a beat or two.
//! - [`ClockSender`]: where in a block the clock ticks fall when the studio is the master.
//! - [`MtcDecoder`] / [`mtc_quarter_frames`]: MIDI Time Code quarter frames and full frames,
//!   in and out.

/// MIDI clock ticks per quarter note.
pub const PPQN: u32 = 24;

pub const CLOCK: u8 = 0xf8;
pub const START: u8 = 0xfa;
pub const CONTINUE: u8 = 0xfb;
pub const STOP: u8 = 0xfc;
pub const SONG_POSITION: u8 = 0xf2;
pub const QUARTER_FRAME: u8 = 0xf1;

/// What a message changed for a [`ClockFollower`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ClockEvent {
    /// Start (from the top) or Continue (from the song position).
    Started {
        beat: f64,
    },
    Stopped {
        beat: f64,
    },
    /// A Song Position Pointer while stopped: the master moved its locator.
    Located {
        beat: f64,
    },
}

/// Follows a clock master.
#[derive(Debug, Clone)]
pub struct ClockFollower {
    running: bool,
    /// Ticks since the song start (Song Position is in 16ths = 6 ticks).
    ticks: u64,
    /// The time of the last tick, microseconds.
    last_tick: Option<u64>,
    /// Smoothed tick period, microseconds (slow: evens out jitter).
    period: Option<f64>,
    /// A quick estimate of the same, to notice a real tempo change.
    fast: f64,
    /// Ticks in a row the quick estimate has stood away from the slow one, on one side.
    drift: i32,
    /// Ticks seen since the period estimate was (re)started.
    seen: u32,
}

impl Default for ClockFollower {
    fn default() -> Self {
        Self::new()
    }
}

impl ClockFollower {
    /// Gaps longer than this are a pause, not a slow tempo (below ~4 BPM).
    const MAX_GAP_US: u64 = 600_000;

    pub fn new() -> Self {
        Self {
            running: false,
            ticks: 0,
            last_tick: None,
            period: None,
            fast: 0.0,
            drift: 0,
            seen: 0,
        }
    }

    pub fn running(&self) -> bool {
        self.running
    }

    /// The master's position in beats, as of the last tick.
    pub fn beat(&self) -> f64 {
        self.ticks as f64 / PPQN as f64
    }

    /// The master's tempo, once a few ticks have come in (clock runs while stopped too, so the
    /// tempo is known before Start).
    pub fn bpm(&self) -> Option<f64> {
        let p = self.period.filter(|_| self.seen >= 6)?;
        Some(60_000_000.0 / (p * PPQN as f64))
    }

    /// The tempo rounded the way a display shows it (to 0.1 BPM); `None` until known.
    pub fn bpm_display(&self) -> Option<f64> {
        self.bpm().map(|b| (b * 10.0).round() / 10.0)
    }

    /// Feeds one message received at `micros`. Returns what changed for the transport.
    pub fn feed(&mut self, micros: u64, bytes: &[u8]) -> Option<ClockEvent> {
        match *bytes.first()? {
            CLOCK => {
                self.tick(micros);
                None
            }
            START => {
                self.ticks = 0;
                self.running = true;
                Some(ClockEvent::Started { beat: 0.0 })
            }
            CONTINUE => {
                self.running = true;
                Some(ClockEvent::Started { beat: self.beat() })
            }
            STOP => {
                self.running = false;
                Some(ClockEvent::Stopped { beat: self.beat() })
            }
            SONG_POSITION if bytes.len() >= 3 => {
                let sixteenths = (bytes[1] as u64 & 0x7f) | ((bytes[2] as u64 & 0x7f) << 7);
                self.ticks = sixteenths * 6;
                (!self.running).then_some(ClockEvent::Located { beat: self.beat() })
            }
            _ => None,
        }
    }

    fn tick(&mut self, micros: u64) {
        if self.running {
            self.ticks += 1;
        }
        let Some(last) = self.last_tick.replace(micros) else {
            return;
        };
        let dt = micros.saturating_sub(last);
        if dt == 0 || dt > Self::MAX_GAP_US {
            // A pause or a clock that went away: start the estimate over.
            self.period = None;
            self.drift = 0;
            self.seen = 0;
            return;
        }
        let dt = dt as f64;
        self.seen = self.seen.saturating_add(1);
        let Some(p) = self.period else {
            self.period = Some(dt);
            self.fast = dt;
            self.drift = 0;
            return;
        };
        // Two estimates: a slow average evens out the interface's jitter (which goes either
        // way), a quick one notices a real change (which stays on one side). When the quick one
        // has stood more than 4 % off for eight ticks running, the tempo changed: jump to it.
        self.fast += (dt - self.fast) * 0.25;
        let k = if self.seen < 24 {
            // Warming up: an average of what came so far.
            1.0 / self.seen as f64
        } else {
            1.0 / 24.0
        };
        let mut p = p + (dt - p) * k;
        let off = (self.fast - p) / p;
        self.drift = if off.abs() < 0.04 {
            0
        } else if off.signum() as i32 == self.drift.signum() || self.drift == 0 {
            self.drift + off.signum() as i32
        } else {
            off.signum() as i32
        };
        if self.drift.abs() >= 8 {
            p = self.fast;
            self.drift = 0;
        }
        self.period = Some(p);
    }
}

/// Where the clock ticks of a block fall when the studio sends clock: for a block that starts
/// at song beat `from` and plays `beats` beats over `frames` frames, the frame offsets of each
/// tick in it, in order (at most `out.len()`; returns how many). Tempo is taken as steady
/// within the block.
pub fn clock_ticks_in_block(from: f64, beats: f64, frames: usize, out: &mut [usize]) -> usize {
    if beats <= 0.0 || frames == 0 {
        return 0;
    }
    let per = 1.0 / PPQN as f64;
    let first = (from / per - 1e-9).ceil();
    let mut n = 0;
    let mut k = first;
    while n < out.len() {
        let at = k * per;
        if at >= from + beats - 1e-12 {
            break;
        }
        let f = (((at - from) / beats) * frames as f64).round() as usize;
        out[n] = f.min(frames - 1);
        n += 1;
        k += 1.0;
    }
    n
}

/// The Song Position Pointer message for `beat` (rounded down to a 16th).
pub fn song_position(beat: f64) -> [u8; 3] {
    let s = ((beat.max(0.0) * 4.0).floor() as u64).min(0x3fff);
    [SONG_POSITION, (s & 0x7f) as u8, (s >> 7) as u8]
}

/// What following MIDI Time Code tells the transport. Times are seconds on the master's
/// timeline, which the caller turns into beats.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TimecodeEvent {
    /// Quarter frames began (or came back) at `seconds`: play from there.
    Started { seconds: f64 },
    /// Quarter frames stopped: the master stopped, at `seconds`.
    Stopped { seconds: f64 },
    /// A full frame while running: the master located to `seconds`.
    Located { seconds: f64 },
    /// Where the master is, once per two-frame cycle while it runs.
    Position { seconds: f64 },
}

/// No quarter frames for this long (microseconds) means the master stopped: a cycle takes
/// 80 ms at 25 fps, 83 ms at 24 fps and 67 ms at 30 fps.
pub const TIMECODE_STOP_MICROS: u64 = 300_000;

/// Microseconds since the first call: the clock the timecode follower is fed from.
pub fn monotonic_micros() -> u64 {
    static EPOCH: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    EPOCH
        .get_or_init(std::time::Instant::now)
        .elapsed()
        .as_micros() as u64
}

/// Follows MIDI Time Code from one input: whether the master runs, and where it is. Fed the
/// messages as they arrive (`now` on the caller's clock) and polled for a stop.
#[derive(Debug, Default)]
pub struct TimecodeFollower {
    dec: MtcDecoder,
    running: bool,
    /// Where the master was when its last cycle (or full frame) arrived, and when.
    seconds: f64,
    at: u64,
}

impl TimecodeFollower {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn running(&self) -> bool {
        self.running
    }

    /// Where the master is now: its last position, moved on by the time since it arrived.
    pub fn seconds(&self, now: u64) -> f64 {
        if self.running {
            self.seconds + now.saturating_sub(self.at) as f64 / 1e6
        } else {
            self.seconds
        }
    }

    /// Feeds one message: a quarter frame or a full-frame sysex; others are ignored.
    pub fn feed(&mut self, now: u64, bytes: &[u8]) -> Option<TimecodeEvent> {
        let full = bytes.first() == Some(&0xf0);
        let seconds = self.dec.feed(bytes)?.seconds();
        if full {
            // A locate: while stopped it only sets the position; the quarter frames start it.
            self.seconds = seconds;
            self.at = now;
            return self.running.then_some(TimecodeEvent::Located { seconds });
        }
        self.seconds = seconds;
        self.at = now;
        if !self.running {
            self.running = true;
            return Some(TimecodeEvent::Started { seconds });
        }
        Some(TimecodeEvent::Position { seconds })
    }

    /// Notices that the quarter frames have stopped.
    pub fn poll(&mut self, now: u64) -> Option<TimecodeEvent> {
        if self.running && now.saturating_sub(self.at) > TIMECODE_STOP_MICROS {
            self.running = false;
            return Some(TimecodeEvent::Stopped {
                seconds: self.seconds,
            });
        }
        None
    }
}

/// SMPTE frame rates MTC carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MtcRate {
    Fps24,
    Fps25,
    /// 29.97 drop-frame.
    Fps2997Drop,
    Fps30,
}

impl MtcRate {
    /// The rate as the API names it: "24", "25", "29.97" (drop-frame) or "30".
    pub fn from_name(s: &str) -> Option<Self> {
        match s {
            "24" => Some(Self::Fps24),
            "25" => Some(Self::Fps25),
            "29.97" => Some(Self::Fps2997Drop),
            "30" => Some(Self::Fps30),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Fps24 => "24",
            Self::Fps25 => "25",
            Self::Fps2997Drop => "29.97",
            Self::Fps30 => "30",
        }
    }

    pub(crate) fn code(self) -> u8 {
        match self {
            Self::Fps24 => 0,
            Self::Fps25 => 1,
            Self::Fps2997Drop => 2,
            Self::Fps30 => 3,
        }
    }

    pub(crate) fn from_code(c: u8) -> Self {
        match c & 3 {
            0 => Self::Fps24,
            1 => Self::Fps25,
            2 => Self::Fps2997Drop,
            _ => Self::Fps30,
        }
    }

    /// Frames each second (29.97 for drop-frame).
    pub fn fps(self) -> f64 {
        match self {
            Self::Fps24 => 24.0,
            Self::Fps25 => 25.0,
            Self::Fps2997Drop => 30_000.0 / 1001.0,
            Self::Fps30 => 30.0,
        }
    }

    /// Frame labels each second (30 for drop-frame).
    fn nominal(self) -> u32 {
        match self {
            Self::Fps24 => 24,
            Self::Fps25 => 25,
            Self::Fps2997Drop | Self::Fps30 => 30,
        }
    }
}

/// An SMPTE time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timecode {
    pub hours: u8,
    pub minutes: u8,
    pub seconds: u8,
    pub frames: u8,
    pub rate: MtcRate,
}

impl Timecode {
    /// The timecode of a time in seconds (drop-frame labels skip frames 0 and 1 each minute
    /// except every tenth).
    pub fn from_seconds(secs: f64, rate: MtcRate) -> Self {
        let total = (secs.max(0.0) * rate.fps() + 1e-6).floor() as u64;
        let nominal = rate.nominal() as u64;
        let label = if rate == MtcRate::Fps2997Drop {
            // Frames per 10 minutes at 29.97 drop: 17982; per dropped minute 1798.
            let (ten, rem) = (total / 17_982, total % 17_982);
            let extra = if rem < 2 { 0 } else { 2 * ((rem - 2) / 1798) };
            total + 18 * ten + extra
        } else {
            total
        };
        let frames = label % nominal;
        let s = label / nominal;
        Self {
            hours: ((s / 3600) % 24) as u8,
            minutes: ((s / 60) % 60) as u8,
            seconds: (s % 60) as u8,
            frames: frames as u8,
            rate,
        }
    }

    /// Seconds from 00:00:00:00.
    pub fn seconds(&self) -> f64 {
        let nominal = self.rate.nominal() as u64;
        let mins = self.hours as u64 * 60 + self.minutes as u64;
        let label = (mins * 60 + self.seconds as u64) * nominal + self.frames as u64;
        let frames = if self.rate == MtcRate::Fps2997Drop {
            label - 2 * (mins - mins / 10)
        } else {
            label
        };
        frames as f64 / self.rate.fps()
    }

    /// The full-frame sysex (a locate): F0 7F 7F 01 01 hr mn sc fr F7.
    pub fn full_frame(&self) -> [u8; 10] {
        [
            0xf0,
            0x7f,
            0x7f,
            0x01,
            0x01,
            (self.rate.code() << 5) | (self.hours & 0x1f),
            self.minutes,
            self.seconds,
            self.frames,
            0xf7,
        ]
    }
}

/// The eight quarter-frame messages (F1 nn) that carry `tc`, pieces 0..7 in order. Sent over
/// two frames, so the receiver sees `tc` complete as the next frame but one begins.
pub fn mtc_quarter_frames(tc: &Timecode) -> [[u8; 2]; 8] {
    let hr = (tc.rate.code() << 1) | (tc.hours >> 4 & 1);
    let parts = [
        tc.frames & 0xf,
        tc.frames >> 4 & 0x1,
        tc.seconds & 0xf,
        tc.seconds >> 4 & 0x3,
        tc.minutes & 0xf,
        tc.minutes >> 4 & 0x3,
        tc.hours & 0xf,
        hr,
    ];
    let mut out = [[0u8; 2]; 8];
    for (i, p) in parts.iter().enumerate() {
        out[i] = [QUARTER_FRAME, ((i as u8) << 4) | (p & 0xf)];
    }
    out
}

/// Reads MTC: quarter frames (a time each two frames, the receiver's clock in between) and
/// full frames (a locate).
#[derive(Debug, Clone, Default)]
pub struct MtcDecoder {
    nibbles: [u8; 8],
    /// Which pieces arrived since piece 0, as bits.
    have: u8,
    last: Option<Timecode>,
}

impl MtcDecoder {
    pub fn new() -> Self {
        Self::default()
    }

    /// The last complete time read.
    pub fn time(&self) -> Option<Timecode> {
        self.last
    }

    /// Feeds one message; returns a time when one became complete (piece 7 of a full set, or a
    /// full-frame sysex). Quarter-frame times are advanced by the two frames they took to send.
    pub fn feed(&mut self, bytes: &[u8]) -> Option<Timecode> {
        match bytes {
            [QUARTER_FRAME, d, ..] => {
                let piece = (d >> 4) & 7;
                if piece == 0 {
                    self.have = 0;
                }
                self.nibbles[piece as usize] = d & 0xf;
                self.have |= 1 << piece;
                if piece != 7 || self.have != 0xff {
                    return None;
                }
                let n = &self.nibbles;
                let rate = MtcRate::from_code(n[7] >> 1);
                let tc = Timecode {
                    frames: n[0] | (n[1] & 1) << 4,
                    seconds: n[2] | (n[3] & 3) << 4,
                    minutes: n[4] | (n[5] & 3) << 4,
                    hours: n[6] | (n[7] & 1) << 4,
                    rate,
                };
                // The set started being sent two frames ago.
                let now = Timecode::from_seconds(tc.seconds() + 2.0 / rate.fps(), rate);
                self.last = Some(now);
                self.last
            }
            [0xf0, 0x7f, _, 0x01, 0x01, hr, mn, sc, fr, ..] => {
                let tc = Timecode {
                    hours: hr & 0x1f,
                    minutes: *mn,
                    seconds: *sc,
                    frames: *fr,
                    rate: MtcRate::from_code(hr >> 5),
                };
                self.have = 0;
                self.last = Some(tc);
                self.last
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tiny deterministic noise source (xorshift), so jitter tests repeat exactly.
    struct Noise(u64);
    impl Noise {
        /// Uniform in -1..1.
        fn next(&mut self) -> f64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 % 2_000_001) as f64 / 1_000_000.0 - 1.0
        }
    }

    fn tick_us(bpm: f64) -> f64 {
        60_000_000.0 / (bpm * PPQN as f64)
    }

    /// Feeds `beats` beats of clock at `bpm` from `t0`, each tick off by up to `jitter_us`.
    fn feed_clock(
        f: &mut ClockFollower,
        t0: f64,
        bpm: f64,
        beats: u32,
        jitter_us: f64,
        noise: &mut Noise,
    ) -> f64 {
        let mut t = t0;
        for _ in 0..beats * PPQN {
            t += tick_us(bpm);
            let at = (t + noise.next() * jitter_us).max(0.0) as u64;
            f.feed(at, &[CLOCK]);
        }
        t
    }

    #[test]
    fn steady_clock_gives_the_tempo_and_transport_messages_move_it() {
        let mut f = ClockFollower::new();
        let mut n = Noise(1);
        assert_eq!(f.bpm(), None);
        let t = feed_clock(&mut f, 0.0, 120.0, 2, 0.0, &mut n);
        assert!((f.bpm().unwrap() - 120.0).abs() < 0.01);
        assert!(!f.running());
        assert_eq!(f.beat(), 0.0, "the position only moves while running");
        assert_eq!(
            f.feed(t as u64, &[START]),
            Some(ClockEvent::Started { beat: 0.0 })
        );
        let t = feed_clock(&mut f, t, 120.0, 4, 0.0, &mut n);
        assert_eq!(f.beat(), 4.0);
        assert_eq!(
            f.feed(t as u64, &[STOP]),
            Some(ClockEvent::Stopped { beat: 4.0 })
        );
        // Locate to bar 3 (beat 8 = 32 sixteenths), then continue from there.
        assert_eq!(
            f.feed(t as u64, &song_position(8.0)),
            Some(ClockEvent::Located { beat: 8.0 })
        );
        assert_eq!(
            f.feed(t as u64, &[CONTINUE]),
            Some(ClockEvent::Started { beat: 8.0 })
        );
        feed_clock(&mut f, t, 120.0, 1, 0.0, &mut n);
        assert_eq!(f.beat(), 9.0);
    }

    #[test]
    fn jitter_does_not_wobble_the_tempo() {
        // A USB interface stamping ticks up to ±1 ms off (a tick is ~20.8 ms at 120 BPM).
        let mut f = ClockFollower::new();
        let mut n = Noise(42);
        let mut t = feed_clock(&mut f, 0.0, 120.0, 4, 1_000.0, &mut n);
        let (mut lo, mut hi) = (f64::MAX, f64::MIN);
        for _ in 0..16 {
            t = feed_clock(&mut f, t, 120.0, 1, 1_000.0, &mut n);
            let b = f.bpm().unwrap();
            lo = lo.min(b);
            hi = hi.max(b);
        }
        assert!(
            lo > 119.0 && hi < 121.0,
            "tempo wandered {lo:.2}..{hi:.2} BPM"
        );
        // And the displayed tempo holds still to within 0.5 BPM over the last beats.
        assert!(hi - lo < 1.0, "{lo:.2}..{hi:.2}");
    }

    #[test]
    fn a_tempo_change_is_followed_within_two_beats() {
        let mut f = ClockFollower::new();
        let mut n = Noise(7);
        let t = feed_clock(&mut f, 0.0, 120.0, 8, 500.0, &mut n);
        assert!((f.bpm().unwrap() - 120.0).abs() < 1.0);
        feed_clock(&mut f, t, 90.0, 2, 500.0, &mut n);
        let b = f.bpm().unwrap();
        assert!((b - 90.0).abs() < 1.5, "after two beats at 90: {b:.2}");
    }

    #[test]
    fn a_pause_in_the_clock_starts_the_estimate_over() {
        let mut f = ClockFollower::new();
        let mut n = Noise(3);
        let t = feed_clock(&mut f, 0.0, 120.0, 2, 0.0, &mut n);
        // One second without clock, then 140: no average of the gap.
        let t = feed_clock(&mut f, t + 1_000_000.0, 140.0, 1, 0.0, &mut n);
        let _ = t;
        assert!((f.bpm().unwrap() - 140.0).abs() < 0.1);
    }

    #[test]
    fn sent_clock_ticks_fall_on_the_right_frames() {
        let mut out = [0usize; 64];
        // 120 BPM at 48 kHz: a beat is 24000 frames, a tick 1000. A 1024-frame block from 0
        // holds the ticks at 0 and 1000.
        let beats = 1024.0 / 24_000.0;
        assert_eq!(clock_ticks_in_block(0.0, beats, 1024, &mut out), 2);
        assert_eq!(&out[..2], &[0, 1000]);
        // The next block (from frame 1024) starts past a tick: the first is at frame 2000.
        let n = clock_ticks_in_block(beats, beats, 1024, &mut out);
        assert_eq!(&out[..n], &[976]);
        // Over many blocks, exactly 24 ticks a beat, never two on one tick.
        let mut total = 0;
        let mut from = 0.0;
        for _ in 0..(24_000 * 4 / 256) {
            let b = 256.0 / 24_000.0;
            total += clock_ticks_in_block(from, b, 256, &mut out);
            from += b;
        }
        assert_eq!(total, 96);
    }

    #[test]
    fn song_position_is_in_sixteenths() {
        assert_eq!(song_position(0.0), [0xf2, 0, 0]);
        assert_eq!(song_position(8.0), [0xf2, 32, 0]);
        assert_eq!(song_position(64.0), [0xf2, 0, 2]);
    }

    #[test]
    fn a_follower_starts_on_quarter_frames_and_stops_when_they_stop() {
        let mut f = TimecodeFollower::new();
        let mut now = 0u64;
        let mut events = Vec::new();
        // Two cycles of quarter frames, 40 ms apart (a piece each 10 ms at 25 fps).
        for cycle in 0..2 {
            let next = Timecode::from_seconds(10.0 + cycle as f64 * 0.08, MtcRate::Fps25);
            for q in mtc_quarter_frames(&next) {
                now += 10_000;
                events.extend(f.feed(now, &q));
            }
        }
        assert!(f.running());
        assert!(
            matches!(events[0], TimecodeEvent::Started { seconds } if (seconds - 10.08).abs() < 0.05),
            "{events:?}"
        );
        assert!(matches!(events[1], TimecodeEvent::Position { .. }));
        // Silence for longer than the stop window: stopped, where it last was.
        assert_eq!(f.poll(now + 100_000), None);
        let stopped = f.poll(now + TIMECODE_STOP_MICROS + 1);
        assert!(
            matches!(stopped, Some(TimecodeEvent::Stopped { .. })),
            "{stopped:?}"
        );
        assert!(!f.running());
    }

    #[test]
    fn a_full_frame_locates_only_while_running() {
        let mut f = TimecodeFollower::new();
        let at = |s: f64| Timecode::from_seconds(s, MtcRate::Fps30).full_frame();
        // Stopped: a full frame sets the position and starts nothing.
        assert_eq!(f.feed(0, &at(5.0)), None);
        assert!(!f.running());
        assert!((f.seconds(0) - 5.0).abs() < 1e-9);
        // Running (quarter frames), then a full frame elsewhere: a locate.
        for q in mtc_quarter_frames(&Timecode::from_seconds(5.0, MtcRate::Fps30)) {
            f.feed(1_000, &q);
        }
        assert!(f.running());
        assert_eq!(
            f.feed(2_000, &at(60.0)),
            Some(TimecodeEvent::Located { seconds: 60.0 })
        );
    }

    #[test]
    fn mtc_quarter_frames_round_trip_at_every_rate() {
        for rate in [
            MtcRate::Fps24,
            MtcRate::Fps25,
            MtcRate::Fps2997Drop,
            MtcRate::Fps30,
        ] {
            let tc = Timecode {
                hours: 1,
                minutes: 23,
                seconds: 45,
                frames: 12,
                rate,
            };
            let mut d = MtcDecoder::new();
            let mut got = None;
            for q in mtc_quarter_frames(&tc) {
                got = d.feed(&q).or(got);
            }
            let got = got.expect("a full set decodes");
            // Two frames on: the time when the last piece arrives.
            let want = Timecode::from_seconds(tc.seconds() + 2.0 / rate.fps(), rate);
            assert_eq!(got, want, "{rate:?}");
            // A full frame is a locate, read as is.
            assert_eq!(d.feed(&tc.full_frame()), Some(tc));
        }
    }

    #[test]
    fn a_partial_set_reads_nothing() {
        let tc = Timecode::from_seconds(10.0, MtcRate::Fps25);
        let q = mtc_quarter_frames(&tc);
        let mut d = MtcDecoder::new();
        // Joined mid-way: pieces 4..7 alone are not a time.
        for m in &q[4..] {
            assert_eq!(d.feed(m), None);
        }
        for m in &q {
            d.feed(m);
        }
        assert!(d.time().is_some());
    }

    #[test]
    fn drop_frame_labels_skip_and_come_back() {
        let r = MtcRate::Fps2997Drop;
        // One minute in: frames ;00 and ;01 do not exist, so the label is 00:01:00;02.
        let tc = Timecode::from_seconds(60.0 * 1001.0 / 1000.0, r);
        assert_eq!((tc.minutes, tc.seconds, tc.frames), (1, 0, 2));
        // Ten minutes in nothing is dropped.
        let tc = Timecode::from_seconds(17_982.0 / r.fps() + 1e-4, r);
        assert_eq!((tc.minutes, tc.seconds, tc.frames), (10, 0, 0));
        // And labels go back to the same seconds.
        for s in [0.0, 59.9, 61.3, 599.0, 3601.7] {
            let tc = Timecode::from_seconds(s, r);
            assert!(
                (tc.seconds() - s).abs() < 1.0 / r.fps() + 1e-9,
                "{s}: {tc:?}"
            );
        }
    }
}
