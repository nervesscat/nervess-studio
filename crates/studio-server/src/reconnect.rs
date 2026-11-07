//! When to reopen the audio output on its own: the device went away (the output said so), a
//! playing engine stopped moving (it stalled), or the studio fell back to the silent clock
//! because no device opened and one may have come back (plugged in, the sound server
//! restarted). Retries back off, so a machine without audio is not probed every tick.

use std::time::{Duration, Instant};

/// Why the output is being reopened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// The output reported its device gone.
    Lost,
    /// Playing, but the position has not moved.
    Stalled,
    /// On the silent clock after a device failed to open: trying the device again.
    Retry,
}

impl Why {
    pub fn describe(self) -> &'static str {
        match self {
            Why::Lost => "the audio device went away; reopening the output",
            Why::Stalled => "audio output stalled; reopening it",
            Why::Retry => "trying the audio device again",
        }
    }
}

/// The first wait after a failed open; doubles with each failure up to [`MAX_WAIT`].
pub const FIRST_WAIT: Duration = Duration::from_secs(2);
pub const MAX_WAIT: Duration = Duration::from_secs(60);

/// The reopen policy's memory: when it last tried and how many tries in a row failed.
#[derive(Debug, Default)]
pub struct Reconnect {
    last: Option<Instant>,
    failures: u32,
}

impl Reconnect {
    pub fn new() -> Self {
        Self::default()
    }

    /// How long to wait after the last try before the next.
    pub fn wait(&self) -> Duration {
        FIRST_WAIT
            .saturating_mul(1u32 << self.failures.min(10))
            .min(MAX_WAIT)
    }

    /// Whether to reopen now, and why. `lost`: the output said its device is gone; `stalled`:
    /// a playing engine stopped moving; `waiting`: on the silent clock after a device failed.
    pub fn check(&mut self, now: Instant, lost: bool, stalled: bool, waiting: bool) -> Option<Why> {
        let why = if lost {
            Why::Lost
        } else if stalled {
            Why::Stalled
        } else if waiting {
            Why::Retry
        } else {
            return None;
        };
        if self
            .last
            .is_some_and(|t| now.duration_since(t) < self.wait())
        {
            return None;
        }
        self.last = Some(now);
        Some(why)
    }

    /// After a reopen: whether a device is playing now. A success resets the back-off.
    pub fn opened(&mut self, on_device: bool) {
        if on_device {
            self.failures = 0;
        } else {
            self.failures = self.failures.saturating_add(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_wrong_means_no_reopen() {
        let mut r = Reconnect::new();
        assert_eq!(r.check(Instant::now(), false, false, false), None);
    }

    #[test]
    fn a_lost_device_reopens_at_once_then_waits() {
        let mut r = Reconnect::new();
        let t = Instant::now();
        assert_eq!(r.check(t, true, false, false), Some(Why::Lost));
        assert_eq!(
            r.check(t + Duration::from_millis(500), true, false, false),
            None
        );
        assert_eq!(
            r.check(t + FIRST_WAIT, true, true, false),
            Some(Why::Lost),
            "lost wins over stalled"
        );
    }

    #[test]
    fn retries_back_off_and_a_success_resets_them() {
        let mut r = Reconnect::new();
        let mut t = Instant::now();
        assert_eq!(r.check(t, false, false, true), Some(Why::Retry));
        let mut waits = Vec::new();
        for _ in 0..8 {
            r.opened(false);
            waits.push(r.wait());
            assert_eq!(r.check(t + r.wait() / 2, false, false, true), None);
            t += r.wait();
            assert_eq!(r.check(t, false, false, true), Some(Why::Retry));
        }
        assert_eq!(waits[0], FIRST_WAIT * 2);
        assert!(waits.windows(2).all(|w| w[1] >= w[0]));
        assert_eq!(*waits.last().unwrap(), MAX_WAIT);
        r.opened(true);
        assert_eq!(r.wait(), FIRST_WAIT);
    }

    #[test]
    fn a_stall_reopens() {
        let mut r = Reconnect::new();
        assert_eq!(
            r.check(Instant::now(), false, true, false),
            Some(Why::Stalled)
        );
    }
}
