//! Lookahead brickwall limiter for the master bus. The signal is delayed by the lookahead
//! while the gain needed for each upcoming peak is held over the window and ramped in by a
//! box filter of the same length, so the gain is down before the peak arrives. A soft clip
//! mode trades transparency for loud, crunchy density.

use studio_device::{db_to_gain, DeviceInfo, DeviceRole, Effect, ParamInfo, Preset, Unit};

const MODES: &[&str] = &["Limit", "Soft Clip"];
const MAX_LOOKAHEAD_MS: f32 = 5.0;

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "fx.limiter",
    name: "Limiter",
    role: DeviceRole::Effect,
    category: "Dynamics",
    description: "Transparent lookahead brickwall limiter for the master, with a soft clip mode for loud, dense mixes.",
    params: &[
        ParamInfo::new("input", "Input", 0.0, 24.0, 0.0, Unit::Db).group("Limiter"),
        ParamInfo::new("ceiling", "Ceiling", -12.0, 0.0, -0.3, Unit::Db).group("Limiter"),
        ParamInfo::new("release", "Release", 1.0, 1000.0, 100.0, Unit::Ms).group("Limiter"),
        ParamInfo::new("lookahead", "Lookahead", 0.5, MAX_LOOKAHEAD_MS, 1.5, Unit::Ms)
            .group("Limiter"),
        ParamInfo::new("link", "Stereo Link", 0.0, 1.0, 1.0, Unit::Normal).group("Limiter"),
        ParamInfo::choice("mode", "Mode", MODES, 0).group("Limiter"),
    ],
};

static PRESETS: &[Preset] = &[
    Preset {
        name: "Transparent Master",
        tags: &["master", "transparent", "safe"],
        params: &[
            ("input", 2.0),
            ("ceiling", -0.3),
            ("release", 150.0),
            ("lookahead", 2.0),
        ],
    },
    Preset {
        name: "Loud Master",
        tags: &["master", "loud", "modern"],
        params: &[
            ("input", 6.0),
            ("ceiling", -0.3),
            ("release", 60.0),
            ("lookahead", 1.5),
        ],
    },
    Preset {
        name: "Streaming -1 dB",
        tags: &["master", "streaming", "transparent"],
        params: &[
            ("input", 3.0),
            ("ceiling", -1.0),
            ("release", 120.0),
            ("lookahead", 2.5),
        ],
    },
    Preset {
        name: "Peak Catcher",
        tags: &["bus", "drums", "safe", "transparent"],
        params: &[
            ("input", 0.0),
            ("ceiling", -1.0),
            ("release", 20.0),
            ("lookahead", 0.5),
        ],
    },
    Preset {
        name: "Brickwall Safety",
        tags: &["master", "safe", "transparent"],
        params: &[("input", 0.0), ("ceiling", -0.1), ("release", 250.0)],
    },
    Preset {
        name: "Soft Clip Loud",
        tags: &["master", "loud", "clipper", "drums"],
        params: &[("mode", 1.0), ("input", 4.0), ("ceiling", -0.3)],
    },
    Preset {
        name: "Club Smash",
        tags: &["loud", "club", "edm", "aggressive"],
        params: &[
            ("input", 10.0),
            ("release", 30.0),
            ("link", 0.5),
            ("lookahead", 1.0),
        ],
    },
    Preset {
        name: "Vintage Soft Master",
        tags: &["master", "warm", "vintage"],
        params: &[
            ("mode", 1.0),
            ("input", 2.0),
            ("ceiling", -0.5),
            ("release", 200.0),
        ],
    },
    Preset {
        name: "Vocal Peak Control",
        tags: &["vocal", "transparent", "clean"],
        params: &[
            ("input", 3.0),
            ("ceiling", -6.0),
            ("release", 80.0),
            ("lookahead", 2.0),
        ],
    },
    Preset {
        name: "Wide Bus Limit",
        tags: &["bus", "wide", "loud"],
        params: &[
            ("input", 4.0),
            ("ceiling", -1.0),
            ("release", 50.0),
            ("lookahead", 1.0),
            ("link", 0.0),
        ],
    },
];

/// Sliding-window minimum (monotonic deque in fixed arrays).
struct SlidingMin {
    vals: Vec<f32>,
    idx: Vec<u64>,
    head: usize,
    len: usize,
    window: u64,
    n: u64,
}

impl SlidingMin {
    fn new(capacity: usize) -> Self {
        Self {
            vals: vec![0.0; capacity],
            idx: vec![0; capacity],
            head: 0,
            len: 0,
            window: 1,
            n: 0,
        }
    }

    fn clear(&mut self, window: usize) {
        self.head = 0;
        self.len = 0;
        self.n = 0;
        self.window = window.clamp(1, self.vals.len()) as u64;
    }

    #[inline]
    fn push(&mut self, x: f32) -> f32 {
        let cap = self.vals.len();
        // Drop larger values from the back; they can never be the minimum again.
        while self.len > 0 {
            let back = (self.head + self.len - 1) % cap;
            if self.vals[back] >= x {
                self.len -= 1;
            } else {
                break;
            }
        }
        let slot = (self.head + self.len) % cap;
        self.vals[slot] = x;
        self.idx[slot] = self.n;
        self.len += 1;
        // Drop the front once it leaves the window.
        while self.idx[self.head] + self.window <= self.n {
            self.head = (self.head + 1) % cap;
            self.len -= 1;
        }
        self.n += 1;
        self.vals[self.head]
    }
}

/// Moving average over a fixed number of samples (f64 sum so it does not drift).
struct BoxFilter {
    buf: Vec<f32>,
    pos: usize,
    len: usize,
    sum: f64,
}

impl BoxFilter {
    fn new(capacity: usize) -> Self {
        Self {
            buf: vec![1.0; capacity],
            pos: 0,
            len: 1,
            sum: 1.0,
        }
    }

    fn clear(&mut self, len: usize) {
        self.len = len.clamp(1, self.buf.len());
        self.buf[..self.len].fill(1.0);
        self.pos = 0;
        self.sum = self.len as f64;
    }

    #[inline]
    fn push(&mut self, x: f32) -> f32 {
        self.sum += x as f64 - self.buf[self.pos] as f64;
        self.buf[self.pos] = x;
        self.pos = (self.pos + 1) % self.len;
        (self.sum / self.len as f64) as f32
    }
}

struct Channel {
    delay: Vec<f32>,
    pos: usize,
    hold: SlidingMin,
    ramp: BoxFilter,
    env: f32,
}

impl Channel {
    fn new(capacity: usize) -> Self {
        Self {
            delay: vec![0.0; capacity],
            pos: 0,
            hold: SlidingMin::new(capacity),
            ramp: BoxFilter::new(capacity),
            env: 1.0,
        }
    }

    fn clear(&mut self, lookahead: usize) {
        self.delay.fill(0.0);
        self.pos = 0;
        self.hold.clear(lookahead + 1);
        self.ramp.clear(lookahead);
        self.env = 1.0;
    }

    /// Feeds `x` and the gain it needs; returns the delayed sample with its gain applied.
    #[inline]
    fn tick(&mut self, x: f32, need: f32, lookahead: usize, release: f32) -> f32 {
        let held = self.hold.push(need);
        self.env = if held < self.env {
            held
        } else {
            held + (self.env - held) * release
        };
        let gain = self.ramp.push(self.env);
        let cap = self.delay.len();
        self.delay[self.pos] = x;
        let out = self.delay[(self.pos + cap - lookahead) % cap];
        self.pos = (self.pos + 1) % cap;
        out * gain
    }
}

pub struct Limiter {
    sr: f32,
    input: f32,
    ceiling: f32,
    release_ms: f32,
    lookahead_ms: f32,
    link: f32,
    clip: bool,
    lookahead: usize,
    release: f32,
    ch: [Channel; 2],
}

impl Limiter {
    pub fn new(sample_rate: f32) -> Self {
        let capacity = (MAX_LOOKAHEAD_MS * 0.001 * sample_rate).ceil() as usize + 2;
        let mut l = Self {
            sr: sample_rate,
            input: 1.0,
            ceiling: db_to_gain(-0.3),
            release_ms: 100.0,
            lookahead_ms: 1.5,
            link: 1.0,
            clip: false,
            lookahead: 1,
            release: 0.0,
            ch: [Channel::new(capacity), Channel::new(capacity)],
        };
        l.update_times();
        l.reset();
        l
    }

    fn update_times(&mut self) {
        self.release = (-1.0 / (self.release_ms * 0.001 * self.sr)).exp();
        self.lookahead = ((self.lookahead_ms * 0.001 * self.sr).round() as usize)
            .clamp(1, self.ch[0].delay.len() - 2);
    }
}

impl Effect for Limiter {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_param(&mut self, id: &str, value: f32) {
        match id {
            "input" => self.input = db_to_gain(value.clamp(0.0, 24.0)),
            "ceiling" => self.ceiling = db_to_gain(value.clamp(-12.0, 0.0)),
            "release" => {
                self.release_ms = value.clamp(1.0, 1000.0);
                self.update_times();
            }
            "lookahead" => {
                let before = self.lookahead;
                self.lookahead_ms = value.clamp(0.5, MAX_LOOKAHEAD_MS);
                self.update_times();
                if self.lookahead != before {
                    self.reset();
                }
            }
            "link" => self.link = value.clamp(0.0, 1.0),
            "mode" => self.clip = value >= 0.5,
            _ => {}
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let (c, la, rel, link) = (self.ceiling, self.lookahead, self.release, self.link);
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let (mut xl, mut xr) = (*l * self.input, *r * self.input);
            if self.clip {
                xl = c * (xl / c).tanh();
                xr = c * (xr / c).tanh();
            }
            let both = xl.abs().max(xr.abs()) * link;
            let need = |x: f32| {
                let peak = x.abs().max(both);
                if peak > c {
                    c / peak
                } else {
                    1.0
                }
            };
            let (nl, nr) = (need(xl), need(xr));
            // The final clamp only catches rounding; the gain ramp already did the work.
            *l = self.ch[0].tick(xl, nl, la, rel).clamp(-c, c);
            *r = self.ch[1].tick(xr, nr, la, rel).clamp(-c, c);
        }
    }

    fn reset(&mut self) {
        let la = self.lookahead;
        self.ch.iter_mut().for_each(|c| c.clear(la));
    }

    fn latency(&self) -> usize {
        self.lookahead
    }

    fn presets(&self) -> &'static [Preset] {
        PRESETS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    #[test]
    fn never_exceeds_ceiling_and_delays_by_latency() {
        let mut lim = Limiter::new(SR);
        lim.set_param("input", 12.0);
        lim.set_param("ceiling", -1.0);
        let c = db_to_gain(-1.0);
        // Hot noise with a sudden transient in the middle.
        let mut seed = 1u32;
        let mut noise = || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed as f32 / u32::MAX as f32 * 2.0 - 1.0
        };
        let mut l: Vec<f32> = (0..24_000).map(|_| 0.3 * noise()).collect();
        let mut r: Vec<f32> = (0..24_000).map(|_| 0.3 * noise()).collect();
        l[12_000] = 4.0;
        r[12_001] = -4.0;
        lim.process(&mut l, &mut r);
        let peak = l.iter().chain(r.iter()).fold(0f32, |m, x| m.max(x.abs()));
        assert!(peak <= c + 1e-6, "{peak}");
        // Without the final clamp the gain ramp alone must already hold the ceiling.
        let mut ch = Channel::new(300);
        ch.clear(72);
        let rel = (-1.0f32 / (0.02 * SR)).exp();
        for i in 0..24_000 {
            let x = if i % 5000 == 0 { 8.0 } else { 2.0 * noise() };
            let need = if x.abs() > c { c / x.abs() } else { 1.0 };
            let y = ch.tick(x, need, 72, rel);
            assert!(y.abs() <= c * (1.0 + 1e-5), "{i}: {y}");
        }

        let mut lim = Limiter::new(SR);
        lim.set_param("lookahead", 2.0);
        assert_eq!(lim.latency(), 96);
        let mut l = vec![0.0; 256];
        let mut r = vec![0.0; 256];
        l[10] = 0.5;
        lim.process(&mut l, &mut r);
        assert_eq!(l[10 + 96], 0.5);
        assert_eq!(l.iter().filter(|x| **x != 0.0).count(), 1);
    }

    #[test]
    fn presets_use_real_params_in_range() {
        assert!((6..=32).contains(&PRESETS.len()));
        for p in PRESETS {
            for (id, v) in p.params {
                let info = INFO.params.iter().find(|i| i.id == *id).expect(id);
                assert!((info.min..=info.max).contains(v), "{} {id}", p.name);
            }
        }
    }
}
