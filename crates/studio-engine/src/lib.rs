//! The audio engine: turns a [`Project`] into sound.
//!
//! [`Renderer`] owns the live device instances (one per device id), keeps them in step with the
//! project ([`Renderer::sync`]) and renders blocks from a transport position. Offline rendering
//! ([`render`]) and, later, the realtime output both drive the same renderer.

pub mod analysis;
pub mod wav;

use std::collections::HashMap;
use studio_core::{ClipContent, Device, Id, Project, TrackKind};
use studio_device::{db_to_gain, DeviceInfo, Effect, Instrument};

pub const BLOCK: usize = 256;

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

struct LiveInstrument {
    kind: String,
    params: Vec<(String, f32)>,
    data: std::collections::BTreeMap<String, String>,
    inner: Box<dyn Instrument>,
}

struct LiveEffect {
    kind: String,
    params: Vec<(String, f32)>,
    inner: Box<dyn Effect>,
}

pub struct Renderer {
    sample_rate: f32,
    instruments: HashMap<Id, LiveInstrument>,
    effects: HashMap<Id, LiveEffect>,
    /// Notes sounding per track: (pitch, end in beats).
    sounding: HashMap<Id, Vec<(u8, f64)>>,
    scratch: [Vec<f32>; 4],
}

impl Renderer {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            sample_rate,
            instruments: HashMap::new(),
            effects: HashMap::new(),
            sounding: HashMap::new(),
            scratch: std::array::from_fn(|_| vec![0.0; BLOCK]),
        }
    }

    /// Creates, drops and updates device instances to match the project. Allocates: call it off
    /// the audio thread, or between blocks offline.
    pub fn sync(&mut self, project: &Project) {
        let mut seen_inst = Vec::new();
        let mut seen_fx = Vec::new();
        for t in &project.tracks {
            if let Some(d) = &t.instrument {
                seen_inst.push(d.id);
                self.sync_instrument(d);
            }
            for d in &t.bus.effects {
                seen_fx.push(d.id);
                self.sync_effect(d);
            }
        }
        for d in &project.master.effects {
            seen_fx.push(d.id);
            self.sync_effect(d);
        }
        self.instruments.retain(|id, _| seen_inst.contains(id));
        self.effects.retain(|id, _| seen_fx.contains(id));
    }

    fn sync_instrument(&mut self, d: &Device) {
        let sr = self.sample_rate;
        let fresh = !matches!(self.instruments.get(&d.id), Some(l) if l.kind == d.kind);
        if fresh {
            let made = studio_synths::create(&d.kind, sr)
                .or_else(|| hosted(&d.kind, |k| studio_host::create_instrument(k, sr)));
            let Some(inner) = made else {
                return;
            };
            self.instruments.insert(
                d.id,
                LiveInstrument {
                    kind: d.kind.clone(),
                    params: Vec::new(),
                    data: Default::default(),
                    inner,
                },
            );
        }
        let live = self.instruments.get_mut(&d.id).unwrap();
        let params: Vec<(String, f32)> = d.params.iter().map(|(k, v)| (k.clone(), *v)).collect();
        if fresh || live.params != params {
            reset_params(live.inner.info(), &live.params, &params, |k, v| {
                live.inner.set_param(k, v)
            });
            live.params = params;
        }
        if live.data != d.data {
            for k in live.data.keys().filter(|k| !d.data.contains_key(*k)) {
                live.inner.set_data(k, "");
            }
            for (k, v) in d.data.iter().filter(|(k, v)| live.data.get(*k) != Some(*v)) {
                live.inner.set_data(k, v);
            }
            live.data = d.data.clone();
        }
    }

    fn sync_effect(&mut self, d: &Device) {
        let sr = self.sample_rate;
        let fresh = !matches!(self.effects.get(&d.id), Some(l) if l.kind == d.kind);
        if fresh {
            let made = studio_fx::create(&d.kind, sr)
                .or_else(|| hosted(&d.kind, |k| studio_host::create_effect(k, sr)));
            let Some(inner) = made else {
                return;
            };
            self.effects.insert(
                d.id,
                LiveEffect {
                    kind: d.kind.clone(),
                    params: Vec::new(),
                    inner,
                },
            );
        }
        let live = self.effects.get_mut(&d.id).unwrap();
        let params: Vec<(String, f32)> = d.params.iter().map(|(k, v)| (k.clone(), *v)).collect();
        if fresh || live.params != params {
            reset_params(live.inner.info(), &live.params, &params, |k, v| {
                live.inner.set_param(k, v)
            });
            live.params = params;
        }
    }

    /// Stops all notes and clears effect tails (on stop or seek).
    pub fn panic(&mut self) {
        for i in self.instruments.values_mut() {
            i.inner.all_notes_off();
        }
        for e in self.effects.values_mut() {
            e.inner.reset();
        }
        self.sounding.clear();
    }

    /// Renders `left.len()` frames (at most [`BLOCK`]) starting at `start_beats`, adding the mix
    /// into `left`/`right`.
    pub fn render_block(
        &mut self,
        project: &Project,
        start_beats: f64,
        left: &mut [f32],
        right: &mut [f32],
    ) {
        let frames = left.len().min(BLOCK);
        let beats_per_frame = project.tempo_bpm / 60.0 / self.sample_rate as f64;
        let end_beats = start_beats + frames as f64 * beats_per_frame;
        let any_solo = project.tracks.iter().any(|t| t.solo);

        for track in &project.tracks {
            let audible = !track.mute && (!any_solo || track.solo);
            let [tl, tr, ..] = &mut self.scratch;
            tl[..frames].fill(0.0);
            tr[..frames].fill(0.0);

            if track.kind == TrackKind::Instrument {
                if let Some(inst) = track
                    .instrument
                    .as_ref()
                    .and_then(|d| self.instruments.get_mut(&d.id))
                {
                    // Note events inside this block, rendered in sub-blocks so timing is exact.
                    let mut events: Vec<(usize, bool, u8, f32)> = Vec::new();
                    let sounding = self.sounding.entry(track.id).or_default();
                    for clip in project.clips.iter().filter(|c| c.track == track.id) {
                        let ClipContent::Midi { notes } = &clip.content else {
                            continue;
                        };
                        for n in notes {
                            let on = clip.start + n.start;
                            if n.start >= clip.length {
                                continue;
                            }
                            if on >= start_beats && on < end_beats {
                                let off = clip.start + (n.start + n.length).min(clip.length);
                                let at = ((on - start_beats) / beats_per_frame) as usize;
                                events.push((at.min(frames - 1), true, n.pitch, n.velocity));
                                sounding.push((n.pitch, off));
                            }
                        }
                    }
                    sounding.retain(|&(pitch, off)| {
                        if off < end_beats {
                            let at = ((off - start_beats).max(0.0) / beats_per_frame) as usize;
                            events.push((at.min(frames - 1), false, pitch, 0.0));
                            false
                        } else {
                            true
                        }
                    });
                    // Offs before ons at the same frame, so retriggers work.
                    events.sort_by_key(|&(at, on, ..)| (at, on));
                    let mut pos = 0;
                    for (at, on, pitch, vel) in events {
                        if at > pos {
                            inst.inner.render(&mut tl[pos..at], &mut tr[pos..at]);
                            pos = at;
                        }
                        if on {
                            inst.inner.note_on(pitch, vel);
                        } else {
                            inst.inner.note_off(pitch);
                        }
                    }
                    inst.inner
                        .render(&mut tl[pos..frames], &mut tr[pos..frames]);
                }
            }
            // Audio clips: rendered by the sample player (not yet implemented).

            for d in &track.bus.effects {
                if d.bypass {
                    continue;
                }
                if let Some(fx) = self.effects.get_mut(&d.id) {
                    fx.inner.process(&mut tl[..frames], &mut tr[..frames]);
                }
            }
            if audible {
                let (gl, gr) = pan_gains(track.bus.pan, db_to_gain(track.bus.volume_db));
                for i in 0..frames {
                    left[i] += tl[i] * gl;
                    right[i] += tr[i] * gr;
                }
            }
        }

        for d in &project.master.effects {
            if d.bypass {
                continue;
            }
            if let Some(fx) = self.effects.get_mut(&d.id) {
                fx.inner.process(&mut left[..frames], &mut right[..frames]);
            }
        }
        let g = db_to_gain(project.master.volume_db);
        for i in 0..frames {
            left[i] *= g;
            right[i] *= g;
        }
    }
}

/// Loads a hosted plugin for a `clap:` / `vst3:` kind. A failure is reported once (the host
/// remembers it and does not retry until a rescan) and leaves the slot silent.
fn hosted<T>(kind: &str, make: impl FnOnce(&str) -> Result<T, String>) -> Option<T> {
    if !studio_host::is_hosted_kind(kind) {
        return None;
    }
    let first = studio_host::load_error(kind).is_none();
    match make(kind) {
        Ok(d) => Some(d),
        Err(e) => {
            if first {
                eprintln!("{kind}: {e}");
            }
            None
        }
    }
}

/// Applies changed parameters; ones removed from the project go back to their default.
fn reset_params(
    info: &DeviceInfo,
    old: &[(String, f32)],
    new: &[(String, f32)],
    mut set: impl FnMut(&str, f32),
) {
    for (k, _) in old {
        if !new.iter().any(|(n, _)| n == k) {
            if let Some(p) = info.params.iter().find(|p| p.id == k) {
                set(k, p.default);
            }
        }
    }
    for (k, v) in new {
        set(k, *v);
    }
}

/// Constant-power pan.
fn pan_gains(pan: f32, gain: f32) -> (f32, f32) {
    let a = (pan.clamp(-1.0, 1.0) + 1.0) * std::f32::consts::FRAC_PI_4;
    (
        a.cos() * gain * std::f32::consts::SQRT_2,
        a.sin() * gain * std::f32::consts::SQRT_2,
    )
}

/// Renders a project offline from `from_beats` for `seconds` (default: to the end of the last
/// clip plus a two-second tail).
pub fn render(
    project: &Project,
    sample_rate: u32,
    from_beats: f64,
    seconds: Option<f64>,
) -> Stereo {
    let seconds = seconds.unwrap_or_else(|| {
        (project.beats_to_seconds(project.length_beats() - from_beats)).max(0.0) + 2.0
    });
    let total = (seconds * sample_rate as f64).round() as usize;
    let mut r = Renderer::new(sample_rate as f32);
    r.sync(project);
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
        r.render_block(project, beats, l, rr);
        pos += n;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use studio_core::{Actor, Command, NoteSpec, Session, Source};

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
}
