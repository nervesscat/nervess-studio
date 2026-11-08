//! Render-ahead for warped and transposed audio clips.
//!
//! Stretching is far too heavy for the audio thread, so a clip that needs it is rendered whole,
//! off the audio thread, into a buffer that lines up with the arrangement from the clip's start:
//! the audio thread then plays that buffer like any sample (see [`crate::samples`]). A render is
//! keyed by everything that shapes it (the sample, the time map through the warp and the tempo
//! map, the pitch and mode), so moving a clip or an unrelated edit reuses it, and an edit that
//! does change it renders again while the previous render of that clip keeps playing.
//!
//! Offline renders stretch in place; the realtime controller's background cache stretches on a
//! thread of its own and only ever keeps the newest job per clip.

use crate::Stereo;
use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::sync::{mpsc, Arc};
use studio_core::{Beats, Clip, ClipContent, Id, Project, Warp, WarpMode};
use studio_dsp::stretch::{stretch_mapped, StretchMode, StretchSettings};

/// Output frames between points of the time map handed to the stretcher (linear in between,
/// which is exact inside a warp segment at a steady tempo).
const STEP: usize = 64;

/// Extra audio rendered past the clip's end, so the edge fade has something to fade.
const TAIL_SECONDS: f64 = 0.05;

/// A clip's stretch, described completely: rendering it again gives the same audio.
pub(crate) struct Job {
    pub key: u64,
    pub clip: Id,
    sample: Arc<Stereo>,
    /// Source frame at each `STEP` output frames.
    points: Vec<f64>,
    frames: usize,
    settings: StretchSettings,
    /// Render from the sample played backwards (a reversed clip): `points` are then positions
    /// in the reversed sample.
    reversed: bool,
}

impl Job {
    /// The job for `clip` if it is an audio clip that needs stretching, given its sample.
    pub fn new(clip: &Clip, project: &Project, sample: &Arc<Stereo>) -> Option<Job> {
        let ClipContent::Audio {
            offset_seconds,
            warp,
            props,
            ..
        } = &clip.content
        else {
            return None;
        };
        if !warp.needs_render() || sample.is_empty() {
            return None;
        }
        let rate = sample.sample_rate as f64;
        let start = project.beats_to_seconds(clip.start);
        let end = project.beats_to_seconds(clip.start + clip.length);
        let seconds = (end - start).max(0.0) + TAIL_SECONDS;
        let frames = (seconds * rate).ceil() as usize;
        if frames == 0 || frames > 60 * 60 * sample.sample_rate as usize {
            return None;
        }
        let map = warp.map(*offset_seconds, project.tempo_bpm);
        // Content second q plays file second q, or `reverse_anchor - q` reversed: in the sample
        // played backwards that is frame (len - 1) - (anchor - q) * rate, rising with q.
        let reversed = props.reversed;
        let shift = if reversed {
            (sample.len() - 1) as f64 - props.reverse_anchor * rate
        } else {
            0.0
        };
        let points: Vec<f64> = (0..=frames / STEP + 1)
            .map(|k| {
                let dt = (k * STEP) as f64 / rate;
                let s = if warp.enabled {
                    let beat: Beats = project.seconds_to_beats(start + dt) - clip.start;
                    map.seconds_at(beat)
                } else {
                    offset_seconds + dt
                };
                s * rate + shift
            })
            .collect();
        let settings = settings(warp, sample.sample_rate as f32);
        let mut h = DefaultHasher::new();
        (Arc::as_ptr(sample) as usize).hash(&mut h);
        frames.hash(&mut h);
        reversed.hash(&mut h);
        for p in &points {
            p.to_bits().hash(&mut h);
        }
        format!("{settings:?}").hash(&mut h);
        Some(Job {
            key: h.finish(),
            clip: clip.id,
            sample: sample.clone(),
            points,
            frames,
            settings,
            reversed,
        })
    }

    /// Renders the stretched clip (heavy: never on the audio thread).
    pub fn render(&self) -> Stereo {
        let points = &self.points;
        let last = points.len() - 1;
        let map = |i: f64| {
            let k = i / STEP as f64;
            let j = (k as usize).min(last - 1);
            let t = k - j as f64;
            points[j] + (points[j + 1] - points[j]) * t
        };
        let mut left = vec![0.0; self.frames];
        let mut right = vec![0.0; self.frames];
        let backwards = |x: &[f32]| x.iter().rev().copied().collect::<Vec<f32>>();
        let (in_l, in_r) = if self.reversed {
            (
                std::borrow::Cow::Owned(backwards(&self.sample.left)),
                std::borrow::Cow::Owned(backwards(&self.sample.right)),
            )
        } else {
            (
                std::borrow::Cow::Borrowed(&self.sample.left[..]),
                std::borrow::Cow::Borrowed(&self.sample.right[..]),
            )
        };
        stretch_mapped(&in_l, &in_r, &map, &mut left, &mut right, &self.settings);
        Stereo {
            sample_rate: self.sample.sample_rate,
            left,
            right,
        }
    }
}

/// The stretcher's settings for a clip's warp.
fn settings(warp: &Warp, sample_rate: f32) -> StretchSettings {
    let mode = match warp.mode {
        WarpMode::Tonal => StretchMode::Tonal,
        WarpMode::Beats => StretchMode::Beats,
        // Varispeed only means something when the clip follows the tempo; an unwarped clip
        // that is transposed keeps its timing.
        WarpMode::Repitch if warp.enabled => StretchMode::Repitch,
        WarpMode::Repitch => StretchMode::Tonal,
    };
    StretchSettings {
        mode,
        pitch_ratio: warp.pitch_ratio(),
        preserve_formants: warp.preserve_formants,
        sample_rate,
    }
}

/// A stretching thread: jobs go in, renders come back.
struct Worker {
    jobs: mpsc::Sender<Job>,
    results: mpsc::Receiver<(Id, u64, Arc<Stereo>)>,
    waiting: HashSet<u64>,
}

#[derive(Default)]
pub(crate) struct StretchCache {
    done: HashMap<u64, Arc<Stereo>>,
    /// Each clip's newest render, played while a newer one is on its way.
    latest: HashMap<Id, (u64, Arc<Stereo>)>,
    /// Keys asked for since the last [`StretchCache::retain_used`].
    used: HashSet<u64>,
    worker: Option<Worker>,
}

impl StretchCache {
    /// A cache that stretches on a thread of its own.
    pub fn background() -> Self {
        let (jobs, rx) = mpsc::channel::<Job>();
        let (tx, results) = mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("studio-stretch".into())
            .spawn(move || {
                while let Ok(first) = rx.recv() {
                    // Only the newest job of each clip: older ones are already out of date.
                    let mut newest: Vec<Job> = vec![first];
                    while let Ok(j) = rx.try_recv() {
                        newest.retain(|o| o.clip != j.clip);
                        newest.push(j);
                    }
                    for job in newest {
                        let audio = Arc::new(job.render());
                        if tx.send((job.clip, job.key, audio)).is_err() {
                            return;
                        }
                    }
                }
            });
        Self {
            worker: spawned.is_ok().then_some(Worker {
                jobs,
                results,
                waiting: HashSet::new(),
            }),
            ..Self::default()
        }
    }

    /// The render for `job`: done already, rendered now (in-place cache), or, for a background
    /// cache, asked for and answered with the clip's previous render meanwhile (if any).
    pub fn get(&mut self, job: Job) -> Option<Arc<Stereo>> {
        self.used.insert(job.key);
        if let Some(audio) = self.done.get(&job.key) {
            self.latest.insert(job.clip, (job.key, audio.clone()));
            return Some(audio.clone());
        }
        let clip = job.clip;
        let Some(worker) = &mut self.worker else {
            let audio = Arc::new(job.render());
            self.done.insert(job.key, audio.clone());
            self.latest.insert(clip, (job.key, audio.clone()));
            return Some(audio);
        };
        if worker.waiting.insert(job.key) && worker.jobs.send(job).is_err() {
            return None;
        }
        self.latest.get(&clip).map(|(_, a)| a.clone())
    }

    /// Takes in finished renders; true if any arrived.
    pub fn poll(&mut self) -> bool {
        let Some(worker) = &mut self.worker else {
            return false;
        };
        let mut any = false;
        while let Ok((clip, key, audio)) = worker.results.try_recv() {
            worker.waiting.remove(&key);
            self.latest.insert(clip, (key, audio.clone()));
            self.done.insert(key, audio);
            any = true;
        }
        any
    }

    pub fn is_rendering(&self) -> bool {
        self.worker.as_ref().is_some_and(|w| !w.waiting.is_empty())
    }

    /// Drops renders nothing asked for since the last call, and clips that are gone.
    pub fn retain_used(&mut self, clips: &HashSet<Id>) {
        let used = std::mem::take(&mut self.used);
        let waiting = self.worker.as_ref().map(|w| &w.waiting);
        self.done
            .retain(|k, _| used.contains(k) || waiting.is_some_and(|w| w.contains(k)));
        self.latest.retain(|c, _| clips.contains(c));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use studio_core::{Command, Session, Source, TrackKind};

    fn project_with_clip(warp: Option<Command>) -> (Project, Id) {
        let mut s = Session::new(Project::default());
        let me = studio_core::Actor::human();
        let t = s
            .execute(
                &me,
                Source::Ui,
                Command::AddTrack {
                    name: "A".into(),
                    kind: TrackKind::Audio,
                    color: None,
                    index: None,
                },
            )
            .unwrap()
            .created[0];
        let c = s
            .execute(
                &me,
                Source::Ui,
                Command::AddAudioClip {
                    track: t,
                    start: 2.0,
                    length: 2.0,
                    source: "a.wav".into(),
                    name: None,
                },
            )
            .unwrap()
            .created[0];
        if let Some(mut cmd) = warp {
            if let Command::SetAudioWarp { clip, .. } | Command::SetAudioPitch { clip, .. } =
                &mut cmd
            {
                *clip = c;
            }
            s.execute(&me, Source::Ui, cmd).unwrap();
        }
        (s.project().clone(), c)
    }

    fn sample() -> Arc<Stereo> {
        let n = 48_000;
        let tone: Vec<f32> = (0..n)
            .map(|i| (i as f32 * 440.0 * std::f32::consts::TAU / 48_000.0).sin() * 0.5)
            .collect();
        Arc::new(Stereo {
            sample_rate: 48_000,
            left: tone.clone(),
            right: tone,
        })
    }

    #[test]
    fn plain_clips_need_no_render() {
        let (p, c) = project_with_clip(None);
        assert!(Job::new(p.clip(c).unwrap(), &p, &sample()).is_none());
    }

    #[test]
    fn a_warped_clip_maps_through_its_original_tempo() {
        // The sample was played at 60 bpm, the project runs at 120: twice as fast.
        let (p, c) = project_with_clip(Some(Command::SetAudioWarp {
            clip: 0,
            enabled: Some(true),
            original_bpm: Some(60.0),
            mode: None,
        }));
        let job = Job::new(p.clip(c).unwrap(), &p, &sample()).unwrap();
        // 1 s into the clip (2 beats at 120) is 2 s into the sample.
        let k = 48_000 / STEP;
        assert!((job.points[k] - 96_000.0).abs() < 1e-6);
        assert_eq!(
            job.frames,
            48_000 + (TAIL_SECONDS * 48_000.0).ceil() as usize
        );
    }

    #[test]
    fn renders_are_reused_by_key_and_moving_the_clip_keeps_the_key() {
        let pitch = Command::SetAudioPitch {
            clip: 0,
            transpose: Some(3.0),
            cents: None,
            preserve_formants: None,
        };
        let (mut p, c) = project_with_clip(Some(pitch));
        let s = sample();
        let key = Job::new(p.clip(c).unwrap(), &p, &s).unwrap().key;
        p.clips[0].start = 6.0;
        assert_eq!(Job::new(p.clip(c).unwrap(), &p, &s).unwrap().key, key);
        let mut cache = StretchCache::default();
        let a = cache
            .get(Job::new(p.clip(c).unwrap(), &p, &s).unwrap())
            .unwrap();
        let b = cache
            .get(Job::new(p.clip(c).unwrap(), &p, &s).unwrap())
            .unwrap();
        assert!(Arc::ptr_eq(&a, &b));
        assert!(a.left.iter().any(|x| x.abs() > 0.1));
        cache.retain_used(&HashSet::new());
        cache.retain_used(&HashSet::new());
        assert!(cache.done.is_empty() && cache.latest.is_empty());
    }

    #[test]
    fn a_background_cache_plays_the_last_render_until_the_new_one_is_in() {
        let (p, c) = project_with_clip(Some(Command::SetAudioPitch {
            clip: 0,
            transpose: Some(2.0),
            cents: None,
            preserve_formants: None,
        }));
        let s = sample();
        let mut cache = StretchCache::background();
        assert!(cache
            .get(Job::new(p.clip(c).unwrap(), &p, &s).unwrap())
            .is_none());
        let t0 = std::time::Instant::now();
        while !cache.poll() {
            assert!(t0.elapsed().as_secs() < 30, "stretch thread stuck");
            std::thread::yield_now();
        }
        assert!(!cache.is_rendering());
        let first = cache
            .get(Job::new(p.clip(c).unwrap(), &p, &s).unwrap())
            .unwrap();
        // A change of pitch: the old render plays meanwhile.
        let mut q = p.clone();
        if let ClipContent::Audio { warp, .. } = &mut q.clips[0].content {
            warp.transpose = 5.0;
        }
        let meanwhile = cache
            .get(Job::new(q.clip(c).unwrap(), &q, &s).unwrap())
            .unwrap();
        assert!(Arc::ptr_eq(&first, &meanwhile));
    }

    /// Renders a one-clip project whose sample is `sample`, after `edit` on the clip.
    fn render_clip(sample: &Stereo, edit: impl FnOnce(&mut Warp)) -> Stereo {
        let dir = std::env::temp_dir().join(format!(
            "studio-stretch-{}-{}",
            std::process::id(),
            sample.left.len()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        crate::wav::write(&dir.join("a.wav"), sample).unwrap();
        let (mut p, _) = project_with_clip(None);
        p.clips[0].start = 0.0;
        p.clips[0].length = 4.0;
        if let ClipContent::Audio { warp, .. } = &mut p.clips[0].content {
            edit(warp);
        }
        let mut sy = crate::Syncer::new(48_000.0);
        sy.samples().set_base_dir(Some(dir.clone()));
        let out = crate::render_with(&mut sy, &p, 0.0, Some(4.0));
        std::fs::remove_dir_all(dir).ok();
        out
    }

    #[test]
    fn a_warped_clip_plays_its_click_on_the_beat() {
        // A click 1 s into a 60 bpm sample is its beat 1: at 120 bpm that plays at 0.5 s.
        let mut left = vec![0.0f32; 3 * 48_000];
        for (k, x) in left[48_000..48_000 + 48].iter_mut().enumerate() {
            *x = if k % 2 == 0 { 0.9 } else { -0.9 };
        }
        let sample = Stereo {
            sample_rate: 48_000,
            right: left.clone(),
            left,
        };
        let out = render_clip(&sample, |w| {
            w.enabled = true;
            w.original_bpm = Some(60.0);
            w.mode = WarpMode::Beats;
        });
        let peak = (0..out.left.len())
            .max_by(|&a, &b| out.left[a].abs().total_cmp(&out.left[b].abs()))
            .unwrap();
        assert!((peak as i64 - 24_000).abs() < 480, "click at {peak}");
    }

    #[test]
    fn a_reversed_warped_clip_plays_backwards_at_the_warped_speed() {
        // Clip time q plays file second 2 - q backwards; warped from 60 bpm into 120, q runs
        // twice as fast, so the click at file second 1 sounds at 0.5 s.
        let mut left = vec![0.0f32; 3 * 48_000];
        for (k, x) in left[48_000..48_000 + 48].iter_mut().enumerate() {
            *x = if k % 2 == 0 { 0.9 } else { -0.9 };
        }
        let sample = Stereo {
            sample_rate: 48_000,
            right: left.clone(),
            left,
        };
        let dir = std::env::temp_dir().join(format!("studio-stretch-rev-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        crate::wav::write(&dir.join("a.wav"), &sample).unwrap();
        let (mut p, _) = project_with_clip(None);
        p.clips[0].start = 0.0;
        p.clips[0].length = 2.0;
        if let ClipContent::Audio { warp, props, .. } = &mut p.clips[0].content {
            warp.enabled = true;
            warp.original_bpm = Some(60.0);
            warp.mode = WarpMode::Beats;
            props.reversed = true;
            props.reverse_anchor = 2.0;
        }
        let mut sy = crate::Syncer::new(48_000.0);
        sy.samples().set_base_dir(Some(dir.clone()));
        let out = crate::render_with(&mut sy, &p, 0.0, Some(2.0));
        std::fs::remove_dir_all(dir).ok();
        let peak = (0..out.left.len())
            .max_by(|&a, &b| out.left[a].abs().total_cmp(&out.left[b].abs()))
            .unwrap();
        assert!((peak as i64 - 24_000).abs() < 480, "click at {peak}");
    }

    #[test]
    fn a_transposed_clip_keeps_its_timing_and_changes_pitch() {
        let out = render_clip(&sample(), |w| w.transpose = 12.0);
        // Rising zero crossings over the middle half second: 880 Hz is 440 of them.
        let body = &out.left[12_000..36_000];
        let rising = body
            .windows(2)
            .filter(|w| w[0] < 0.0 && w[1] >= 0.0)
            .count();
        assert!((rising as i64 - 440).abs() <= 3, "{rising}");
        // The tone ends with the sample (1 s), not stretched past it.
        assert!(out.left[50_000..].iter().all(|x| x.abs() < 1e-3));
    }
}
