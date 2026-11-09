//! What the browser shows about an audio file without anyone tagging it: its tempo (from the
//! name when it says, else from onsets, snapped to a whole number of bars for loops), its key
//! (from the name, else from a chroma profile, only when the sound is clearly tonal), whether
//! it is a loop or a one-shot, and tags from its name and folders.

/// Tempo searched between these.
const MIN_BPM: f64 = 70.0;
const MAX_BPM: f64 = 180.0;
/// Shorter than this is a one-shot; no tempo is estimated.
const MIN_LOOP_SECONDS: f64 = 1.5;
/// Analysis reads at most this much of a file.
pub const MAX_SECONDS: f64 = 30.0;

/// Mono audio for analysis.
pub struct Mono<'a> {
    pub samples: &'a [f32],
    pub rate: f32,
}

/// What [`analyse`] found.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Found {
    pub bpm: Option<f64>,
    pub key: Option<String>,
    pub is_loop: bool,
}

/// Tempo and key of `audio` (the first [`MAX_SECONDS`]), whose whole length is `seconds`;
/// `name` (the file name) wins when it states them.
pub fn analyse(audio: &Mono, seconds: f64, name: &str) -> Found {
    let named_bpm = bpm_in_name(name);
    let bpm = named_bpm.or_else(|| {
        (seconds >= MIN_LOOP_SECONDS)
            .then(|| estimate_bpm(audio, seconds))
            .flatten()
    });
    let is_loop = bpm.is_some_and(|b| {
        let bars = seconds * b / 240.0;
        let beats = seconds * b / 60.0;
        (bars - bars.round()).abs() < 0.03 || (beats >= 2.0 && (beats - beats.round()).abs() < 0.03)
    }) || has_word(name, &["loop", "loops"]);
    let key = key_in_name(name).or_else(|| estimate_key(audio));
    Found { bpm, key, is_loop }
}

fn words(name: &str) -> Vec<String> {
    name.split(|c: char| !c.is_alphanumeric() && c != '#')
        .filter(|w| !w.is_empty())
        .map(String::from)
        .collect()
}

fn has_word(name: &str, any: &[&str]) -> bool {
    words(name)
        .iter()
        .any(|w| any.iter().any(|a| w.eq_ignore_ascii_case(a)))
}

/// "Beat 128 BPM", "loop_90bpm", "140-bpm": a tempo the name states.
pub fn bpm_in_name(name: &str) -> Option<f64> {
    let lower = name.to_lowercase();
    let w = words(&lower);
    for (i, word) in w.iter().enumerate() {
        let num = if let Some(n) = word.strip_suffix("bpm") {
            if n.is_empty() {
                // "128 bpm": the word before.
                i.checked_sub(1).map(|j| w[j].as_str())
            } else {
                Some(n)
            }
        } else {
            None
        };
        if let Some(b) = num.and_then(|n| n.parse::<f64>().ok()) {
            if (40.0..=300.0).contains(&b) {
                return Some(b);
            }
        }
    }
    None
}

const NOTE_NAMES: [&str; 12] = [
    "C", "C#", "D", "Eb", "E", "F", "F#", "G", "Ab", "A", "Bb", "B",
];

/// A key as the browser writes it: "C", "F#m", "Bb".
pub fn key_name(pc: usize, minor: bool) -> String {
    format!("{}{}", NOTE_NAMES[pc % 12], if minor { "m" } else { "" })
}

/// Pitch class and minor-ness of a key name ("Am", "C#", "Eb minor", "F maj").
pub fn parse_key(s: &str) -> Option<(usize, bool)> {
    let s = s.trim();
    let mut chars = s.chars();
    let letter = chars.next()?.to_ascii_uppercase();
    let base = match letter {
        'C' => 0,
        'D' => 2,
        'E' => 4,
        'F' => 5,
        'G' => 7,
        'A' => 9,
        'B' => 11,
        _ => return None,
    };
    let rest: String = chars.collect();
    let (acc, rest) = if let Some(r) = rest.strip_prefix('#') {
        (1, r)
    } else if let Some(r) = rest.strip_prefix('b') {
        (11, r)
    } else {
        (0, rest.as_str())
    };
    let rest = rest.trim().to_lowercase();
    let minor = match rest.as_str() {
        "" | "maj" | "major" => false,
        "m" | "min" | "minor" => true,
        _ => return None,
    };
    Some(((base + acc) % 12, minor))
}

/// A key the name states as a word of its own: "Bass Am 120", "pad_F#min", "Lead C".
/// A lone major letter counts only when the name also has a tempo (so "A Kick" is not A major).
pub fn key_in_name(name: &str) -> Option<String> {
    let w = words(name);
    let has_tempo = bpm_in_name(name).is_some();
    let mut found = None;
    for (i, word) in w.iter().enumerate() {
        // "F minor", "C major" as two words.
        let pair = w.get(i + 1).map(|n| format!("{word} {n}"));
        let candidates = [pair.as_deref(), Some(word.as_str())];
        for c in candidates.into_iter().flatten() {
            let Some((pc, minor)) = parse_key(c) else {
                continue;
            };
            let lone_letter = c.len() <= 2 && !minor && !c.contains(' ');
            if lone_letter && !has_tempo {
                continue;
            }
            // Keep the first; a word must start with an uppercase letter to be a key.
            if c.starts_with(|ch: char| ch.is_ascii_uppercase()) && found.is_none() {
                found = Some(key_name(pc, minor));
            }
        }
    }
    found
}

/// Onset-based tempo in MIN_BPM..MAX_BPM, snapped to a whole number of beats over `seconds`
/// when one is close (loops are cut to bars). `None` with no clear pulse.
pub fn estimate_bpm(audio: &Mono, seconds: f64) -> Option<f64> {
    let rate = audio.rate.max(1.0) as f64;
    let hop = (rate * 0.01).round().max(1.0) as usize;
    let n = audio.samples.len() / hop;
    if n < 64 {
        return None;
    }
    let energy: Vec<f64> = audio
        .samples
        .chunks_exact(hop)
        .map(|c| (c.iter().map(|s| (*s as f64).powi(2)).sum::<f64>() / hop as f64 + 1e-10).log10())
        .collect();
    let mut nov: Vec<f64> = energy.windows(2).map(|w| (w[1] - w[0]).max(0.0)).collect();
    let mean = nov.iter().sum::<f64>() / nov.len() as f64;
    nov.iter_mut().for_each(|x| *x -= mean);
    let e0: f64 = nov.iter().map(|x| x * x).sum();
    if e0 < 1e-6 {
        return None;
    }
    let hop_s = hop as f64 / rate;
    let lo = (60.0 / MAX_BPM / hop_s).floor().max(1.0) as usize;
    let hi = ((60.0 / MIN_BPM / hop_s).ceil() as usize).min(nov.len() / 2);
    if lo >= hi {
        return None;
    }
    let ac = |l: usize| -> f64 {
        if l >= nov.len() {
            return 0.0;
        }
        (0..nov.len() - l).map(|i| nov[i] * nov[i + l]).sum::<f64>() / (nov.len() - l) as f64
            * nov.len() as f64
            / e0
    };
    let scores: Vec<(usize, f64)> = (lo..=hi).map(|l| (l, ac(l) + 0.5 * ac(2 * l))).collect();
    let &(best, score) = scores.iter().max_by(|a, b| a.1.total_cmp(&b.1))?;
    let mean = scores.iter().map(|s| s.1.max(0.0)).sum::<f64>() / scores.len() as f64;
    if score <= 0.0 || (score - mean) / score < 0.3 {
        return None;
    }
    let raw = 60.0 / (best as f64 * hop_s);
    // Whole beats over the file's length: the exact tempo of a loop cut to bars.
    let beats = (seconds * raw / 60.0).round();
    if beats >= 2.0 {
        let exact = beats * 60.0 / seconds;
        if (exact - raw).abs() / raw < 0.04 && (MIN_BPM..=MAX_BPM).contains(&exact) {
            return Some((exact * 100.0).round() / 100.0);
        }
    }
    Some(raw.round())
}

/// Krumhansl-Kessler key profiles.
const MAJOR: [f64; 12] = [
    6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88,
];
const MINOR: [f64; 12] = [
    6.33, 2.68, 3.52, 5.38, 2.60, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17,
];

/// The key of tonal audio from its chroma (pitch classes from C2 to B6), `None` for drums,
/// noise and anything without a clear tonal centre.
pub fn estimate_key(audio: &Mono) -> Option<String> {
    let rate = audio.rate.max(1.0);
    let frame = 4096usize;
    let step = frame * 2;
    let mut chroma = [0f64; 12];
    let mut total = 0f64;
    let mut peak_bin = 0f64;
    let window: Vec<f32> = (0..frame)
        .map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / frame as f32).cos())
        .collect();
    let mut pos = 0;
    let mut frames = 0;
    while pos + frame <= audio.samples.len() && frames < 64 {
        let x = &audio.samples[pos..pos + frame];
        for midi in 36..96u32 {
            let f = 440.0 * 2f32.powf((midi as f32 - 69.0) / 12.0);
            if f > rate * 0.45 {
                break;
            }
            // Goertzel at the note's frequency.
            let w = std::f32::consts::TAU * f / rate;
            let c = 2.0 * w.cos();
            let (mut s1, mut s2) = (0f32, 0f32);
            for (s, win) in x.iter().zip(&window) {
                let s0 = s * win + c * s1 - s2;
                s2 = s1;
                s1 = s0;
            }
            let p = (s1 * s1 + s2 * s2 - c * s1 * s2).max(0.0) as f64;
            chroma[(midi % 12) as usize] += p.sqrt();
            total += p.sqrt();
            peak_bin = peak_bin.max(p.sqrt());
        }
        pos += step;
        frames += 1;
    }
    if total < 1e-3 || frames == 0 {
        return None;
    }
    // A flat chroma (noise, drums) has no key.
    let mean = chroma.iter().sum::<f64>() / 12.0;
    let max = chroma.iter().cloned().fold(0.0, f64::max);
    if max < 1.6 * mean {
        return None;
    }
    let corr = |profile: &[f64; 12], root: usize| -> f64 {
        let pm = profile.iter().sum::<f64>() / 12.0;
        let (mut num, mut a2, mut b2) = (0.0, 0.0, 0.0);
        for i in 0..12 {
            let a = chroma[(i + root) % 12] - mean;
            let b = profile[i] - pm;
            num += a * b;
            a2 += a * a;
            b2 += b * b;
        }
        num / (a2 * b2).sqrt().max(1e-12)
    };
    let mut best = (f64::MIN, 0usize, false);
    for root in 0..12 {
        for (minor, profile) in [(false, &MAJOR), (true, &MINOR)] {
            let r = corr(profile, root);
            if r > best.0 {
                best = (r, root, minor);
            }
        }
    }
    (best.0 > 0.6).then(|| key_name(best.1, best.2))
}

/// A sound's character, for finding similar ones.
#[derive(Debug, Clone, Copy, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub struct Sound {
    /// Zero-crossing rate as a frequency (Hz): low for kicks and subs, high for hats and noise.
    pub brightness_hz: f32,
    /// Milliseconds to the loudest point.
    pub attack_ms: f32,
    /// Loudness of the second half against the first (0 = it dies away, 1 = it sustains).
    pub sustain: f32,
}

/// The [`Sound`] of mono audio.
pub fn sound_of(audio: &Mono) -> Sound {
    let x = audio.samples;
    let rate = audio.rate.max(1.0);
    if x.len() < 2 {
        return Sound::default();
    }
    let crossings = x
        .windows(2)
        .filter(|w| (w[0] >= 0.0) != (w[1] >= 0.0))
        .count();
    let brightness_hz = crossings as f32 / 2.0 / (x.len() as f32 / rate);
    let peak_at = x
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))
        .map_or(0, |(i, _)| i);
    let energy = |s: &[f32]| s.iter().map(|v| v * v).sum::<f32>() / s.len().max(1) as f32;
    let half = x.len() / 2;
    let (a, b) = (energy(&x[..half]), energy(&x[half..]));
    Sound {
        brightness_hz: brightness_hz.round(),
        attack_ms: (peak_at as f32 / rate * 1000.0).round(),
        sustain: if a > 1e-12 {
            ((b / a).sqrt().min(1.0) * 100.0).round() / 100.0
        } else {
            0.0
        },
    }
}

/// Tags from a file's name and the folders above it (inside its place): lowercase words, minus
/// numbers and noise words, plus the instrument family a word implies.
pub fn tags_of(rel_path: &str) -> Vec<String> {
    const SKIP: &[&str] = &[
        "wav", "flac", "aif", "aiff", "mp3", "ogg", "bpm", "the", "and", "of", "a", "samples",
        "sample", "library",
    ];
    const FAMILIES: &[(&[&str], &str)] = &[
        (&["kick", "bd", "kik", "bassdrum"], "kick"),
        (&["snare", "sd", "snr"], "snare"),
        (&["clap", "clp"], "clap"),
        (&["hat", "hihat", "hh", "hats", "chh", "ohh"], "hat"),
        (&["tom", "toms"], "tom"),
        (&["crash", "ride", "cymbal", "cym"], "cymbal"),
        (
            &[
                "perc",
                "conga",
                "bongo",
                "shaker",
                "tamb",
                "tambourine",
                "cowbell",
                "clave",
            ],
            "percussion",
        ),
        (&["riser", "uplifter", "sweep", "build"], "riser"),
        (&["impact", "boom", "hit"], "impact"),
        (&["fx", "sfx"], "fx"),
        (&["bass", "sub", "808"], "bass"),
        (&["vox", "vocal", "voice", "choir"], "vocal"),
        (&["pad", "pads"], "pad"),
        (&["lead", "leads"], "lead"),
        (&["chord", "chords", "stab", "stabs"], "chord"),
        (&["loop", "loops", "beat", "break"], "loop"),
    ];
    let mut out: Vec<String> = Vec::new();
    let mut add = |t: &str| {
        if !out.iter().any(|o| o == t) {
            out.push(t.to_string());
        }
    };
    let stem = rel_path.rsplit_once('.').map_or(rel_path, |(s, _)| s);
    for word in stem
        .split(|c: char| !c.is_alphanumeric() && c != '-')
        .map(|w| w.trim_matches('-').to_lowercase())
        .filter(|w| w.len() > 1 && !w.chars().all(|c| c.is_ascii_digit()))
    {
        // Tempos, and keys ("am", "f#m", "eb"): those are columns of their own.
        if SKIP.contains(&word.as_str())
            || word.ends_with("bpm")
            || (word.len() <= 4 && parse_key(&word).is_some())
        {
            continue;
        }
        let word = match word.as_str() {
            "loops" => "loop".to_string(),
            _ => word,
        };
        for (words, family) in FAMILIES {
            if words.contains(&word.as_str()) {
                add(family);
            }
        }
        if word.chars().any(|c| c.is_alphabetic()) && word.len() <= 24 {
            add(&word);
        }
    }
    out.truncate(24);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clicks(bpm: f64, seconds: f64) -> Vec<f32> {
        let rate = 48_000.0;
        let n = (seconds * rate) as usize;
        let period = 60.0 / bpm * rate;
        let mut v = vec![0.0f32; n];
        let mut seed = 7u32;
        let mut k = 0.0;
        while (k as usize) < n {
            for j in 0..2000.min(n - k as usize) {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let noise = (seed >> 9) as f32 / (1 << 23) as f32 - 1.0;
                v[k as usize + j] = noise * (-(j as f32) / 300.0).exp();
            }
            k += period;
        }
        v
    }

    #[test]
    fn finds_the_tempo_of_a_loop_and_snaps_it_to_its_bars() {
        let seconds = 8.0 * 60.0 / 126.0; // two bars at 126
        let v = clicks(126.0, seconds);
        let bpm = estimate_bpm(
            &Mono {
                samples: &v,
                rate: 48_000.0,
            },
            seconds,
        )
        .unwrap();
        assert!((bpm - 126.0).abs() < 0.05, "{bpm}");
        let f = analyse(
            &Mono {
                samples: &v,
                rate: 48_000.0,
            },
            seconds,
            "groove.wav",
        );
        assert!(f.is_loop);
        assert_eq!(f.key, None, "clicks have no key");
    }

    #[test]
    fn finds_a_minor_chord_key() {
        let rate = 48_000.0;
        // A minor triad with its fifth and octave: A2, C3, E3, A3.
        let v: Vec<f32> = (0..48_000)
            .map(|i| {
                let t = i as f32 / rate;
                [110.0f32, 130.81, 164.81, 220.0, 329.63]
                    .iter()
                    .map(|f| (std::f32::consts::TAU * f * t).sin() * 0.2)
                    .sum()
            })
            .collect();
        assert_eq!(
            estimate_key(&Mono { samples: &v, rate }).as_deref(),
            Some("Am")
        );
    }

    #[test]
    fn reads_tempo_key_and_tags_from_names() {
        assert_eq!(bpm_in_name("House Beat 124 BPM.flac"), Some(124.0));
        assert_eq!(bpm_in_name("loop_90bpm_dusty.wav"), Some(90.0));
        assert_eq!(bpm_in_name("Kick 01.wav"), None);
        assert_eq!(
            key_in_name("Acid Line 128 BPM Am.flac").as_deref(),
            Some("Am")
        );
        assert_eq!(key_in_name("pad_F#min_long.wav").as_deref(), Some("F#m"));
        assert_eq!(key_in_name("Strings Eb major.wav").as_deref(), Some("Eb"));
        assert_eq!(key_in_name("A Kick.wav"), None);
        assert_eq!(key_in_name("Bass C 120bpm.wav").as_deref(), Some("C"));
        let t = tags_of("Drums/909 House/01 Kick.flac");
        assert!(
            t.contains(&"kick".to_string()) && t.contains(&"house".to_string()),
            "{t:?}"
        );
        assert!(tags_of("Loops/Trap 140 BPM.wav").contains(&"loop".to_string()));
        let t = tags_of("Loops/Music/101 Bassline 120 BPM Em.flac");
        assert!(
            !t.contains(&"em".to_string()) && !t.contains(&"loops".to_string()),
            "{t:?}"
        );
        assert!(!tags_of("808 Kick.wav").contains(&"bass".to_string()));
        assert_eq!(parse_key("Bbm"), Some((10, true)));
    }
}
