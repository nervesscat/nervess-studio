//! The audio engine: turns a [`Project`] into sound.
//!
//! [`Renderer`] owns the live device instances (one per device id) and renders blocks from a
//! transport position; [`Syncer`] keeps it in step with the project without allocating on the
//! audio thread. Offline rendering ([`render`]) and the realtime output drive the same renderer.

pub mod analysis;
pub mod meters;
#[cfg(feature = "realtime")]
pub mod output;
pub mod realtime;
pub mod renderer;
pub mod samples;
pub mod wav;

pub use meters::{MeterFrame, MeterLevels, Meters};
#[cfg(feature = "realtime")]
pub use output::{AudioEngine, EngineError, OutputInfo};
pub use realtime::{Controller, Monitor, Processor, TransportState};
pub use renderer::{Garbage, Level, Prepared, Renderer, Syncer, BLOCK};
use studio_core::Project;
use studio_device::DeviceInfo;

/// Every device type the engine can instantiate, built-in instruments and effects.
pub fn device_infos() -> Vec<&'static DeviceInfo> {
    studio_synths::infos().chain(studio_fx::infos()).collect()
}

pub fn device_info(kind: &str) -> Option<&'static DeviceInfo> {
    device_infos().into_iter().find(|i| i.kind == kind)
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

/// Renders a project offline from `from_beats` for `seconds` (default: to the end of the last
/// clip plus a two-second tail).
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
    let sample_rate = syncer.sample_rate() as u32;
    let seconds = seconds.unwrap_or_else(|| {
        (project.beats_to_seconds(project.length_beats() - from_beats)).max(0.0) + 2.0
    });
    let total = (seconds * sample_rate as f64).round() as usize;
    let mut r = Renderer::new(syncer.sample_rate());
    drop(r.apply(syncer.prepare(project)));
    let mut out = Stereo {
        sample_rate,
        left: vec![0.0; total],
        right: vec![0.0; total],
    };
    let beats_per_frame = project.tempo_bpm / 60.0 / sample_rate as f64;
    let mut pos = 0;
    while pos < total {
        let n = BLOCK.min(total - pos);
        let beats = from_beats + pos as f64 * beats_per_frame;
        let (l, rr) = (&mut out.left[pos..pos + n], &mut out.right[pos..pos + n]);
        r.render_block(beats, l, rr);
        pos += n;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use studio_core::{Actor, Command, NoteSpec, Session, Source, TrackKind};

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
}
