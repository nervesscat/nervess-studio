//! `synth.drummachine`'s patterns: the text they are stored in, and the timeline that says which
//! pad hits when.
//!
//! # Pattern text (`pattern.A` .. `pattern.H`)
//!
//! Lines, separated by newlines or `;`. A line `<pad>:<steps>` programs pad 1..16 (`p3:` works
//! too), one character per step:
//!
//! | char | step |
//! | --- | --- |
//! | `.` `-` `_` | rest |
//! | `x` | hit |
//! | `X` | accented hit |
//! | `f` | flam (a soft grace hit, then the hit) |
//! | `F` | accented flam |
//! | `r` | ratchet (two quick hits in the step) |
//! | `R` | accented ratchet |
//! | `1`..`9` | hit with a probability of 10..90 % |
//!
//! Spaces and `|` inside the steps are ignored, so `x... x... x... x...` reads by beat. A line
//! `<pad>%:<chars>` sets per-step probabilities for that pad's hits of any kind: `0`..`9` =
//! 0..90 %, `.` `-` `_` = leave it (100 %). Any other line holds settings, `key=value` separated
//! by spaces: `length=1..64` steps (default: the longest pad line, else 16), `rate=1/8`, `1/8t`,
//! `1/16` (default), `1/16t`, `1/32` or `1/32t`, `swing=50..75` (% of a step pair the first step
//! takes; 50 = straight, delays every second step), `accent=0..100` (how much louder an accent
//! is: 100 = twice as loud, default 50) and `flam=1..100` (ms between a flam's two hits, default
//! 20) and `humanize=0..100` (how far hits drift from the grid and how much their velocity
//! varies, in a fixed pattern of its own: the same text always plays the same). Example: `length=16 swing=56; 1:x...x...x...x...; 3:....X.......X...; 7:x.x.x.x.x.x.x.x5`.
//!
//! # Chain (`chain`)
//!
//! Pattern names played in order and looped, separated by spaces or commas: `A A B C`, or `A*3 B`
//! for repeats; `1`..`8` work for `A`..`H`. Empty: the `pattern` parameter's pattern loops.

use std::fmt::Write;

pub const PADS: usize = 16;
pub const MAX_STEPS: usize = 64;
pub const PATTERNS: usize = 8;
pub const MAX_CHAIN: usize = 64;
/// Pattern names, by index.
pub const NAMES: [char; PATTERNS] = ['A', 'B', 'C', 'D', 'E', 'F', 'G', 'H'];
/// Velocity of a plain sequenced hit (MIDI 100); an accent plays at full velocity.
pub const HIT_VELOCITY: f32 = 100.0 / 127.0;
/// A flam's grace hit, relative to its main hit's velocity.
pub const GRACE: f32 = 0.5;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Hit {
    #[default]
    Off,
    Hit,
    Accent,
    Flam,
    AccentFlam,
    Ratchet,
    AccentRatchet,
}

impl Hit {
    pub fn accent(self) -> bool {
        matches!(self, Hit::Accent | Hit::AccentFlam | Hit::AccentRatchet)
    }
    pub fn flam(self) -> bool {
        matches!(self, Hit::Flam | Hit::AccentFlam)
    }
    pub fn ratchet(self) -> bool {
        matches!(self, Hit::Ratchet | Hit::AccentRatchet)
    }
    fn char(self) -> char {
        match self {
            Hit::Off => '.',
            Hit::Hit => 'x',
            Hit::Accent => 'X',
            Hit::Flam => 'f',
            Hit::AccentFlam => 'F',
            Hit::Ratchet => 'r',
            Hit::AccentRatchet => 'R',
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Step {
    pub hit: Hit,
    /// Chance it plays, 0..=100 %.
    pub prob: u8,
}

impl Default for Step {
    fn default() -> Self {
        Self {
            hit: Hit::Off,
            prob: 100,
        }
    }
}

/// Step rates, by their text.
pub const RATES: [(&str, f64); 6] = [
    ("1/8", 0.5),
    ("1/8t", 1.0 / 3.0),
    ("1/16", 0.25),
    ("1/16t", 1.0 / 6.0),
    ("1/32", 0.125),
    ("1/32t", 1.0 / 12.0),
];
const DEFAULT_RATE: usize = 2;

#[derive(Debug, Clone, PartialEq)]
pub struct Pattern {
    /// Per pad, per step.
    pub steps: [[Step; MAX_STEPS]; PADS],
    /// Steps it plays before it repeats or the chain moves on, 1..=64.
    pub length: usize,
    /// Index into [`RATES`].
    pub rate: usize,
    /// 0.5..=0.75: how much of a pair of steps the first takes.
    pub swing: f32,
    /// 0..=1: an accent's extra gain (1 = twice as loud).
    pub accent: f32,
    pub flam_ms: f32,
    /// 0..=1: how far hits drift off the grid and vary in velocity (0 = exact).
    pub humanize: f32,
}

impl Default for Pattern {
    fn default() -> Self {
        Self {
            steps: [[Step::default(); MAX_STEPS]; PADS],
            length: 16,
            rate: DEFAULT_RATE,
            swing: 0.5,
            accent: 0.5,
            flam_ms: 20.0,
            humanize: 0.0,
        }
    }
}

impl Pattern {
    /// One step's length in beats.
    pub fn step_beats(&self) -> f64 {
        RATES[self.rate].1
    }

    /// The whole pattern's length in beats.
    pub fn beats(&self) -> f64 {
        self.length as f64 * self.step_beats()
    }

    /// Whether any step plays at all.
    pub fn has_hits(&self) -> bool {
        self.steps.iter().any(|p| {
            p[..self.length]
                .iter()
                .any(|s| s.hit != Hit::Off && s.prob > 0)
        })
    }

    /// How many hits each pad has (steps that may play), for summaries.
    pub fn hits(&self, pad: usize) -> usize {
        self.steps[pad][..self.length]
            .iter()
            .filter(|s| s.hit != Hit::Off && s.prob > 0)
            .count()
    }
}

fn pad_of(s: &str) -> Option<usize> {
    let s = s.trim();
    let s = s
        .strip_prefix('p')
        .or_else(|| s.strip_prefix('P'))
        .unwrap_or(s);
    let n: usize = s.parse().ok()?;
    (1..=PADS).contains(&n).then_some(n - 1)
}

fn skip(c: char) -> bool {
    c.is_whitespace() || c == '|'
}

/// Reads pattern text (see the module docs). An error names the line and what is wrong.
pub fn parse(text: &str) -> Result<Pattern, String> {
    let mut p = Pattern::default();
    let mut length = None;
    let mut longest = 0;
    let mut probs: Vec<(usize, &str)> = Vec::new();
    for line in text.split(['\n', ';']) {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((head, steps)) = line.split_once(':') {
            if let Some(pad) = head.trim().strip_suffix('%').and_then(pad_of) {
                probs.push((pad, steps));
                continue;
            }
            if let Some(pad) = pad_of(head) {
                let mut k = 0;
                for c in steps.chars().filter(|&c| !skip(c)) {
                    if k == MAX_STEPS {
                        return Err(format!("pad {}: more than {MAX_STEPS} steps", pad + 1));
                    }
                    let step = &mut p.steps[pad][k];
                    match c {
                        '.' | '-' | '_' => {}
                        'x' => step.hit = Hit::Hit,
                        'X' => step.hit = Hit::Accent,
                        'f' => step.hit = Hit::Flam,
                        'F' => step.hit = Hit::AccentFlam,
                        'r' => step.hit = Hit::Ratchet,
                        'R' => step.hit = Hit::AccentRatchet,
                        '1'..='9' => {
                            step.hit = Hit::Hit;
                            step.prob = (c as u8 - b'0') * 10;
                        }
                        _ => {
                            return Err(format!(
                                "pad {}: step {} is {c:?}; use . x X f F r R or 1-9",
                                pad + 1,
                                k + 1
                            ))
                        }
                    }
                    k += 1;
                }
                longest = longest.max(k);
                continue;
            }
            return Err(format!(
                "{line:?}: a step line starts with a pad 1..16, like \"3:x...\""
            ));
        }
        for token in line.split_whitespace() {
            let Some((key, value)) = token.split_once('=') else {
                return Err(format!("{token:?}: expected key=value or <pad>:<steps>"));
            };
            let num = || {
                value
                    .trim_end_matches('%')
                    .parse::<f32>()
                    .ok()
                    .filter(|v| v.is_finite())
                    .ok_or_else(|| format!("{key}={value}: not a number"))
            };
            match key.to_ascii_lowercase().as_str() {
                "length" | "len" | "steps" => {
                    let n = num()?;
                    if !(1.0..=MAX_STEPS as f32).contains(&n) || n.fract() != 0.0 {
                        return Err(format!("length={value}: 1..{MAX_STEPS} steps"));
                    }
                    length = Some(n as usize);
                }
                "rate" => {
                    p.rate = RATES
                        .iter()
                        .position(|(r, _)| r.eq_ignore_ascii_case(value))
                        .ok_or_else(|| {
                            format!("rate={value}: one of 1/8 1/8t 1/16 1/16t 1/32 1/32t")
                        })?;
                }
                "swing" => {
                    let s = num()?;
                    if !(50.0..=75.0).contains(&s) {
                        return Err(format!("swing={value}: 50..75 %"));
                    }
                    p.swing = s / 100.0;
                }
                "accent" => {
                    let a = num()?;
                    if !(0.0..=100.0).contains(&a) {
                        return Err(format!("accent={value}: 0..100 %"));
                    }
                    p.accent = a / 100.0;
                }
                "flam" => {
                    let f = num()?;
                    if !(1.0..=100.0).contains(&f) {
                        return Err(format!("flam={value}: 1..100 ms"));
                    }
                    p.flam_ms = f;
                }
                "humanize" => {
                    let h = num()?;
                    if !(0.0..=100.0).contains(&h) {
                        return Err(format!("humanize={value}: 0..100 %"));
                    }
                    p.humanize = h / 100.0;
                }
                _ => {
                    return Err(format!(
                        "{key}: settings are length, rate, swing, accent, flam and humanize"
                    ))
                }
            }
        }
    }
    for (pad, chars) in probs {
        for (k, c) in chars.chars().filter(|&c| !skip(c)).enumerate() {
            if k == MAX_STEPS {
                return Err(format!("pad {} %: more than {MAX_STEPS} steps", pad + 1));
            }
            match c {
                '.' | '-' | '_' => {}
                '0'..='9' => p.steps[pad][k].prob = (c as u8 - b'0') * 10,
                _ => {
                    return Err(format!(
                        "pad {} %: step {} is {c:?}; use 0-9 (x10 %) or .",
                        pad + 1,
                        k + 1
                    ))
                }
            }
        }
    }
    p.length = length.unwrap_or(if longest == 0 { 16 } else { longest });
    Ok(p)
}

/// Writes a pattern back as text [`parse`] reads: settings first, then one line per pad that
/// plays, and a `%` line where steps have probabilities that the step characters cannot say.
pub fn format(p: &Pattern) -> String {
    let mut out = format!(
        "length={} rate={} swing={} accent={} flam={}",
        p.length,
        RATES[p.rate].0,
        (p.swing * 100.0).round(),
        (p.accent * 100.0).round(),
        p.flam_ms.round()
    );
    if p.humanize > 0.0 {
        let _ = write!(out, " humanize={}", (p.humanize * 100.0).round());
    }
    for pad in 0..PADS {
        let steps = &p.steps[pad][..p.length];
        if steps.iter().all(|s| s.hit == Hit::Off) {
            continue;
        }
        let short = |s: &Step| s.hit == Hit::Hit && s.prob % 10 == 0 && (10..=90).contains(&s.prob);
        let mut line = String::new();
        let mut extra = false;
        for s in steps {
            if short(s) {
                line.push((b'0' + s.prob / 10) as char);
            } else {
                line.push(s.hit.char());
                extra |= s.hit != Hit::Off && s.prob < 100;
            }
        }
        let _ = write!(out, "\n{}:{line}", pad + 1);
        if extra {
            let probs: String = steps
                .iter()
                .map(|s| {
                    if s.hit != Hit::Off && s.prob < 100 && !short(s) {
                        (b'0' + (s.prob / 10).min(9)) as char
                    } else {
                        '.'
                    }
                })
                .collect();
            let _ = write!(out, "\n{}%:{probs}", pad + 1);
        }
    }
    out
}

/// Reads a chain (see the module docs) into pattern indices.
pub fn parse_chain(text: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    for token in text.split(|c: char| c.is_whitespace() || c == ',') {
        if token.is_empty() {
            continue;
        }
        let (name, times) = match token.split_once(['*', 'x']) {
            Some((n, t)) => (
                n,
                t.parse::<usize>()
                    .ok()
                    .filter(|t| (1..=MAX_CHAIN).contains(t))
                    .ok_or_else(|| format!("{token:?}: repeat 1..{MAX_CHAIN} times"))?,
            ),
            None => (token, 1),
        };
        let index =
            pattern_index(name).ok_or_else(|| format!("{name:?}: patterns are A..H (or 1..8)"))?;
        for _ in 0..times {
            out.push(index as u8);
        }
    }
    if out.len() > MAX_CHAIN {
        return Err(format!("a chain holds at most {MAX_CHAIN} patterns"));
    }
    Ok(out)
}

/// `A`..`H` (any case) or `1`..`8` → 0..8.
pub fn pattern_index(name: &str) -> Option<usize> {
    let name = name.trim();
    let mut chars = name.chars();
    let (Some(c), None) = (chars.next(), chars.next()) else {
        return None;
    };
    match c.to_ascii_uppercase() {
        'A'..='H' => Some((c.to_ascii_uppercase() as u8 - b'A') as usize),
        '1'..='8' => Some((c as u8 - b'1') as usize),
        _ => None,
    }
}

/// A pad hit the sequencer plays.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Trigger {
    /// When, in beats.
    pub at: f64,
    pub pad: u8,
    pub velocity: f32,
    /// Extra gain (an accent's).
    pub gain: f32,
}

/// A deterministic coin for a step: the same step of the same pass always lands the same way.
/// A hash of one hit's place in the song, `salt` picking which of its random numbers it is.
fn mix(seed: u32, cycle: i64, entry: usize, step: usize, pad: usize, salt: u64) -> u64 {
    let mut x = (seed as u64)
        ^ (cycle as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15)
        ^ ((entry as u64) << 40)
        ^ ((step as u64) << 20)
        ^ (pad as u64)
        ^ salt.wrapping_mul(0xd1b5_4a32_d192_ed03)
        ^ 0x2545_f491_4f6c_dd1d;
    // xorshift64*, a few rounds to mix the inputs.
    for _ in 0..3 {
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        x = x.wrapping_mul(0x2545_f491_4f6c_dd1d);
    }
    x
}

fn chance(seed: u32, cycle: i64, entry: usize, step: usize, pad: usize) -> u32 {
    ((mix(seed, cycle, entry, step, pad, 0) >> 33) % 100) as u32
}

/// A random number in -1..=1 for one hit (`salt` 1 for its timing, 2 for its velocity).
fn unit(seed: u32, cycle: i64, entry: usize, step: usize, pad: usize, salt: u64) -> f64 {
    (mix(seed, cycle, entry, step, pad, salt) >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0
}

/// Calls `out` with every hit whose time is in `[from, to)` beats, in step order (not
/// necessarily time order), for the chain `chain` (pattern indices; empty means
/// `[current]`) looping from beat 0, at `bpm` (for the flam's gap). Does not allocate.
#[allow(clippy::too_many_arguments)]
pub fn triggers(
    patterns: &[Pattern; PATTERNS],
    chain: &[u8],
    current: usize,
    seed: u32,
    bpm: f64,
    from: f64,
    to: f64,
    mut out: impl FnMut(Trigger),
) {
    let single = [current.min(PATTERNS - 1) as u8];
    let chain = if chain.is_empty() { &single[..] } else { chain };
    let total: f64 = chain.iter().map(|&i| patterns[i as usize].beats()).sum();
    if total <= 0.0 || to <= from || !from.is_finite() || !to.is_finite() {
        return;
    }
    // A hit lands at most a step after its step starts (swing up to half a step, a flam up to
    // half a step more), so look back one step.
    let back = RATES[0].1;
    let mut cycle = ((from - back) / total).floor() as i64;
    loop {
        let base = cycle as f64 * total;
        if base >= to {
            return;
        }
        let mut start = base;
        for (e, &pi) in chain.iter().enumerate() {
            let p = &patterns[pi as usize];
            let step = p.step_beats();
            let dur = p.beats();
            if start >= to {
                return;
            }
            if start + dur + step >= from {
                let first = (((from - start) / step).floor() as i64 - 1).max(0) as usize;
                let flam = (p.flam_ms as f64 / 1000.0 * bpm / 60.0).min(0.5 * step);
                for k in first..p.length {
                    let origin = start + k as f64 * step;
                    // A hit can drift a quarter step earlier than its origin, so look that far on.
                    if origin >= to + 0.25 * step {
                        break;
                    }
                    let swing = if k % 2 == 1 {
                        (2.0 * p.swing as f64 - 1.0) * step
                    } else {
                        0.0
                    };
                    let t = origin + swing;
                    for pad in 0..PADS {
                        let s = p.steps[pad][k];
                        if s.hit == Hit::Off {
                            continue;
                        }
                        if s.prob < 100 && chance(seed, cycle, e, k, pad) >= s.prob as u32 {
                            continue;
                        }
                        let (velocity, gain) = if s.hit.accent() {
                            (1.0, 1.0 + p.accent)
                        } else {
                            (HIT_VELOCITY, 1.0)
                        };
                        let (t, velocity) = if p.humanize > 0.0 {
                            let h = p.humanize as f64;
                            let drift = (unit(seed, cycle, e, k, pad, 1) * h * 0.012 * bpm / 60.0)
                                .clamp(-0.25 * step, 0.25 * step);
                            let scale =
                                1.0 + unit(seed, cycle, e, k, pad, 2) as f32 * p.humanize * 0.25;
                            ((t + drift).max(0.0), (velocity * scale).min(1.0))
                        } else {
                            (t, velocity)
                        };
                        let mut emit = |at: f64, velocity: f32| {
                            if at >= from && at < to {
                                out(Trigger {
                                    at,
                                    pad: pad as u8,
                                    velocity,
                                    gain,
                                });
                            }
                        };
                        if s.hit.flam() {
                            emit(t, velocity * GRACE);
                            emit(t + flam, velocity);
                        } else if s.hit.ratchet() {
                            emit(t, velocity);
                            emit(t + 0.5 * step, velocity);
                        } else {
                            emit(t, velocity);
                        }
                    }
                }
            }
            start += dur;
        }
        cycle += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_reads_and_writes_back() {
        let text = "length=16 rate=1/16 swing=56 accent=40 flam=25\n\
                    1:x...x...x...x...\n3:....X.......f...\n7:x.x.x.x.x.x.x.x5";
        let p = parse(text).unwrap();
        assert_eq!(p.length, 16);
        assert_eq!(p.swing, 0.56);
        assert_eq!(p.steps[0][4].hit, Hit::Hit);
        assert_eq!(p.steps[2][4].hit, Hit::Accent);
        assert_eq!(p.steps[2][12].hit, Hit::Flam);
        assert_eq!(p.steps[6][15].prob, 50);
        assert_eq!(parse(&format(&p)).unwrap(), p);
        // `;` separates lines, spaces and bars group steps, `%` lines set probabilities.
        let q = parse("2: x... | X... ; 2%: 5... 0...").unwrap();
        assert_eq!(q.length, 8);
        assert_eq!(q.steps[1][0].prob, 50);
        assert_eq!(q.steps[1][4].prob, 0);
        assert_eq!(q.steps[1][4].hit, Hit::Accent);
        assert_eq!(parse(&format(&q)).unwrap(), q);
    }

    #[test]
    fn bad_text_says_what_is_wrong() {
        for bad in [
            "17:x...",
            "1:xyz",
            "swing=90",
            "length=0",
            "rate=1/4",
            "tempo=120",
            "hello",
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
        assert!(parse(&format!("1:{}", "x".repeat(65))).is_err());
        assert_eq!(parse_chain("A a*2, 3 H").unwrap(), vec![0, 0, 0, 2, 7]);
        assert!(parse_chain("A I").is_err());
        assert!(parse_chain("").unwrap().is_empty());
    }

    fn hits(p: &[Pattern; PATTERNS], chain: &[u8], from: f64, to: f64) -> Vec<Trigger> {
        let mut out = Vec::new();
        triggers(p, chain, 0, 1, 120.0, from, to, |t| out.push(t));
        out.sort_by(|a, b| a.at.total_cmp(&b.at));
        out
    }

    #[test]
    fn a_chain_plays_its_patterns_in_turn_and_loops() {
        let mut p: [Pattern; PATTERNS] = Default::default();
        p[0] = parse("length=4; 1:x...").unwrap();
        p[1] = parse("length=8; 2:x...x...").unwrap();
        let chain = parse_chain("A B").unwrap();
        // A = 1 beat, B = 2 beats: hits at 0 (A), 1 and 2 (B), then the loop at 3.
        let got: Vec<(f64, u8)> = hits(&p, &chain, 0.0, 4.0)
            .iter()
            .map(|t| (t.at, t.pad))
            .collect();
        assert_eq!(got, vec![(0.0, 0), (1.0, 1), (2.0, 1), (3.0, 0)]);
        // Windows that cut across steps see each hit once.
        let n: usize = (0..810)
            .map(|i| hits(&p, &chain, i as f64 * 0.037, (i + 1) as f64 * 0.037).len())
            .sum();
        assert_eq!(n, 30, "beats 0..29.97: one hit per beat");
    }
}
