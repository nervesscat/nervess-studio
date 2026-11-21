//! The audio engine: turns a [`Project`] into sound.
//!
//! [`Renderer`] owns the live device instances (one per device id) and renders blocks from a
//! transport position; [`Syncer`] keeps it in step with the project without allocating on the
//! audio thread. Offline rendering ([`render`]) and the realtime output drive the same renderer.

pub mod analysis;
#[cfg(feature = "realtime")]
pub mod audio_host;
mod automation;
pub mod channel;
pub mod clip_audio;
mod clip_envelopes;
pub mod crossfade;
pub mod flac;
pub mod latency;
pub mod live_loudness;
pub mod loudness;
pub mod master_analysis;
pub mod meters;
#[cfg(feature = "realtime")]
pub mod output;
pub mod pdc;
mod pool;
pub mod profile;
pub mod realtime;
pub mod renderer;
pub mod rt;
pub mod sample_paths;
pub mod samples;
pub mod silence;
mod stretch_cache;
pub mod strip;
pub mod transients;
pub mod wav;

pub use master_analysis::{Analyzer, MasterAnalysis};
pub use meters::{HeldPeak, HeldPeaks, MeterFrame, MeterLevels, Meters};
#[cfg(feature = "realtime")]
pub use output::{AudioEngine, EngineError, OutputInfo};
pub use realtime::{
    BlockInfo, Controller, LiveHook, Monitor, MonitorControls, Processor, TransportState, DIM_DB,
};
pub use renderer::{
    default_threads, tempo_span, Garbage, Level, Prepared, Renderer, Syncer, BLOCK,
};
pub use samples::SampleCache;
use studio_core::Project;
use studio_device::DeviceInfo;

/// Every device type the engine can instantiate: built-in instruments and effects, then hosted
/// plugins (`clap:<id>`, `vst3:<id>`, from the plugin scan).
pub fn device_infos() -> Vec<&'static DeviceInfo> {
    studio_synths::infos()
        .chain(studio_fx::infos())
        .chain(studio_host::infos())
        .collect()
}

pub fn device_info(kind: &str) -> Option<&'static DeviceInfo> {
    device_infos().into_iter().find(|i| i.kind == kind)
}

/// Checks that every device a batch adds is one the engine can instantiate, in the right role (an
/// instrument for `SetInstrument`, an effect for `AddEffect`). The core does not know the device
/// registries, so the HTTP API and MCP's `execute` check here before running a batch.
pub fn check_device_kinds(commands: &[studio_core::Command]) -> Result<(), String> {
    use studio_core::Command::{AddEffect, SetInstrument};
    use studio_device::DeviceRole;
    for c in commands {
        let (kind, role) = match c {
            SetInstrument { kind, .. } => (kind, DeviceRole::Instrument),
            AddEffect { kind, .. } => (kind, DeviceRole::Effect),
            _ => continue,
        };
        match device_info(kind) {
            Some(info) if info.role == role => {}
            Some(_) => return Err(format!("{kind} is not an {}", role_word(role))),
            None => return Err(format!("unknown device kind {kind}")),
        }
    }
    Ok(())
}

fn role_word(role: studio_device::DeviceRole) -> &'static str {
    match role {
        studio_device::DeviceRole::Instrument => "instrument",
        studio_device::DeviceRole::Effect => "effect",
    }
}

/// Stereo audio, non-interleaved.
#[derive(Debug, Clone, Default)]
pub struct Stereo {
    pub sample_rate: u32,
    pub left: Vec<f32>,
    pub right: Vec<f32>,
}

impl Stereo {
    pub fn len(&self) -> usize {
        self.left.len()
    }

    pub fn is_empty(&self) -> bool {
        self.left.is_empty()
    }

    pub fn seconds(&self) -> f64 {
        self.len() as f64 / self.sample_rate as f64
    }
}

/// The longest offline render, in seconds: an hour.
pub const MAX_RENDER_SECONDS: f64 = 3600.0;

/// Renders a project offline from `from_beats` for `seconds` (default: to the end of the last
/// clip plus a two-second tail). A start before 0 (or not finite) renders from 0; the length is
/// at most [`MAX_RENDER_SECONDS`].
pub fn render(
    project: &Project,
    sample_rate: u32,
    from_beats: f64,
    seconds: Option<f64>,
) -> Stereo {
    render_with(
        &mut Syncer::new(sample_rate as f32),
        project,
        from_beats,
        seconds,
    )
}

/// [`render`] with a given syncer: its sample rate, and its sample cache (base dir, loaded
/// samples) for audio clips.
pub fn render_with(
    syncer: &mut Syncer,
    project: &Project,
    from_beats: f64,
    seconds: Option<f64>,
) -> Stereo {
    render_with_progress(syncer, project, from_beats, seconds, |_| true)
        .expect("a render that is never cancelled finishes")
}

/// How often (in rendered seconds) [`render_with_progress`] reports.
pub const PROGRESS_EVERY_SECONDS: f64 = 0.5;

/// [`render_with`] for long bounces and exports: calls `progress` with the fraction done (0.0
/// to 1.0) every [`PROGRESS_EVERY_SECONDS`] of rendered audio and once at the end. Returns
/// `None` as soon as `progress` returns `false` (the render was cancelled).
pub fn render_with_progress(
    syncer: &mut Syncer,
    project: &Project,
    from_beats: f64,
    seconds: Option<f64>,
    mut progress: impl FnMut(f32) -> bool,
) -> Option<Stereo> {
    let sample_rate = syncer.sample_rate() as u32;
    let from_beats = if from_beats.is_finite() {
        from_beats.max(0.0)
    } else {
        0.0
    };
    let seconds = seconds.unwrap_or_else(|| {
        (project.beats_to_seconds(project.length_beats()) - project.beats_to_seconds(from_beats))
            .max(0.0)
            + 2.0
    });
    let seconds = if seconds.is_finite() {
        seconds.clamp(0.0, MAX_RENDER_SECONDS)
    } else {
        0.0
    };
    let total = (seconds * sample_rate as f64).round() as usize;
    let mut r = Renderer::new(syncer.sample_rate());
    drop(r.apply(syncer.prepare(project)));
    r.set_threads(default_threads());
    // Offline, nothing will be unmuted halfway: render only what can be heard.
    r.skip_unheard(true);
    // What delay compensation holds back is rendered past the end and dropped from the start,
    // so a bounce begins on the beat, whatever lookahead its devices have.
    let skip = r.measure_latency();
    let wanted = total;
    let total = total + skip;
    let mut out = Stereo {
        sample_rate,
        left: vec![0.0; total],
        right: vec![0.0; total],
    };
    let (mut pos, mut beats) = (0, from_beats);
    let every = ((PROGRESS_EVERY_SECONDS * sample_rate as f64) as usize).max(1);
    let mut next_report = every;
    while pos < total {
        if pos >= next_report {
            next_report += every;
            if !progress(pos as f32 / total as f32) {
                return None;
            }
        }
        let (n, bpf) = tempo_span(project, beats, BLOCK.min(total - pos), sample_rate as f64);
        let (l, rr) = (&mut out.left[pos..pos + n], &mut out.right[pos..pos + n]);
        r.render_block(beats, l, rr);
        if mute_if_non_finite(l, rr) {
            // A device blew up: keep NaNs out of the file and let the devices start afresh.
            r.panic();
        }
        pos += n;
        beats += n as f64 * bpf;
    }
    out.left.drain(..total - wanted);
    out.right.drain(..total - wanted);
    progress(1.0).then_some(out)
}

/// Silences a block holding a NaN or an infinity; returns whether it did.
fn mute_if_non_finite(left: &mut [f32], right: &mut [f32]) -> bool {
    let finite = |x: &[f32]| x.iter().all(|v| v.is_finite());
    if finite(left) && finite(right) {
        return false;
    }
    left.fill(0.0);
    right.fill(0.0);
    true
}

/// Renders what freezing `track` stores: its instrument, clips and effects from beat 0 to the
/// end of the arrangement plus a two-second tail, before its fader and pan and without the
/// master chain, at the syncer's sample rate (its sample cache resolves audio clips). Write it to
/// a WAV and send [`studio_core::Command::FreezeTrack`] with its path. `None` if there is no such
/// track.
pub fn render_freeze(
    syncer: &mut Syncer,
    project: &Project,
    track: studio_core::Id,
) -> Option<Stereo> {
    project.track(track)?;
    let mut solo = project.clone();
    for t in &mut solo.tracks {
        t.solo = false;
        t.mute = t.id != track;
        if t.id == track {
            t.frozen = None;
            t.bus.volume_db = 0.0;
            t.bus.pan = 0.0;
        }
    }
    solo.master.effects.clear();
    solo.master.volume_db = 0.0;
    Some(render_with(syncer, &solo, 0.0, None))
}

/// The longest release tail a bounce in place takes after its span, in seconds.
pub const MAX_BOUNCE_TAIL_SECONDS: f64 = 60.0;

/// Renders what bouncing `tracks` in place stores ([`studio_core::Command::BounceToTrack`]):
/// those tracks soloed as the engine solos them (their groups' buses and the returns they send
/// to stay open), through their effects, faders and pans but without the master chain or
/// fader, from `from_beats` for `length_beats` plus `tail_seconds` (0..60), at the syncer's
/// sample rate. The listed tracks play even when muted. `None` if `tracks` is empty, a track
/// does not exist, or the span is not a positive one from 0 on.
pub fn render_bounce(
    syncer: &mut Syncer,
    project: &Project,
    tracks: &[studio_core::Id],
    from_beats: f64,
    length_beats: f64,
    tail_seconds: f64,
) -> Option<Stereo> {
    if tracks.is_empty() || tracks.iter().any(|t| project.track(*t).is_none()) {
        return None;
    }
    if !(from_beats.is_finite() && from_beats >= 0.0 && length_beats.is_finite())
        || length_beats <= 0.0
    {
        return None;
    }
    let tail = if tail_seconds.is_finite() {
        tail_seconds.clamp(0.0, MAX_BOUNCE_TAIL_SECONDS)
    } else {
        0.0
    };
    let mut solo = project.clone();
    for t in &mut solo.tracks {
        t.solo = tracks.contains(&t.id);
        if t.solo {
            t.mute = false;
        }
    }
    solo.master = studio_core::Bus::default();
    // The master fader's automation is part of the master too.
    solo.automation
        .retain(|l| l.target != studio_core::AutomationTarget::MasterVolume);
    let seconds = project.beats_to_seconds(from_beats + length_beats)
        - project.beats_to_seconds(from_beats)
        + tail;
    Some(render_with(syncer, &solo, from_beats, Some(seconds)))
}

#[cfg(test)]
mod bounce_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_render_reports_progress_and_can_be_cancelled() {
        let p = Project::default();
        let mut seen = Vec::new();
        let out = render_with_progress(&mut Syncer::new(8_000.0), &p, 0.0, Some(2.0), |f| {
            seen.push(f);
            true
        })
        .unwrap();
        assert_eq!(out.len(), 16_000);
        // Every half second, then done.
        assert_eq!(seen.len(), 4, "{seen:?}");
        assert!(seen.windows(2).all(|w| w[0] < w[1]) && seen[0] > 0.2 && seen[3] == 1.0);
        let mut calls = 0;
        let cancelled = render_with_progress(&mut Syncer::new(8_000.0), &p, 0.0, Some(2.0), |_| {
            calls += 1;
            calls < 2
        });
        assert!(cancelled.is_none());
        assert_eq!(calls, 2);
    }

    /// A synth playing a note into a delay return, with the bench's shape of tail.
    fn profile_session() -> Session {
        let me = Actor::agent("test");
        let mut s = Session::new(Project::default());
        let run = |s: &mut Session, c: Command| s.execute(&me, Source::Api, c).unwrap().created;
        let t = run(
            &mut s,
            Command::AddTrack {
                name: "Pad".into(),
                kind: TrackKind::Instrument,
                color: None,
                index: None,
            },
        )[0];
        run(
            &mut s,
            Command::SetInstrument {
                track: t,
                kind: "synth.basic".into(),
                name: None,
            },
        );
        let clip = run(
            &mut s,
            Command::AddMidiClip {
                track: t,
                start: 0.0,
                length: 2.0,
                name: None,
            },
        )[0];
        run(
            &mut s,
            Command::AddNotes {
                clip,
                notes: vec![NoteSpec {
                    pitch: 60,
                    start: 0.0,
                    length: 0.5,
                    velocity: 0.8,
                }],
            },
        );
        // The pad's chain runs every oversampled device and the noise models, so the knobs that
        // change the live sound are all in the session.
        for kind in [
            "fx.drive",
            "fx.clipper",
            "fx.exciter",
            "fx.filter",
            "fx.tape",
            "fx.chorus",
            "fx.lofi",
        ] {
            run(
                &mut s,
                Command::AddEffect {
                    track: Some(t),
                    kind: kind.into(),
                    name: None,
                    index: None,
                },
            );
        }
        // An FM voice with eight keys down at once: past the live voice cap of four.
        let keys = run(
            &mut s,
            Command::AddTrack {
                name: "Keys".into(),
                kind: TrackKind::Instrument,
                color: None,
                index: None,
            },
        )[0];
        run(
            &mut s,
            Command::SetInstrument {
                track: keys,
                kind: "synth.dx".into(),
                name: None,
            },
        );
        let clip = run(
            &mut s,
            Command::AddMidiClip {
                track: keys,
                start: 0.0,
                length: 2.0,
                name: None,
            },
        )[0];
        let chord = [48, 52, 55, 59, 60, 64, 67, 72]
            .into_iter()
            .map(|pitch| NoteSpec {
                pitch,
                start: 0.0,
                length: 2.0,
                velocity: 0.7,
            })
            .collect();
        run(&mut s, Command::AddNotes { clip, notes: chord });
        let ret = run(
            &mut s,
            Command::AddTrack {
                name: "Echo".into(),
                kind: TrackKind::Return,
                color: None,
                index: None,
            },
        )[0];
        run(
            &mut s,
            Command::AddEffect {
                track: Some(ret),
                kind: "fx.delay".into(),
                name: None,
                index: None,
            },
        );
        run(
            &mut s,
            Command::SetSend {
                track: t,
                target: ret,
                level_db: 0.0,
                pre_fader: false,
            },
        );
        s
    }

    /// Whether the offline render of `s` is bit-identical to the one of the first profile's.
    #[test]
    fn the_offline_render_is_the_same_whatever_the_live_profile() {
        let s = profile_session();
        let hash = |out: &Stereo| {
            out.left
                .iter()
                .chain(&out.right)
                .fold(0xcbf2_9ce4_8422_2325u64, |h, x| {
                    (h ^ x.to_bits() as u64).wrapping_mul(0x100_0000_01b3)
                })
        };
        let mut hashes = Vec::new();
        for profile in crate::profile::Profile::ALL {
            // The live path plays a second, then runs stopped for 12 s: long enough for a
            // sleeping return, where the profile allows one.
            let (mut ctl, mut proc) = crate::realtime::channel(48_000.0);
            ctl.set_profile(profile);
            ctl.set_project(s.project());
            ctl.play();
            let mut buf = vec![0f32; 2 * 256];
            for _ in 0..188 {
                ctl.poll();
                proc.process(&mut buf, 2);
            }
            ctl.stop();
            for _ in 0..(60 * 48_000 / 256) {
                proc.process(&mut buf, 2);
            }
            let out = render_with_progress(
                &mut Syncer::new(48_000.0),
                s.project(),
                0.0,
                Some(3.0),
                |_| true,
            )
            .unwrap();
            hashes.push(hash(&out));
        }
        assert!(
            hashes.windows(2).all(|w| w[0] == w[1]),
            "offline renders differ by profile: {hashes:x?}"
        );
    }

    #[test]
    fn a_non_finite_block_is_muted() {
        let (mut l, mut r) = (vec![0.5f32; 8], vec![0.25f32; 8]);
        assert!(!mute_if_non_finite(&mut l, &mut r));
        assert_eq!((l[0], r[0]), (0.5, 0.25));
        r[5] = f32::NEG_INFINITY;
        assert!(mute_if_non_finite(&mut l, &mut r));
        assert!(l.iter().chain(&r).all(|x| *x == 0.0));
        l[2] = f32::NAN;
        assert!(mute_if_non_finite(&mut l, &mut r));
        assert_eq!(l[2], 0.0);
    }
    use studio_core::{Actor, Command, Id, NoteSpec, Session, Source, TrackKind};

    #[test]
    fn out_of_range_starts_and_lengths_stay_bounded() {
        let p = Project::default();
        // A start far before 0 used to ask for ~1e300 seconds (a capacity-overflow panic).
        assert_eq!(render(&p, 1000, -1e300, None).len(), 2000);
        assert_eq!(render(&p, 1000, f64::NAN, Some(0.5)).len(), 500);
        assert_eq!(render(&p, 10, 0.0, Some(1e12)).len(), 36_000);
        assert!(render(&p, 1000, 0.0, Some(f64::INFINITY)).is_empty());
        assert!(render(&p, 1000, 0.0, Some(-3.0)).is_empty());
    }

    #[test]
    fn renders_a_clip_and_silence_after_it() {
        let me = Actor::agent("test");
        let mut s = Session::new(Project::default());
        let t = s
            .execute(
                &me,
                Source::Api,
                Command::AddTrack {
                    name: "A".into(),
                    kind: TrackKind::Instrument,
                    color: None,
                    index: None,
                },
            )
            .unwrap()
            .created[0];
        s.execute(
            &me,
            Source::Api,
            Command::SetInstrument {
                track: t,
                kind: "synth.basic".into(),
                name: None,
            },
        )
        .unwrap();
        let c = s
            .execute(
                &me,
                Source::Api,
                Command::AddMidiClip {
                    track: t,
                    start: 0.0,
                    length: 2.0,
                    name: None,
                },
            )
            .unwrap()
            .created[0];
        s.execute(
            &me,
            Source::Api,
            Command::AddNotes {
                clip: c,
                notes: vec![NoteSpec {
                    pitch: 57,
                    start: 0.0,
                    length: 1.0,
                    velocity: 1.0,
                }],
            },
        )
        .unwrap();
        let audio = render(s.project(), 48_000, 0.0, Some(3.0));
        let a = analysis::analyze(&audio);
        assert!(a.peak_db > -30.0, "{a:?}");
        // 120 bpm: the note ends at 0.5 s, release 0.3 s. The last second is silent.
        let tail = &audio.left[2 * 48_000..];
        assert!(tail.iter().all(|x| x.abs() < 1e-3));
    }
    #[test]
    fn a_drum_machine_plays_its_pattern_with_no_clips() {
        let me = Actor::agent("test");
        let mut s = Session::new(Project::default());
        let add = |s: &mut Session, c: Command| s.execute(&me, Source::Api, c).unwrap().created;
        let t = add(
            &mut s,
            Command::AddTrack {
                name: "Beat".into(),
                kind: TrackKind::Instrument,
                color: None,
                index: None,
            },
        )[0];
        let d = add(
            &mut s,
            Command::SetInstrument {
                track: t,
                kind: "synth.drummachine".into(),
                name: None,
            },
        )[0];
        // A kick on every beat; at 120 bpm a step is 6000 frames, a beat 24000.
        add(
            &mut s,
            Command::SetDeviceData {
                device: d,
                key: "pattern.A".into(),
                value: "1:x...x...x...x...".into(),
            },
        );
        let audio = render(s.project(), 48_000, 0.0, Some(2.0));
        let onsets: Vec<usize> = (1..audio.left.len())
            .filter(|&i| audio.left[i - 1] == 0.0 && audio.left[i].abs() > 1e-4)
            .collect();
        let starts: Vec<usize> = (0..4).map(|b| b * 24_000).collect();
        for b in &starts {
            let hit = &audio.left[*b..*b + 2_400];
            assert!(hit.iter().any(|x| x.abs() > 0.05), "a kick at {b}");
        }
        // Silent just before each beat after the first: the kick of the beat before has died.
        assert!(audio.left[24_000 - 10..24_000]
            .iter()
            .all(|x| x.abs() < 0.05));
        assert!(onsets.iter().all(|i| *i < 4 * 24_000), "{onsets:?}");
    }
    #[test]
    fn long_renders_keep_playing_to_the_end() {
        let me = Actor::agent("test");
        let mut s = Session::new(Project::default());
        let add = |s: &mut Session, c: Command| s.execute(&me, Source::Api, c).unwrap().created;
        add(&mut s, Command::SetTempo { bpm: 150.0 });
        let t = add(
            &mut s,
            Command::AddTrack {
                name: "A".into(),
                kind: TrackKind::Instrument,
                color: None,
                index: None,
            },
        )[0];
        add(
            &mut s,
            Command::SetInstrument {
                track: t,
                kind: "synth.basic".into(),
                name: None,
            },
        );
        // 70 one-bar clips of quarter notes: 112 s at 150 bpm.
        for bar in 0..70 {
            let c = add(
                &mut s,
                Command::AddMidiClip {
                    track: t,
                    start: bar as f64 * 4.0,
                    length: 4.0,
                    name: None,
                },
            )[0];
            let notes = (0..4)
                .map(|i| NoteSpec {
                    pitch: 60,
                    start: i as f64,
                    length: 1.0,
                    velocity: 0.8,
                })
                .collect();
            add(&mut s, Command::AddNotes { clip: c, notes });
        }
        let audio = render(s.project(), 48_000, 0.0, None);
        let quiet: Vec<usize> = audio.left[..112 * 48_000]
            .chunks(48_000)
            .enumerate()
            .filter(|(_, c)| c.iter().map(|x| x.abs()).fold(0.0, f32::max) < 1e-3)
            .map(|(i, _)| i)
            .collect();
        assert!(quiet.is_empty(), "silent seconds: {quiet:?}");
    }

    #[test]
    fn an_offline_render_sounds_the_same_without_the_muted_tracks() {
        let me = Actor::agent("test");
        let mut s = Session::new(Project::default());
        let add = |s: &mut Session, c: Command| s.execute(&me, Source::Api, c).unwrap().created;
        let mut tracks = Vec::new();
        for (i, name) in ["Kick", "Bass", "Pad"].into_iter().enumerate() {
            let t = add(
                &mut s,
                Command::AddTrack {
                    name: name.into(),
                    kind: TrackKind::Instrument,
                    color: None,
                    index: None,
                },
            )[0];
            add(
                &mut s,
                Command::SetInstrument {
                    track: t,
                    kind: "synth.basic".into(),
                    name: None,
                },
            );
            let c = add(
                &mut s,
                Command::AddMidiClip {
                    track: t,
                    start: 0.0,
                    length: 4.0,
                    name: None,
                },
            )[0];
            add(
                &mut s,
                Command::AddNotes {
                    clip: c,
                    notes: (0..4)
                        .map(|b| NoteSpec {
                            pitch: 48 + 7 * i as u8,
                            start: b as f64,
                            length: 0.5,
                            velocity: 0.8,
                        })
                        .collect(),
                },
            );
            tracks.push(t);
        }
        // The bass ducks under the kick through a sidechain compressor.
        let comp = add(
            &mut s,
            Command::AddEffect {
                track: Some(tracks[1]),
                kind: "fx.compressor".into(),
                index: None,
                name: None,
            },
        )[0];
        s.execute(
            &me,
            Source::Api,
            Command::SetSidechain {
                device: comp,
                source: Some(tracks[0]),
            },
        )
        .unwrap();
        // Kick and pad muted: the kick still keys the bass, the pad is left out.
        for t in [tracks[0], tracks[2]] {
            s.execute(
                &me,
                Source::Api,
                Command::SetTrackMute {
                    track: t,
                    mute: true,
                },
            )
            .unwrap();
        }
        let muted = render(s.project(), 48_000, 0.0, Some(1.0));
        let mut live = Renderer::new(48_000.0);
        let mut syncer = Syncer::new(48_000.0);
        drop(live.apply(syncer.prepare(s.project())));
        let (mut l, mut r) = (vec![0.0; 48_000], vec![0.0; 48_000]);
        let mut pos = 0;
        while pos < l.len() {
            let n = BLOCK.min(l.len() - pos);
            let beats = pos as f64 * s.project().tempo_bpm / 60.0 / 48_000.0;
            live.render_block(beats, &mut l[pos..pos + n], &mut r[pos..pos + n]);
            pos += n;
        }
        assert!(muted.left.iter().any(|x| x.abs() > 1e-3), "the bass plays");
        let diff = muted
            .left
            .iter()
            .zip(&l)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        assert!(
            diff < 1e-6,
            "skipping the unheard pad changes nothing: {diff}"
        );
    }

    #[test]
    fn delay_compensation_lines_tracks_up_with_the_slowest_chain() {
        let me = Actor::agent("test");
        let mut s = Session::new(Project::default());
        let add = |s: &mut Session, c: Command| s.execute(&me, Source::Api, c).unwrap().created;
        let mut tracks = Vec::new();
        for name in ["Limited", "Dry"] {
            let t = add(
                &mut s,
                Command::AddTrack {
                    name: name.into(),
                    kind: TrackKind::Instrument,
                    color: None,
                    index: None,
                },
            )[0];
            add(
                &mut s,
                Command::SetInstrument {
                    track: t,
                    kind: "synth.basic".into(),
                    name: None,
                },
            );
            let c = add(
                &mut s,
                Command::AddMidiClip {
                    track: t,
                    start: 0.0,
                    length: 2.0,
                    name: None,
                },
            )[0];
            add(
                &mut s,
                Command::AddNotes {
                    clip: c,
                    notes: vec![NoteSpec {
                        pitch: 60,
                        start: 0.5,
                        length: 0.5,
                        velocity: 0.5,
                    }],
                },
            );
            tracks.push(t);
        }
        // A lookahead limiter (1.5 ms default: 72 frames at 48 kHz) on the first track only.
        add(
            &mut s,
            Command::AddEffect {
                track: Some(tracks[0]),
                kind: "fx.limiter".into(),
                index: None,
                name: None,
            },
        );
        let onset_with_only = |s: &mut Session, t: Id| {
            for &other in &tracks {
                s.execute(
                    &me,
                    Source::Api,
                    Command::SetTrackMute {
                        track: other,
                        mute: other != t,
                    },
                )
                .unwrap();
            }
            let audio = render(s.project(), 48_000, 0.0, Some(1.0));
            audio.left.iter().position(|x| x.abs() > 1e-4).unwrap()
        };
        let limited = onset_with_only(&mut s, tracks[0]);
        let dry = onset_with_only(&mut s, tracks[1]);
        // The note is at 0.25 s; both arrive together, on time: the bounce drops the 72 frames
        // the limiter's lookahead holds everything back.
        assert_eq!(limited, dry);
        assert!((12_000..12_000 + 8).contains(&dry), "{dry}");
    }

    #[test]
    fn an_audio_clip_renders_its_sample_at_its_place() {
        let dir = std::env::temp_dir().join(format!("studio-clip-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let tone = Stereo {
            sample_rate: 44_100,
            left: vec![0.5; 44_100],
            right: vec![0.5; 44_100],
        };
        wav::write(&dir.join("hit.wav"), &tone).unwrap();
        let me = Actor::agent("test");
        let mut s = Session::new(Project::default());
        let t = s
            .execute(
                &me,
                Source::Api,
                Command::AddTrack {
                    name: "Audio".into(),
                    kind: TrackKind::Audio,
                    color: None,
                    index: None,
                },
            )
            .unwrap()
            .created[0];
        s.execute(
            &me,
            Source::Api,
            Command::AddAudioClip {
                track: t,
                start: 2.0,
                length: 1.0,
                source: "hit.wav".into(),
                name: None,
            },
        )
        .unwrap();
        let mut sy = Syncer::new(48_000.0);
        sy.samples().set_base_dir(Some(dir.clone()));
        let audio = render_with(&mut sy, s.project(), 0.0, Some(2.0));
        // 120 bpm: beats 2..3 are 1.0..1.5 s. Constant-power pan at centre is unity gain.
        assert!(audio.left[..48_000].iter().all(|x| *x == 0.0));
        assert!(
            (audio.left[60_000] - 0.5).abs() < 1e-3,
            "{}",
            audio.left[60_000]
        );
        assert!(audio.left[72_100..].iter().all(|x| *x == 0.0));
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn tempo_changes_move_notes_in_time() {
        let me = Actor::agent("test");
        let mut s = Session::new(Project::default());
        let add = |s: &mut Session, c: Command| s.execute(&me, Source::Api, c).unwrap().created;
        let t = add(
            &mut s,
            Command::AddTrack {
                name: "A".into(),
                kind: TrackKind::Instrument,
                color: None,
                index: None,
            },
        )[0];
        add(
            &mut s,
            Command::SetInstrument {
                track: t,
                kind: "synth.basic".into(),
                name: None,
            },
        );
        let c = add(
            &mut s,
            Command::AddMidiClip {
                track: t,
                start: 0.0,
                length: 12.0,
                name: None,
            },
        )[0];
        let note = |start| NoteSpec {
            pitch: 69,
            start,
            length: 0.25,
            velocity: 1.0,
        };
        add(
            &mut s,
            Command::AddNotes {
                clip: c,
                notes: vec![note(8.0)],
            },
        );
        // 120 bpm for 4 beats (2 s), then 60 bpm: beat 8 is at 6 s.
        add(
            &mut s,
            Command::AddTempoChange {
                beat: 4.0,
                bpm: 60.0,
            },
        );
        let sr = 1000;
        let audio = render(s.project(), sr, 0.0, None);
        // 12 beats = 2 s + 8 s, plus the 2 s tail.
        assert_eq!(audio.len(), 12 * sr as usize);
        let onset = audio.left.iter().position(|x| x.abs() > 1e-4).unwrap();
        assert!((6000..6010).contains(&onset), "onset at frame {onset}");
        // From beat 6 (4 s), the note is 2 s in.
        let later = render(s.project(), sr, 6.0, Some(3.0));
        let onset = later.left.iter().position(|x| x.abs() > 1e-4).unwrap();
        assert!((2000..2010).contains(&onset), "onset at frame {onset}");
    }

    #[test]
    fn a_new_effect_starts_at_its_parameters() {
        let me = Actor::agent("test");
        let mut s = Session::new(Project::default());
        let add = |s: &mut Session, c: Command| s.execute(&me, Source::Api, c).unwrap().created;
        let t = add(
            &mut s,
            Command::AddTrack {
                name: "A".into(),
                kind: TrackKind::Instrument,
                color: None,
                index: None,
            },
        )[0];
        add(
            &mut s,
            Command::SetInstrument {
                track: t,
                kind: "synth.basic".into(),
                name: None,
            },
        );
        let c = add(
            &mut s,
            Command::AddMidiClip {
                track: t,
                start: 0.0,
                length: 4.0,
                name: None,
            },
        )[0];
        let notes = vec![NoteSpec {
            pitch: 60,
            start: 0.0,
            length: 4.0,
            velocity: 1.0,
        }];
        add(&mut s, Command::AddNotes { clip: c, notes });
        let peak = |a: &Stereo, from: usize, to: usize| {
            a.left[from..to].iter().fold(0f32, |m, x| m.max(x.abs()))
        };
        let dry = render(s.project(), 48_000, 0.0, Some(1.0));
        let fx = add(
            &mut s,
            Command::AddEffect {
                track: None,
                kind: "fx.utility".into(),
                name: None,
                index: None,
            },
        )[0];
        add(
            &mut s,
            Command::SetParam {
                device: fx,
                param: "gain".into(),
                value: -20.0,
            },
        );
        let wet = render(s.project(), 48_000, 0.0, Some(1.0));
        // The first 20 ms are already 20 dB down, as is the rest.
        for (from, to) in [(0, 960), (24_000, 48_000)] {
            let ratio = peak(&wet, from, to) / peak(&dry, from, to);
            assert!((ratio - 0.1).abs() < 0.01, "{from}..{to}: {ratio}");
        }
    }

    #[test]
    fn a_frozen_track_plays_its_render_instead_of_its_devices() {
        let dir = std::env::temp_dir().join(format!("studio-freeze-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let me = Actor::agent("test");
        let mut s = Session::new(Project::default());
        let add = |s: &mut Session, c: Command| s.execute(&me, Source::Api, c).unwrap().created;
        let t = add(
            &mut s,
            Command::AddTrack {
                name: "Synth".into(),
                kind: TrackKind::Instrument,
                color: None,
                index: None,
            },
        )[0];
        add(
            &mut s,
            Command::SetInstrument {
                track: t,
                kind: "synth.basic".into(),
                name: None,
            },
        );
        let c = add(
            &mut s,
            Command::AddMidiClip {
                track: t,
                start: 0.0,
                length: 2.0,
                name: None,
            },
        )[0];
        add(
            &mut s,
            Command::AddNotes {
                clip: c,
                notes: vec![NoteSpec {
                    pitch: 60,
                    start: 0.0,
                    length: 1.0,
                    velocity: 0.8,
                }],
            },
        );
        add(
            &mut s,
            Command::SetTrackVolume {
                track: t,
                volume_db: -6.0,
            },
        );
        let sr = 48_000.0;
        let live = render(s.project(), 48_000, 0.0, Some(2.0));
        let mut sy = Syncer::new(sr);
        sy.samples().set_base_dir(Some(dir.clone()));
        let frozen = render_freeze(&mut sy, s.project(), t).unwrap();
        wav::write(&dir.join("frozen.wav"), &frozen).unwrap();
        add(
            &mut s,
            Command::FreezeTrack {
                track: t,
                source: "frozen.wav".into(),
            },
        );
        // The frozen track's notes are gone: only the frozen audio can sound.
        add(&mut s, Command::RemoveClip { clip: c });
        let played = render_with(&mut sy, s.project(), 0.0, Some(2.0));
        // Same sound, fader still applied.
        let diff = live
            .left
            .iter()
            .zip(&played.left)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f32::max);
        assert!(analysis::analyze(&live).peak_db > -40.0);
        assert!(diff < 1e-4, "max difference {diff}");
        // From the middle, it picks up in the file at the same place.
        let mid = render_with(&mut sy, s.project(), 1.0, Some(0.5));
        let live_mid = &live.left[24_000..48_000];
        let d = live_mid
            .iter()
            .zip(&mid.left)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f32::max);
        assert!(d < 1e-4, "max difference {d}");
        std::fs::remove_dir_all(dir).ok();
    }
}
