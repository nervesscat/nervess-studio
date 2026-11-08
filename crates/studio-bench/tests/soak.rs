//! Soak: the realtime engine runs flat out on an "audio" thread (no pacing, so an hour of audio
//! takes minutes) while the control side fires random transport changes and edits at it: play,
//! stop, stop-and-return, seek, count-in, loop regions, tempo changes, live notes, panic,
//! monitoring, the live hook (metronome settings changed under it, the hook swapped or
//! removed), and project edits (notes, clips, tracks, devices, parameters, undo and redo)
//! sent while playing. The audio thread runs under [`studio_bench::rt::guarded`] the whole
//! time.
//!
//! What must hold: no panic on either side, no allocation or system call on the audio thread,
//! no non-finite block (the engine's glitch counter), the transport always finite, and sound
//! coming out.
//!
//! `cargo test -p studio-bench --test soak` runs a few seconds. `make soak` runs it for
//! `SOAK_SECONDS` (default 600) with `SOAK_SEED` picking the random run (printed either way, so
//! a failure can be replayed).

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::Arc;
use std::time::{Duration, Instant};
use studio_bench::rt::{guarded, CountingAlloc, Report};
use studio_core::{Actor, Command, Id, NoteSpec, Project, Session, Source, TrackKind};
use studio_engine::realtime::channel;
use studio_engine::{Controller, Processor};

#[global_allocator]
static A: CountingAlloc = CountingAlloc;

/// xorshift64*: small, seedable, good enough to pick actions.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
    fn pick<'a, T>(&mut self, xs: &'a [T]) -> Option<&'a T> {
        if xs.is_empty() {
            None
        } else {
            Some(&xs[self.below(xs.len())])
        }
    }
}

const SYNTHS: &[&str] = &[
    "synth.basic",
    "synth.fm4",
    "synth.gameboy",
    "synth.poly",
    "synth.drums",
    "synth.mono",
    "synth.organ",
];
const EFFECTS: &[&str] = &[
    "fx.delay",
    "fx.hall",
    "fx.compressor",
    "fx.eq",
    "fx.chorus",
    "fx.drive",
    "fx.limiter",
    "fx.filter",
];

struct Edits {
    s: Session,
    me: Actor,
}

impl Edits {
    fn run(&mut self, c: Command) -> Option<Vec<Id>> {
        self.s
            .execute(&self.me, Source::Api, c)
            .ok()
            .map(|o| o.created)
    }
    fn p(&self) -> &Project {
        self.s.project()
    }
    fn tracks(&self) -> Vec<Id> {
        self.p().tracks.iter().map(|t| t.id).collect()
    }
    fn clips(&self) -> Vec<Id> {
        self.p().clips.iter().map(|c| c.id).collect()
    }
    fn effects(&self) -> Vec<Id> {
        let p = self.p();
        p.tracks
            .iter()
            .flat_map(|t| t.bus.effects.iter())
            .chain(p.master.effects.iter())
            .map(|d| d.id)
            .collect()
    }
    /// (device, a parameter of it, its range).
    fn params(&self) -> Vec<(Id, &'static studio_device::ParamInfo)> {
        let p = self.p();
        p.tracks
            .iter()
            .flat_map(|t| t.instrument.iter().chain(t.bus.effects.iter()))
            .chain(p.master.effects.iter())
            .filter_map(|d| studio_engine::device_info(&d.kind).map(|i| (d.id, i)))
            .flat_map(|(id, i)| i.params.iter().map(move |p| (id, p)))
            .collect()
    }

    fn add_track(&mut self, rng: &mut Rng) {
        let Some(t) = self.run(Command::AddTrack {
            name: "soak".into(),
            kind: TrackKind::Instrument,
            color: None,
            index: None,
        }) else {
            return;
        };
        let t = t[0];
        let kind = *rng.pick(SYNTHS).unwrap();
        self.run(Command::SetInstrument {
            track: t,
            kind: kind.into(),
            name: None,
        });
        self.run(Command::SetTrackVolume {
            track: t,
            volume_db: -18.0,
        });
        self.add_clip(rng, t);
    }

    fn add_clip(&mut self, rng: &mut Rng, track: Id) {
        let start = rng.below(16) as f64;
        let length = 1.0 + rng.below(8) as f64;
        if let Some(c) = self.run(Command::AddMidiClip {
            track,
            start,
            length,
            name: None,
        }) {
            let notes = (0..1 + rng.below(12))
                .map(|_| NoteSpec {
                    pitch: 36 + rng.below(60) as u8,
                    start: rng.unit() * length,
                    length: 0.05 + rng.unit() * 2.0,
                    velocity: 0.2 + 0.8 * rng.unit() as f32,
                })
                .collect();
            self.run(Command::AddNotes { clip: c[0], notes });
        }
    }

    /// One random edit.
    fn edit(&mut self, rng: &mut Rng) -> &'static str {
        match rng.below(14) {
            0 if self.tracks().len() < 12 => {
                self.add_track(rng);
                "add track"
            }
            1 if self.tracks().len() > 2 => {
                let t = *rng.pick(&self.tracks()).unwrap();
                self.run(Command::RemoveTrack { track: t });
                "remove track"
            }
            2 => {
                if let Some(&t) = rng.pick(&self.tracks()) {
                    self.add_clip(rng, t);
                }
                "add clip"
            }
            3 => {
                if let Some(&c) = rng.pick(&self.clips()) {
                    self.run(Command::RemoveClip { clip: c });
                }
                "remove clip"
            }
            4 => {
                if let Some(&c) = rng.pick(&self.clips()) {
                    self.run(Command::MoveClip {
                        clip: c,
                        start: rng.below(16) as f64,
                        track: None,
                    });
                }
                "move clip"
            }
            5 => {
                let tracks = self.tracks();
                let track = if rng.below(4) == 0 {
                    None
                } else {
                    rng.pick(&tracks).copied()
                };
                self.run(Command::AddEffect {
                    track,
                    kind: (*rng.pick(EFFECTS).unwrap()).into(),
                    name: None,
                    index: None,
                });
                "add effect"
            }
            6 => {
                if let Some(&d) = rng.pick(&self.effects()) {
                    self.run(Command::RemoveDevice { device: d });
                }
                "remove effect"
            }
            7 | 8 => {
                if let Some(&(d, p)) = rng.pick(&self.params()) {
                    let v = p.min + (p.max - p.min) * rng.unit() as f32;
                    self.run(Command::SetParam {
                        device: d,
                        param: p.id.into(),
                        value: v,
                    });
                }
                "set param"
            }
            9 => {
                if let Some(&t) = rng.pick(&self.tracks()) {
                    let kind = *rng.pick(SYNTHS).unwrap();
                    self.run(Command::SetInstrument {
                        track: t,
                        kind: kind.into(),
                        name: None,
                    });
                }
                "swap instrument"
            }
            10 => {
                self.run(Command::SetTempo {
                    bpm: 60.0 + rng.unit() * 140.0,
                });
                "tempo"
            }
            11 => {
                let region = if rng.below(3) == 0 {
                    None
                } else {
                    let a = rng.below(12) as f64 * 0.5;
                    Some((a, a + 0.25 + rng.unit() * 4.0))
                };
                self.run(Command::SetLoopRegion { region });
                "loop region"
            }
            12 => {
                self.s.undo(&self.me, Source::Api);
                "undo"
            }
            _ => {
                self.s.redo(&self.me, Source::Api);
                "redo"
            }
        }
    }
}

/// One random transport or live action.
fn transport(
    c: &mut Controller,
    rng: &mut Rng,
    tracks: &[Id],
    click: &studio_io::metronome::ClickControl,
) -> &'static str {
    match rng.below(14) {
        12 => {
            // The metronome's settings change under the running hook.
            use studio_core::live::{ClickOutput, ClickSound, Metronome};
            click.set(&Metronome {
                enabled: rng.below(4) != 0,
                volume_db: -(rng.below(30) as f32),
                accent: rng.below(2) == 0,
                sound: [ClickSound::Click, ClickSound::Beep, ClickSound::Wood][rng.below(3)],
                output: if rng.below(3) == 0 {
                    ClickOutput::Cue { first: 2 }
                } else {
                    ClickOutput::Master
                },
                ..Metronome::default()
            });
            "metronome"
        }
        13 => {
            // The live hook (click, input monitoring) swapped or removed while playing; the old
            // one comes back to be dropped here.
            if rng.below(4) == 0 {
                c.set_hook(None);
            } else {
                let (hook, _control) = studio_io::hook::live_audio(c.sample_rate(), click.clone());
                c.set_hook(Some(Box::new(hook)));
            }
            "live hook"
        }
        0 | 1 => {
            c.play();
            "play"
        }
        2 => {
            c.stop();
            "stop"
        }
        3 => {
            c.stop_and_return();
            "stop and return"
        }
        4 | 5 => {
            // Now and then a nonsense position: the transport must shrug it off.
            let to = match rng.below(20) {
                0 => f64::NAN,
                1 => -5.0,
                2 => 1e12,
                _ => rng.unit() * 32.0,
            };
            c.seek(to);
            "seek"
        }
        6 => {
            c.play_after(rng.below(5) as f64);
            "count-in"
        }
        7 | 8 => {
            if let Some(&t) = rng.pick(tracks) {
                let pitch = 36 + rng.below(60) as u8;
                c.note_on(t, pitch, 0.8);
                if rng.below(2) == 0 {
                    c.note_off(t, pitch);
                }
            }
            "live note"
        }
        9 => {
            if let Some(&t) = rng.pick(tracks) {
                c.pitch_bend(t, rng.unit() as f32 * 2.0 - 1.0);
                c.mod_wheel(t, rng.unit() as f32);
            }
            "wheels"
        }
        10 => {
            c.panic();
            "panic"
        }
        _ => {
            c.set_monitoring(studio_engine::MonitorControls {
                mono: rng.below(2) == 0,
                dim: rng.below(3) == 0,
                cut: rng.below(8) == 0,
            });
            "monitoring"
        }
    }
}

struct AudioSide {
    processor: Processor,
    buf: Vec<f32>,
    stop: Arc<AtomicBool>,
    callbacks: Arc<AtomicU64>,
    /// Peak output, as f32 bits.
    peak: Arc<AtomicU64>,
}

/// Soaks for `seconds` of wall time with `seed`; returns what the audio thread did.
fn soak(seconds: f64, seed: u64, sample_rate: f32, frames: usize) -> (Report, u64, f32, u64) {
    let mut rng = Rng(seed.max(1));
    let mut ed = Edits {
        s: Session::new(Project::default()),
        me: Actor::agent("soak"),
    };
    for _ in 0..4 {
        ed.add_track(&mut rng);
    }
    let (mut c, processor) = channel(sample_rate);
    c.set_project(ed.p());
    let click = studio_io::metronome::ClickControl::default();
    let (hook, _hook_control) = studio_io::hook::live_audio(sample_rate, click.clone());
    c.set_hook(Some(Box::new(hook)));
    c.play();
    let stop = Arc::new(AtomicBool::new(false));
    let callbacks = Arc::new(AtomicU64::new(0));
    let peak = Arc::new(AtomicU64::new(0));
    let mut bad_position = false;
    let audio = AudioSide {
        processor,
        buf: vec![0f32; frames * 2],
        stop: stop.clone(),
        callbacks: callbacks.clone(),
        peak: peak.clone(),
    };
    let monitor = c.monitor();
    let audio_thread = std::thread::spawn(move || {
        guarded(audio, |a| {
            let mut pk = 0f32;
            while !a.stop.load(Relaxed) {
                a.processor.process(&mut a.buf, 2);
                pk = a.buf.iter().fold(pk, |m, x| m.max(x.abs()));
                a.callbacks.fetch_add(1, Relaxed);
            }
            a.peak.store(pk.to_bits() as u64, Relaxed);
        })
        .1
    });

    let t0 = Instant::now();
    let mut actions = 0u64;
    let mut last = "";
    while t0.elapsed().as_secs_f64() < seconds {
        if rng.below(3) == 0 {
            last = ed.edit(&mut rng);
            c.set_project(ed.p());
        } else {
            let tracks = ed.tracks();
            last = transport(&mut c, &mut rng, &tracks, &click);
        }
        actions += 1;
        let tr = c.transport();
        if !tr.position_beats.is_finite() || tr.position_beats < -1e3 {
            bad_position = true;
        }
        c.poll();
        // Let the audio thread take a few callbacks between actions, as a human would.
        std::thread::sleep(Duration::from_micros(200 + rng.below(800) as u64));
        // Back to playing now and then, so most of the run makes sound.
        if rng.below(10) == 0 {
            c.play();
        }
    }
    stop.store(true, Relaxed);
    let report = audio_thread.join().expect("the audio thread panicked");
    c.poll();
    assert!(
        !bad_position,
        "seed {seed}: the transport position went bad (last action: {last})"
    );
    assert_eq!(
        monitor.non_finite_blocks(),
        0,
        "seed {seed}: blocks with NaN or infinity (last action: {last})"
    );
    (
        report,
        callbacks.load(Relaxed),
        f32::from_bits(peak.load(Relaxed) as u32),
        actions,
    )
}

fn env<T: std::str::FromStr>(name: &str) -> Option<T> {
    std::env::var(name).ok().and_then(|v| v.parse().ok())
}

#[test]
fn the_realtime_engine_survives_random_transport_and_edits() {
    let seconds = env("SOAK_SECONDS").unwrap_or(4.0);
    let seed = env("SOAK_SEED").unwrap_or_else(|| {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(1, |d| d.as_nanos() as u64)
    });
    // A long soak spreads its time over the sizes and rates; a short one tries two.
    let configs: &[(f32, usize)] = if seconds >= 60.0 {
        &[
            (48_000.0, 128),
            (44_100.0, 512),
            (96_000.0, 64),
            (48_000.0, 16),
            (44_100.0, 2048),
        ]
    } else {
        &[(48_000.0, 256), (96_000.0, 37)]
    };
    for (i, &(sr, frames)) in configs.iter().enumerate() {
        let seed = seed.wrapping_add(i as u64);
        eprintln!(
            "soak: seed {seed}, {sr} Hz, {frames} frames, {:.0} s",
            seconds / configs.len() as f64
        );
        let (report, callbacks, peak, actions) =
            soak(seconds / configs.len() as f64, seed, sr, frames);
        let audio_s = callbacks as f64 * frames as f64 / sr as f64;
        eprintln!(
            "soak: {actions} actions, {callbacks} callbacks ({audio_s:.0} s of audio), peak {peak:.2}"
        );
        assert!(
            report.is_clean(),
            "seed {seed}: the audio thread did {report}"
        );
        assert!(callbacks > 0, "seed {seed}: the audio thread never ran");
        assert!(peak > 0.0, "seed {seed}: silent the whole run");
    }
}
