//! Amiga / ProTracker-style 8-bit sampler after the Paula chip: four hardware channels (or
//! OctaMED's eight) taken round-robin like a tracker, signed 8-bit samples played back by
//! period (`rate = 3546895 / period`, whole periods only) with no interpolation (the aliasing
//! is the sound), 6-bit channel volume (0..64), hard left/right channel panning (channels 0
//! and 3 left, 1 and 2 right) with a stereo-separation control, the A500's fixed RC low-pass
//! and the switchable LED filter. ProTracker's per-note effects are params, ticking at 50 Hz
//! like the vertical blank: arpeggio (0xy), tone portamento (3xx), vibrato (4xy), volume slide
//! (Axy), finetune (E5x) and sample offset (9xx).
//!
//! The sample comes from the project's `Device::data` (see [`Instrument::set_data`]): `sample`
//! = a WAV path, decoded and converted to 8 bits off the audio thread; its `smpl` chunk gives
//! the root key and loop. Without one, built-in chip loops (square, pulse, saw, triangle,
//! string ensemble, bass, choir, noise snare, kick) play, picked by `wave`.

use std::path::Path;

use studio_device::{db_to_gain, DeviceInfo, DeviceRole, Instrument, ParamInfo, Preset, Unit};
use studio_dsp::paula::{period_for, rate_of};
use studio_dsp::{OnePole, PaulaFilter, TAU};

const WAVES: [&str; 9] = [
    "Square", "Pulse", "Saw", "Triangle", "Strings", "Bass", "Choir", "Snare", "Kick",
];

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "synth.amiga",
    name: "Paula 8-bit Sampler",
    role: DeviceRole::Instrument,
    category: "Sampler",
    description: "Amiga/ProTracker-style 8-bit sampler: data `sample` = a WAV path (else built-in \
                  chip loops), played by period with no interpolation on 4 or 8 hard-panned \
                  channels, 6-bit volume, A500 and LED filters, tracker arpeggio, portamento, \
                  vibrato, volume slide and sample offset.",
    params: &[
        ParamInfo::choice("wave", "Wave", &WAVES, 0).group("Sample"),
        ParamInfo::choice(
            "rate",
            "WAV Rate",
            &["File", "28.6 kHz", "16.6 kHz (C-3)", "8.3 kHz (C-2)"],
            2,
        )
        .group("Sample"),
        ParamInfo::new("tune", "Tune", -24.0, 24.0, 0.0, Unit::Semitones).group("Sample"),
        ParamInfo::new("finetune", "Finetune", -8.0, 7.0, 0.0, Unit::Generic).group("Sample"),
        ParamInfo::new("offset", "Sample Offset", 0.0, 255.0, 0.0, Unit::Generic).group("Sample"),
        ParamInfo::choice("loop_mode", "Loop", &["Sample", "Off", "Custom"], 0).group("Loop"),
        ParamInfo::new("loop_start", "Loop Start", 0.0, 1.0, 0.0, Unit::Normal).group("Loop"),
        ParamInfo::new("loop_len", "Loop Length", 0.0, 1.0, 1.0, Unit::Normal).group("Loop"),
        ParamInfo::choice(
            "voices",
            "Channels",
            &["4 (A500)", "8 (OctaMED)", "1 (Mono)"],
            0,
        )
        .group("Paula"),
        ParamInfo::new(
            "separation",
            "Stereo Separation",
            0.0,
            1.0,
            0.6,
            Unit::Normal,
        )
        .group("Paula"),
        ParamInfo::new("a500_filter", "A500 Low-pass", 0.0, 1.0, 1.0, Unit::Toggle).group("Paula"),
        ParamInfo::new("led_filter", "LED Filter", 0.0, 1.0, 0.0, Unit::Toggle).group("Paula"),
        ParamInfo::new("volume", "Volume", 0.0, 64.0, 64.0, Unit::Generic).group("Volume"),
        ParamInfo::new("velocity", "Velocity", 0.0, 1.0, 0.5, Unit::Normal).group("Volume"),
        ParamInfo::new("vol_slide", "Volume Slide", -15.0, 15.0, 0.0, Unit::Generic)
            .group("Volume"),
        ParamInfo::new("release", "Release", 0.0, 4.0, 0.05, Unit::Seconds).group("Volume"),
        ParamInfo::new("tick_rate", "Tick Rate", 10.0, 200.0, 50.0, Unit::Hz).group("Effects"),
        ParamInfo::new("arp_x", "Arp x", 0.0, 15.0, 0.0, Unit::Semitones).group("Effects"),
        ParamInfo::new("arp_y", "Arp y", 0.0, 15.0, 0.0, Unit::Semitones).group("Effects"),
        ParamInfo::new("arp_speed", "Arp Speed", 1.0, 8.0, 1.0, Unit::Generic).group("Effects"),
        ParamInfo::new("porta", "Portamento", 0.0, 64.0, 0.0, Unit::Generic).group("Effects"),
        ParamInfo::new("vib_speed", "Vibrato Speed", 0.0, 15.0, 0.0, Unit::Generic)
            .group("Effects"),
        ParamInfo::new("vib_depth", "Vibrato Depth", 0.0, 15.0, 0.0, Unit::Generic)
            .group("Effects"),
        ParamInfo::new("gain", "Gain", -48.0, 12.0, -6.0, Unit::Db),
    ],
};

const MAX_VOICES: usize = 8;
const CHUNK: usize = 64;
/// Shortest period allowed (the real DMA stops near 124; lower keeps high notes in tune).
const MIN_PERIOD: f32 = 8.0;
/// A full-scale channel at volume 64 is 1.0; this keeps a four-channel chord (all on one side
/// at zero separation) clear of full scale at the default gain, like the other instruments.
const MIX_HEADROOM: f32 = 0.42;
/// Built-in tonal samples: 32 bytes per cycle, played at middle C at this rate (period 424,
/// as ProTracker's C-2 = 428 is with its 15-cent flat tuning).
const TONE_RATE: f32 = 261.625_58 * 32.0;
/// Built-in drums play at ProTracker's C-3 rate (period 214) on middle C.
const DRUM_RATE: f32 = 16_574.27;
/// The largest WAV file accepted, and the most frames kept.
const MAX_BYTES: u64 = 256 * 1024 * 1024;
const MAX_FRAMES: usize = 1 << 24;
/// ProTracker's vibrato table: half a sine, 0..255.
const VIB_SINE: [u8; 32] = [
    0, 24, 49, 74, 97, 120, 141, 161, 180, 197, 212, 224, 235, 244, 250, 253, 255, 253, 250, 244,
    235, 224, 212, 197, 180, 161, 141, 120, 97, 74, 49, 24,
];

/// Signed 8-bit sample data with its playback rate at the root key and its loop.
#[derive(Debug, Clone, Default)]
struct Sample {
    data: Vec<i8>,
    /// Frames per second the data plays at on `root`.
    rate: f32,
    root: f32,
    /// `[start, end)` in frames.
    lp: Option<(usize, usize)>,
}

/// Rounds a -1..1 sample to signed 8 bits.
fn to_i8(x: f32) -> i8 {
    (x * 127.0).round().clamp(-128.0, 127.0) as i8
}

/// Normalises to a peak of `peak` and converts to 8 bits.
fn pcm8(raw: &[f32], peak: f32) -> Vec<i8> {
    let m = raw.iter().fold(0f32, |m, x| m.max(x.abs())).max(1e-9);
    raw.iter().map(|x| to_i8(x / m * peak)).collect()
}

/// Deterministic noise for the built-in samples.
struct Lcg(u32);

impl Lcg {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 8) as f32 / (1u32 << 23) as f32 - 1.0
    }
}

/// `cycles` of a band-limited additive wave over `len` frames, harmonic `k` weighted `w(k)`.
fn additive(
    out: &mut [f32],
    cycles: usize,
    w: impl Fn(usize) -> f32,
    phase: impl Fn(usize) -> f32,
) {
    let len = out.len();
    let top = (len / 2 - 1) / cycles;
    for k in 1..=top.min(24) {
        let (a, p) = (w(k), phase(k));
        if a == 0.0 {
            continue;
        }
        for (i, s) in out.iter_mut().enumerate() {
            *s += a * (TAU * (k * cycles) as f32 * i as f32 / len as f32 + p).sin();
        }
    }
}

fn builtin(i: usize) -> Sample {
    let looped = |data: Vec<i8>| {
        let n = data.len();
        Sample {
            data,
            rate: TONE_RATE,
            root: 60.0,
            lp: Some((0, n)),
        }
    };
    let mut rng = Lcg(0x5EED_0000 + i as u32);
    match i {
        0 => looped((0..32).map(|n| if n < 16 { 127 } else { -127 }).collect()),
        // 25% pulse, AC-coupled so it carries no DC.
        1 => looped(pcm8(
            &(0..32)
                .map(|n| if n < 8 { 1.0 } else { -1.0 / 3.0 })
                .collect::<Vec<_>>(),
            1.0,
        )),
        2 => looped((0..32).map(|n| (127 - n * 254 / 31) as i8).collect()),
        3 => looped(pcm8(
            &(0..32)
                .map(|n| 1.0 - 4.0 * ((n as f32 + 0.5) / 32.0 - 0.5).abs())
                .collect::<Vec<_>>(),
            1.0,
        )),
        // String ensemble: three detuned saws (63, 64, 65 cycles) over one 2048-byte loop.
        4 => {
            let mut raw = vec![0f32; 2048];
            for (c, p) in [(63, 0.3), (64, 1.7), (65, 4.1)] {
                additive(
                    &mut raw,
                    c,
                    |k| 1.0 / (k as f32).powf(1.15),
                    |k| p * k as f32,
                );
            }
            looped(pcm8(&raw, 1.0))
        }
        // Bass: eight bright attack cycles darkening into a one-cycle loop.
        5 => {
            let mut raw = vec![0f32; 32 * 9];
            for (c, cycle) in raw.chunks_mut(32).enumerate() {
                let bright = (1.0 - c as f32 / 8.0).max(0.0);
                for (n, s) in cycle.iter_mut().enumerate() {
                    let ph = TAU * n as f32 / 32.0;
                    let mut x = 0.0;
                    for k in 1..=12 {
                        let a = (1.0 + bright * 0.35 * k as f32) / (k as f32).powf(1.7);
                        x += a * (ph * k as f32).sin();
                    }
                    *s = (1.6 * x).tanh();
                }
            }
            Sample {
                data: pcm8(&raw, 1.0),
                rate: TONE_RATE,
                root: 60.0,
                lp: Some((256, 288)),
            }
        }
        // Choir: an "aah" (formants near 730, 1090 and 2440 Hz at middle C), two detuned voices.
        6 => {
            let mut raw = vec![0f32; 2048];
            let formant = |k: usize| {
                let f = k as f32 * 261.6;
                let g = |c: f32, w: f32| (-((f - c) / w).powi(2)).exp();
                0.08 / k as f32 + g(730.0, 160.0) + 0.55 * g(1090.0, 180.0) + 0.3 * g(2440.0, 300.0)
            };
            for (c, p) in [(64, 0.9), (65, 2.3)] {
                additive(&mut raw, c, formant, |k| p * (k * k) as f32);
            }
            for s in raw.iter_mut() {
                *s += 0.04 * rng.next();
            }
            looped(pcm8(&raw, 1.0))
        }
        // Snare: a noise burst over a 190 Hz body, one-shot.
        7 => {
            let raw: Vec<f32> = (0..(DRUM_RATE * 0.25) as usize)
                .map(|n| {
                    let t = n as f32 / DRUM_RATE;
                    0.85 * rng.next() * (-t / 0.055).exp()
                        + 0.6 * (TAU * 190.0 * t).sin() * (-t / 0.03).exp()
                })
                .collect();
            Sample {
                data: pcm8(&raw, 1.0),
                rate: DRUM_RATE,
                root: 60.0,
                lp: None,
            }
        }
        // Kick: a sine falling from 155 to 45 Hz with a click, one-shot.
        _ => {
            let mut ph = 0f32;
            let raw: Vec<f32> = (0..(DRUM_RATE * 0.35) as usize)
                .map(|n| {
                    let t = n as f32 / DRUM_RATE;
                    ph += TAU * (45.0 + 110.0 * (-t / 0.03).exp()) / DRUM_RATE;
                    ph.sin() * (-t / 0.13).exp() + 0.3 * (-t / 0.002).exp()
                })
                .collect();
            Sample {
                data: pcm8(&raw, 1.0),
                rate: DRUM_RATE,
                root: 60.0,
                lp: None,
            }
        }
    }
}

/// Reads a WAV (any integer depth or 32-bit float; channels mixed to mono, as a Paula channel
/// is) and converts it to 8 bits, with its `smpl` root key and first loop.
fn load_wav(path: &Path) -> Result<Sample, String> {
    let size = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
    if size > MAX_BYTES {
        return Err(format!(
            "{} is larger than {MAX_BYTES} bytes",
            path.display()
        ));
    }
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let mut r = hound::WavReader::new(std::io::Cursor::new(&bytes)).map_err(|e| e.to_string())?;
    let spec = r.spec();
    if spec.sample_rate == 0 || spec.channels == 0 {
        return Err("no audio".into());
    }
    let samples: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => r
            .samples::<f32>()
            .collect::<Result<_, _>>()
            .map_err(|e| e.to_string())?,
        hound::SampleFormat::Int => {
            let scale = 1.0 / (1u64 << (spec.bits_per_sample.clamp(1, 32) - 1)) as f32;
            r.samples::<i32>()
                .map(|s| s.map(|s| s as f32 * scale))
                .collect::<Result<_, _>>()
                .map_err(|e| e.to_string())?
        }
    };
    let ch = spec.channels as usize;
    let data: Vec<i8> = samples
        .chunks_exact(ch)
        .take(MAX_FRAMES)
        .map(|f| to_i8(f.iter().sum::<f32>() / ch as f32))
        .collect();
    if data.is_empty() {
        return Err("no audio".into());
    }
    let (root, lp) = smpl_chunk(&bytes).unwrap_or((None, None));
    Ok(Sample {
        lp: lp.filter(|&(s, e)| s + 1 < e && e <= data.len()),
        data,
        rate: spec.sample_rate as f32,
        root: root.unwrap_or(60) as f32,
    })
}

/// The `smpl` chunk's unity note and first loop (`end` made exclusive).
type Smpl = (Option<u8>, Option<(usize, usize)>);

fn smpl_chunk(bytes: &[u8]) -> Option<Smpl> {
    let u32_at = |i: usize| -> Option<u32> {
        Some(u32::from_le_bytes(bytes.get(i..i + 4)?.try_into().ok()?))
    };
    if bytes.get(0..4)? != b"RIFF" || bytes.get(8..12)? != b"WAVE" {
        return None;
    }
    let mut i = 12;
    while i + 8 <= bytes.len() {
        let id = &bytes[i..i + 4];
        let size = u32_at(i + 4)? as usize;
        let body = i + 8;
        if id == b"smpl" && size >= 36 {
            let unity = u32_at(body + 12)?;
            let loops = u32_at(body + 28)?;
            let root = (unity <= 127).then_some(unity as u8);
            let lp = if loops > 0 && size >= 36 + 24 {
                let start = u32_at(body + 36 + 8)? as usize;
                let end = u32_at(body + 36 + 12)? as usize;
                Some((start, end + 1))
            } else {
                None
            };
            return Some((root, lp));
        }
        i = body + size + (size & 1);
    }
    None
}

#[derive(Debug, Clone, Copy, Default)]
struct Voice {
    pitch: u8,
    gate: bool,
    active: bool,
    /// The channel has played since the instrument was made (portamento slides from it).
    played: bool,
    /// Which sample: a built-in index, or `None` for the loaded WAV.
    wave: Option<usize>,
    /// Read position in source frames; it moves in whole Paula ticks of `step` frames.
    pos: f64,
    step: f64,
    /// Fraction of the next Paula tick.
    acc: f64,
    len: usize,
    lp: Option<(usize, usize)>,
    /// Period with portamento applied, and the note's own.
    base: f32,
    target: f32,
    /// 6-bit volume, and the release multiplier after the key is let go.
    vol: i32,
    rel: f32,
    ticks: u32,
    vib_pos: u32,
}

pub struct Amiga {
    sr: f32,
    builtin: Vec<Sample>,
    user: Option<Sample>,
    voices: [Voice; MAX_VOICES],
    next: usize,
    wave: usize,
    rate: usize,
    tune: f32,
    finetune: f32,
    offset: usize,
    loop_mode: usize,
    loop_start: f32,
    loop_len: f32,
    channels: usize,
    mono: bool,
    separation: f32,
    volume: f32,
    vel_sens: f32,
    vol_slide: i32,
    release_k: f32,
    tick_rate: f64,
    tick_acc: f64,
    arp: (f32, f32),
    arp_speed: u32,
    porta: f32,
    vib: (u32, u32),
    gain: f32,
    filters: [PaulaFilter; 2],
    dc: [OnePole; 2],
}

impl Amiga {
    pub fn new(sample_rate: f32) -> Self {
        let mut s = Self {
            sr: sample_rate,
            builtin: (0..WAVES.len()).map(builtin).collect(),
            user: None,
            voices: [Voice::default(); MAX_VOICES],
            next: 0,
            wave: 0,
            rate: 2,
            tune: 0.0,
            finetune: 0.0,
            offset: 0,
            loop_mode: 0,
            loop_start: 0.0,
            loop_len: 1.0,
            channels: 4,
            mono: false,
            separation: 0.6,
            volume: 64.0,
            vel_sens: 0.5,
            vol_slide: 0,
            release_k: 0.0,
            tick_rate: 50.0,
            tick_acc: 0.0,
            arp: (0.0, 0.0),
            arp_speed: 1,
            porta: 0.0,
            vib: (0, 0),
            gain: db_to_gain(-6.0),
            filters: [PaulaFilter::new(sample_rate), PaulaFilter::new(sample_rate)],
            // The output coupling capacitor.
            dc: [
                OnePole::new(6.0, sample_rate),
                OnePole::new(6.0, sample_rate),
            ],
        };
        s.set_param("release", 0.05);
        s
    }

    fn sample(&self, wave: Option<usize>) -> &Sample {
        match wave {
            Some(i) => &self.builtin[i],
            None => self.user.as_ref().unwrap_or(&self.builtin[0]),
        }
    }

    fn kill_all(&mut self) {
        for v in &mut self.voices {
            v.active = false;
            v.gate = false;
        }
    }
}

/// One ProTracker tick for a voice: volume slide, portamento toward the note, vibrato step.
fn tick(v: &mut Voice, slide: i32, porta: f32, vib_speed: u32) {
    v.ticks = v.ticks.wrapping_add(1);
    v.vol = (v.vol + slide).clamp(0, 64);
    if porta > 0.0 {
        v.base = if v.base < v.target {
            (v.base + porta).min(v.target)
        } else {
            (v.base - porta).max(v.target)
        };
    }
    v.vib_pos = (v.vib_pos + vib_speed) & 63;
}

impl Instrument for Amiga {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_param(&mut self, id: &str, value: f32) {
        let i = value.round().max(0.0) as usize;
        match id {
            "wave" => self.wave = i.min(WAVES.len() - 1),
            "rate" => self.rate = i.min(3),
            "tune" => self.tune = value.round().clamp(-24.0, 24.0),
            "finetune" => self.finetune = value.round().clamp(-8.0, 7.0),
            "offset" => self.offset = i.min(255),
            "loop_mode" => self.loop_mode = i.min(2),
            "loop_start" => self.loop_start = value.clamp(0.0, 1.0),
            "loop_len" => self.loop_len = value.clamp(0.0, 1.0),
            "voices" => {
                let (n, mono) = match i {
                    1 => (8, false),
                    2 => (1, true),
                    _ => (4, false),
                };
                if n != self.channels {
                    self.kill_all();
                }
                self.channels = n;
                self.mono = mono;
                self.next = 0;
            }
            "separation" => self.separation = value.clamp(0.0, 1.0),
            "a500_filter" => self.filters.iter_mut().for_each(|f| f.a500 = value >= 0.5),
            "led_filter" => self
                .filters
                .iter_mut()
                .for_each(|f| f.led_on = value >= 0.5),
            "volume" => self.volume = value.round().clamp(0.0, 64.0),
            "velocity" => self.vel_sens = value.clamp(0.0, 1.0),
            "vol_slide" => self.vol_slide = value.round().clamp(-15.0, 15.0) as i32,
            "release" => self.release_k = (-6.9 / (value.max(0.002) * self.sr)).exp(),
            "tick_rate" => self.tick_rate = value.clamp(1.0, 1000.0) as f64,
            "arp_x" => self.arp.0 = value.round().clamp(0.0, 15.0),
            "arp_y" => self.arp.1 = value.round().clamp(0.0, 15.0),
            "arp_speed" => self.arp_speed = i.clamp(1, 8) as u32,
            "porta" => self.porta = value.round().clamp(0.0, 64.0),
            "vib_speed" => self.vib.0 = i.min(15) as u32,
            "vib_depth" => self.vib.1 = i.min(15) as u32,
            "gain" => self.gain = db_to_gain(value),
            _ => {}
        }
    }

    fn note_on(&mut self, pitch: u8, velocity: f32) {
        let wave = if self.user.is_some() {
            None
        } else {
            Some(self.wave)
        };
        let s = self.sample(wave);
        let len = s.data.len();
        let lp = match self.loop_mode {
            0 => s.lp,
            1 => None,
            _ => {
                let start = ((self.loop_start * len as f32) as usize).min(len.saturating_sub(2));
                let n = ((self.loop_len * len as f32) as usize).max(2);
                Some((start, (start + n).min(len)))
            }
        };
        // Paula ticks per second on the root key, and source frames per tick.
        let root_rate = match (wave, self.rate) {
            (None, 1) => 28_603.99,
            (None, 2) => 16_574.27,
            (None, 3) => 8_287.14,
            _ => s.rate,
        };
        let step = (s.rate / root_rate) as f64;
        let semis = pitch as f32 + self.tune + self.finetune / 8.0 - s.root;
        let target = period_for(root_rate * 2f32.powf(semis / 12.0)).max(MIN_PERIOD);
        let vel = (1.0 - self.vel_sens) + self.vel_sens * velocity.clamp(0.0, 1.0);
        let vol = (self.volume * vel).round() as i32;
        // 9xx: start 256 Paula bytes per step in.
        let mut start = (self.offset * 256) as f64 * step;

        // Tracker channels round-robin, taking the next free one from where the last note went.
        let c = if self.mono {
            0
        } else {
            let n = self.channels;
            let c = (0..n)
                .map(|k| (self.next + k) % n)
                .find(|&k| !self.voices[k].active)
                .unwrap_or(self.next % n);
            self.next = (c + 1) % n;
            c
        };
        let porta = self.porta;
        let v = &mut self.voices[c];
        let legato = self.mono && porta > 0.0 && v.gate && v.active;
        v.base = if porta > 0.0 && v.played {
            v.base
        } else {
            target
        };
        v.target = target;
        v.pitch = pitch;
        v.gate = true;
        v.played = true;
        if legato {
            return;
        }
        if start >= len as f64 {
            match lp {
                Some((a, b)) => start = a as f64 + (start - a as f64) % (b - a) as f64,
                None => {
                    v.active = false;
                    v.gate = false;
                    return;
                }
            }
        }
        v.active = true;
        v.wave = wave;
        v.pos = start;
        v.step = step;
        v.acc = 0.0;
        v.len = len;
        v.lp = lp;
        v.vol = vol;
        v.rel = 1.0;
        v.ticks = 0;
        v.vib_pos = 0;
    }

    fn note_off(&mut self, pitch: u8) {
        for v in self.voices.iter_mut().filter(|v| v.pitch == pitch) {
            v.gate = false;
        }
    }

    fn all_notes_off(&mut self) {
        for v in &mut self.voices {
            v.gate = false;
        }
    }

    fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        let arps = [0.0, self.arp.0, self.arp.1];
        let arp_on = self.arp != (0.0, 0.0);
        // OctaMED's eight channels share four Paula channels at half volume each.
        let level =
            if self.channels == 8 { 0.5 } else { 1.0 } * MIX_HEADROOM * self.gain / (128.0 * 64.0);
        let far = 1.0 - self.separation;
        for (l, r) in left.chunks_mut(CHUNK).zip(right.chunks_mut(CHUNK)) {
            let n = l.len();
            let (mut bl, mut br) = ([0f32; CHUNK], [0f32; CHUNK]);
            self.tick_acc += n as f64 * self.tick_rate / self.sr as f64;
            let ticks = self.tick_acc.floor();
            self.tick_acc -= ticks;
            let rel_k = self.release_k.powi(n as i32);
            for c in 0..self.channels {
                let mut v = self.voices[c];
                if !v.active {
                    continue;
                }
                for _ in 0..(ticks as usize).min(8) {
                    tick(&mut v, self.vol_slide, self.porta, self.vib.0);
                }
                if !v.gate {
                    v.rel *= rel_k;
                }
                let vol = (v.vol as f32 * v.rel).round() as i32;
                if (!v.gate && vol == 0) || (v.vol == 0 && self.vol_slide < 0) {
                    self.voices[c].active = false;
                    continue;
                }
                // Arpeggio and vibrato act on the period, as ProTracker's do.
                let mut period = v.base;
                if arp_on {
                    let off = arps[(v.ticks / self.arp_speed) as usize % 3];
                    period = (period * 2f32.powf(-off / 12.0)).round();
                }
                if self.vib.1 > 0 {
                    let d = (VIB_SINE[(v.vib_pos & 31) as usize] as u32 * self.vib.1 / 128) as f32;
                    period += if v.vib_pos >= 32 { -d } else { d };
                }
                let inc = rate_of(period.clamp(MIN_PERIOD, 65_535.0)) as f64 / self.sr as f64;
                let (gl, gr) = if self.mono {
                    (1.0, 1.0)
                } else if matches!(c % 4, 0 | 3) {
                    (1.0, far)
                } else {
                    (far, 1.0)
                };
                let data = &self.sample(v.wave).data;
                for (yl, yr) in bl[..n].iter_mut().zip(&mut br[..n]) {
                    let s = data.get(v.pos as usize).copied().unwrap_or(0) as i32 * vol;
                    *yl += s as f32 * gl;
                    *yr += s as f32 * gr;
                    v.acc += inc;
                    let k = v.acc.floor();
                    if k > 0.0 {
                        v.acc -= k;
                        v.pos += k * v.step;
                        match v.lp {
                            Some((a, b)) if v.pos >= b as f64 => {
                                v.pos = a as f64 + (v.pos - a as f64) % (b - a) as f64;
                            }
                            None if v.pos >= v.len as f64 => {
                                v.active = false;
                                break;
                            }
                            _ => {}
                        }
                    }
                }
                self.voices[c] = v;
            }
            let [fl, fr] = &mut self.filters;
            let [dl, dr] = &mut self.dc;
            for i in 0..n {
                l[i] += fl.process(dl.highpass(bl[i] * level));
                r[i] += fr.process(dr.highpass(br[i] * level));
            }
        }
    }

    fn presets(&self) -> &'static [Preset] {
        PRESETS
    }

    fn set_data(&mut self, key: &str, value: &str) {
        if key != "sample" {
            return;
        }
        self.kill_all();
        self.user = None;
        let value = value.trim();
        if value.is_empty() {
            return;
        }
        match load_wav(Path::new(value)) {
            Ok(s) => self.user = Some(s),
            Err(e) => eprintln!("synth.amiga: sample: {e}"),
        }
    }
}

static PRESETS: &[Preset] = &[
    Preset {
        name: "MOD Bass",
        tags: &["bass", "amiga", "mod", "8bit", "tracker"],
        params: &[("wave", 5.0), ("separation", 0.2), ("release", 0.06)],
    },
    Preset {
        name: "Glide Bass",
        tags: &["bass", "amiga", "mod", "8bit", "glide", "mono"],
        params: &[
            ("wave", 5.0),
            ("voices", 2.0),
            ("porta", 12.0),
            ("release", 0.05),
        ],
    },
    Preset {
        name: "Chip Lead Arp",
        tags: &["lead", "arp", "chord", "amiga", "mod", "8bit", "chip"],
        params: &[
            ("wave", 1.0),
            ("arp_x", 4.0),
            ("arp_y", 7.0),
            ("a500_filter", 0.0),
            ("separation", 0.5),
            ("release", 0.08),
        ],
    },
    Preset {
        name: "Minor Chord Arp",
        tags: &["arp", "chord", "amiga", "mod", "8bit", "chip", "square"],
        params: &[
            ("wave", 0.0),
            ("arp_x", 3.0),
            ("arp_y", 7.0),
            ("arp_speed", 2.0),
            ("vol_slide", -1.0),
            ("release", 0.1),
        ],
    },
    Preset {
        name: "ST-01 Strings",
        tags: &["strings", "pad", "amiga", "mod", "8bit", "ensemble"],
        params: &[
            ("gain", -2.0),
            ("wave", 4.0),
            ("velocity", 0.3),
            ("vib_speed", 4.0),
            ("vib_depth", 2.0),
            ("release", 0.6),
        ],
    },
    Preset {
        name: "Ice Choir",
        tags: &["choir", "vox", "pad", "amiga", "mod", "8bit", "wide"],
        params: &[
            ("gain", -1.0),
            ("wave", 6.0),
            ("separation", 1.0),
            ("vib_speed", 3.0),
            ("vib_depth", 2.0),
            ("release", 1.0),
        ],
    },
    Preset {
        name: "Demo Scene Pad",
        tags: &[
            "pad", "strings", "amiga", "mod", "8bit", "slow", "soft", "wide",
        ],
        params: &[
            ("gain", 0.0),
            ("wave", 4.0),
            ("led_filter", 1.0),
            ("volume", 12.0),
            ("vol_slide", 2.0),
            ("separation", 1.0),
            ("vib_speed", 3.0),
            ("vib_depth", 3.0),
            ("release", 1.2),
        ],
    },
    Preset {
        name: "Unfiltered Square",
        tags: &["lead", "square", "amiga", "mod", "8bit", "bright", "raw"],
        params: &[("wave", 0.0), ("a500_filter", 0.0), ("separation", 1.0)],
    },
    Preset {
        name: "LED Filter Lead",
        tags: &[
            "lead", "saw", "amiga", "mod", "8bit", "glide", "mono", "warm",
        ],
        params: &[
            ("wave", 2.0),
            ("led_filter", 1.0),
            ("voices", 2.0),
            ("porta", 6.0),
            ("vib_speed", 5.0),
            ("vib_depth", 3.0),
            ("release", 0.12),
        ],
    },
    Preset {
        name: "Tracker Pluck",
        tags: &["pluck", "saw", "amiga", "mod", "8bit", "short"],
        params: &[
            ("gain", -3.0),
            ("wave", 2.0),
            ("vol_slide", -4.0),
            ("release", 0.1),
        ],
    },
    Preset {
        name: "OctaMED Keys",
        tags: &["keys", "organ", "amiga", "mod", "8bit", "soft"],
        params: &[
            ("wave", 3.0),
            ("voices", 1.0),
            ("separation", 0.4),
            ("gain", 0.0),
            ("release", 0.15),
        ],
    },
    Preset {
        name: "Paula Kick",
        tags: &["kick", "drum", "amiga", "mod", "8bit"],
        params: &[
            ("gain", -4.5),
            ("wave", 8.0),
            ("release", 0.3),
            ("separation", 0.0),
        ],
    },
    Preset {
        name: "Noise Snare",
        tags: &["snare", "drum", "amiga", "mod", "8bit", "noise"],
        params: &[
            ("gain", -1.0),
            ("wave", 7.0),
            ("release", 0.3),
            ("separation", 0.0),
        ],
    },
    Preset {
        name: "Crunchy Snare",
        tags: &["snare", "drum", "amiga", "mod", "8bit", "lofi", "aliased"],
        params: &[
            ("gain", -3.0),
            ("wave", 7.0),
            ("tune", -7.0),
            ("a500_filter", 0.0),
            ("release", 0.3),
            ("separation", 0.0),
        ],
    },
];

#[cfg(test)]
mod tests {
    use super::*;
    use studio_device::midi_to_hz;

    const SR: f32 = 48_000.0;

    fn render(s: &mut Amiga, frames: usize) -> (Vec<f32>, Vec<f32>) {
        let (mut l, mut r) = (vec![0.0; frames], vec![0.0; frames]);
        for (cl, cr) in l.chunks_mut(512).zip(r.chunks_mut(512)) {
            s.render(cl, cr);
        }
        assert!(l.iter().chain(&r).all(|x| x.is_finite()));
        (l, r)
    }

    fn peak(x: &[f32]) -> f32 {
        x.iter().fold(0f32, |m, v| m.max(v.abs()))
    }

    fn crossings(x: &[f32]) -> usize {
        x.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count()
    }

    fn plain() -> Amiga {
        let mut s = Amiga::new(SR);
        s.set_param("a500_filter", 0.0);
        s.set_param("separation", 0.0);
        s
    }

    fn tmp(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("studio-amiga-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join(name)
    }

    /// A 16-bit mono sine WAV, with a `smpl` loop over `lp` frames when given.
    fn sine_wav(
        name: &str,
        hz: f32,
        amp: f32,
        rate: u32,
        secs: f32,
        lp: Option<(u32, u32)>,
    ) -> String {
        let path = tmp(name);
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: rate,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut w = hound::WavWriter::create(&path, spec).unwrap();
        for i in 0..(rate as f32 * secs) as usize {
            let x = (TAU * hz * i as f32 / rate as f32).sin() * amp;
            w.write_sample((x * 32767.0) as i16).unwrap();
        }
        w.finalize().unwrap();
        if let Some((a, b)) = lp {
            let mut bytes = std::fs::read(&path).unwrap();
            let mut chunk = b"smpl".to_vec();
            chunk.extend(60u32.to_le_bytes());
            let mut body = [0u32; 9].to_vec();
            body[3] = 60;
            body[7] = 1;
            body.extend([0, 0, a, b - 1, 0, 0]);
            chunk.extend(body.iter().flat_map(|v| v.to_le_bytes()));
            bytes.extend(chunk);
            let riff = bytes.len() as u32 - 8;
            bytes[4..8].copy_from_slice(&riff.to_le_bytes());
            std::fs::write(&path, bytes).unwrap();
        }
        path.to_string_lossy().into_owned()
    }

    #[test]
    fn a_built_in_wave_plays_at_the_period_pitch() {
        for (note, wave) in [(69, 0.0), (57, 2.0), (81, 3.0)] {
            let mut s = plain();
            s.set_param("wave", wave);
            s.note_on(note, 1.0);
            let (l, _) = render(&mut s, 48_000);
            let hz = crossings(&l[4800..]) as f32 / 0.9;
            let want = midi_to_hz(note as f32);
            let period = period_for(32.0 * want);
            let exact = rate_of(period) / 32.0;
            assert!((hz - exact).abs() < exact * 0.01, "{note}: {hz} vs {exact}");
            assert!((exact / want - 1.0).abs() < 0.01, "{note}: tuning {exact}");
        }
    }

    #[test]
    fn a_wav_loads_and_plays_at_its_rate() {
        let path = sine_wav("sine.wav", 440.0, 0.8, 22_050, 0.8, None);
        for rate in [0.0, 2.0, 3.0] {
            let mut s = plain();
            s.set_param("rate", rate);
            s.set_data("sample", &path);
            assert!(s.user.is_some());
            s.note_on(60, 1.0);
            let (l, _) = render(&mut s, 24_000);
            let hz = crossings(&l[2400..]) as f32 / 0.45;
            assert!((hz - 440.0).abs() < 8.0, "rate {rate}: {hz}");
            assert!(peak(&l) > 0.1);
        }
        // Clearing the data falls back to the built-in waves.
        let mut s = plain();
        s.set_data("sample", &path);
        s.set_data("sample", "");
        assert!(s.user.is_none());
        s.set_data("sample", "/no/such/file.wav");
        s.note_on(60, 1.0);
        assert!(peak(&render(&mut s, 4800).0) > 0.1);
    }

    #[test]
    fn loops_sustain_and_one_shots_end() {
        // The file's own loop keeps a 0.1 s sample going; with loops off it stops.
        let path = sine_wav("loop.wav", 441.0, 0.8, 22_050, 0.1, Some((1050, 2100)));
        for (mode, sustains) in [(0.0, true), (1.0, false), (2.0, true)] {
            let mut s = plain();
            s.set_param("loop_mode", mode);
            s.set_data("sample", &path);
            assert_eq!(s.user.as_ref().unwrap().lp, Some((1050, 2100)));
            s.note_on(60, 1.0);
            let (l, _) = render(&mut s, 36_000);
            let tail = peak(&l[30_000..]);
            assert_eq!(tail > 0.1, sustains, "mode {mode}: tail {tail}");
        }
        // The built-in bass: attack, then its one-cycle loop for as long as the key is held.
        let mut s = plain();
        s.set_param("wave", 5.0);
        s.note_on(48, 1.0);
        let (l, _) = render(&mut s, 48_000);
        assert!(peak(&l[40_000..]) > 0.1);
        // The kick is a one-shot and ends on its own.
        let mut s = plain();
        s.set_param("wave", 8.0);
        s.note_on(60, 1.0);
        render(&mut s, 24_000);
        assert!(s.voices.iter().all(|v| !v.active));
    }

    #[test]
    fn output_is_quantised_to_8_bits() {
        // A sine at about one 8-bit step plays back as three levels, not a sine.
        let path = sine_wav("quiet.wav", 300.0, 0.009, 22_050, 0.5, None);
        let mut s = plain();
        s.set_data("sample", &path);
        assert!(s
            .user
            .as_ref()
            .unwrap()
            .data
            .iter()
            .all(|x| (-1..=1).contains(x)));
        s.note_on(60, 1.0);
        let (l, _) = render(&mut s, 4800);
        let mut v: Vec<f32> = l[2400..2600].to_vec();
        v.sort_by(f32::total_cmp);
        let p = peak(&v);
        assert!(p > 0.0);
        let levels = 1 + v.windows(2).filter(|w| w[1] - w[0] > p * 0.2).count();
        assert!(levels <= 3, "{levels} levels");
        // Built-ins are 8-bit too.
        assert!(s.builtin.iter().all(|b| !b.data.is_empty()));
    }

    #[test]
    fn arpeggio_changes_pitch() {
        let measure = |x: f32, y: f32| {
            let mut s = plain();
            s.set_param("arp_x", x);
            s.set_param("arp_y", y);
            s.note_on(48, 1.0);
            crossings(&render(&mut s, 48_000).0) as f32
        };
        let (plain_hz, arp_hz) = (measure(0.0, 0.0), measure(12.0, 12.0));
        // 0, +12, +12 each tick: the average pitch is 5/3 of the note.
        let ratio = arp_hz / plain_hz;
        assert!((ratio - 5.0 / 3.0).abs() < 0.05, "{plain_hz} → {arp_hz}");
    }

    #[test]
    fn portamento_slides_and_channels_round_robin() {
        let mut s = plain();
        s.set_param("voices", 2.0);
        s.set_param("porta", 16.0);
        s.note_on(48, 1.0);
        render(&mut s, 4800);
        s.note_on(60, 1.0);
        let start = s.voices[0].base;
        render(&mut s, 9600);
        let mid = s.voices[0].base;
        assert!(mid < start && mid > s.voices[0].target, "{start} {mid}");
        render(&mut s, 48_000);
        assert_eq!(s.voices[0].base, s.voices[0].target);

        let mut s = Amiga::new(SR);
        for n in [60, 62, 64, 65, 67] {
            s.note_on(n, 1.0);
        }
        // The fifth note took channel 0, the next after the last.
        assert_eq!(s.voices[0].pitch, 67);
        assert_eq!(s.voices[1].pitch, 62);
        assert!(s.voices[4..].iter().all(|v| !v.active));
    }

    #[test]
    fn channels_pan_hard_with_full_separation() {
        let mut s = plain();
        s.set_param("separation", 1.0);
        s.note_on(60, 1.0);
        let (l, r) = render(&mut s, 4800);
        assert!(peak(&l) > 0.1 && peak(&r) < 1e-6);
        s.note_on(64, 1.0);
        let (_, r) = render(&mut s, 4800);
        assert!(peak(&r) > 0.1);
    }

    #[test]
    fn every_preset_sounds_holds_a_chord_in_range_and_releases() {
        for p in PRESETS {
            let mut s = Amiga::new(SR);
            for (id, v) in p.params {
                s.set_param(id, *v);
            }
            for n in [60, 64, 67, 71] {
                s.note_on(n, 1.0);
            }
            let (l, r) = render(&mut s, 24_000);
            let pk = peak(&l).max(peak(&r));
            assert!(pk > 0.05 && pk < 1.0, "{}: chord peaks at {pk}", p.name);
            for n in [60, 64, 67, 71] {
                s.note_off(n);
            }
            render(&mut s, 48_000);
            let (l, r) = render(&mut s, 4800);
            assert!(peak(&l).max(peak(&r)) < 1e-3, "{}: still sounding", p.name);
        }
    }

    #[test]
    fn presets_use_known_params_in_range() {
        for p in PRESETS {
            for (id, v) in p.params {
                let info = INFO.params.iter().find(|i| i.id == *id);
                let info = info.unwrap_or_else(|| panic!("{}: unknown param {id}", p.name));
                assert!((info.min..=info.max).contains(v), "{}: {id}={v}", p.name);
            }
            assert!(!p.tags.is_empty());
        }
        assert!((8..=16).contains(&PRESETS.len()));
    }
}
