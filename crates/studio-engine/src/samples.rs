//! Audio clip playback: a cache of decoded samples and an allocation-free clip renderer.
//!
//! Samples are loaded off the audio thread and reach the renderer as `Arc`s, so the audio thread
//! only reads them. Offline renders load them while the [`crate::Syncer`] prepares; the realtime
//! controller uses a [`SampleCache::background`] cache that decodes on its own thread, so an
//! edit never waits on a file: the clip joins the mix once its sample is in.

use crate::{wav, Stereo};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc};
use studio_core::{Beats, Clip, ClipContent, Id, Project};
use studio_device::db_to_gain;

/// Fade applied at clip edges even without a fade set, so cuts do not click.
const EDGE_FADE_SECONDS: f64 = 0.002;

/// Decoded samples by resolved path. Failures are remembered (with the error) so a missing
/// file is not re-read on every update; [`SampleCache::forget`] retries.
#[derive(Default)]
pub struct SampleCache {
    base: Option<PathBuf>,
    entries: HashMap<PathBuf, Loaded>,
    loader: Option<Loader>,
}

type Loaded = Result<Arc<Stereo>, String>;

/// A decoding thread: paths go in, decoded samples come back.
struct Loader {
    requests: mpsc::Sender<PathBuf>,
    results: mpsc::Receiver<(PathBuf, Loaded)>,
    /// Asked for and not back yet.
    waiting: HashSet<PathBuf>,
}

fn load(path: &Path) -> Loaded {
    wav::read(path)
        .map(Arc::new)
        .map_err(|e| format!("{}: {e}", path.display()))
}

impl SampleCache {
    /// A cache that loads files when they are first asked for, blocking the caller.
    pub fn new() -> Self {
        Self::default()
    }

    /// A cache that decodes on a thread of its own: [`SampleCache::get`] answers `None` until
    /// the file is in, and [`SampleCache::poll_loaded`] says when something arrived. The thread
    /// ends with the cache.
    pub fn background() -> Self {
        let (requests, rx) = mpsc::channel::<PathBuf>();
        let (tx, results) = mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("studio-samples".into())
            .spawn(move || {
                for path in rx {
                    let loaded = load(&path);
                    if tx.send((path, loaded)).is_err() {
                        break;
                    }
                }
            });
        Self {
            // Without a thread, fall back to loading in place.
            loader: spawned.is_ok().then_some(Loader {
                requests,
                results,
                waiting: HashSet::new(),
            }),
            ..Self::default()
        }
    }

    /// Takes in what the loading thread finished; true if anything arrived (prepare again so
    /// the clips that use it play).
    pub fn poll_loaded(&mut self) -> bool {
        let Some(loader) = &mut self.loader else {
            return false;
        };
        let mut any = false;
        while let Ok((path, loaded)) = loader.results.try_recv() {
            loader.waiting.remove(&path);
            self.entries.insert(path, loaded);
            any = true;
        }
        any
    }

    /// Whether a background cache is still decoding something.
    pub fn is_loading(&self) -> bool {
        self.loader.as_ref().is_some_and(|l| !l.waiting.is_empty())
    }

    /// The folder relative sample paths are resolved against (the project's folder).
    pub fn set_base_dir(&mut self, dir: Option<PathBuf>) {
        self.base = dir;
    }

    pub fn resolve(&self, source: &str) -> PathBuf {
        let p = Path::new(source);
        match &self.base {
            Some(base) if p.is_relative() => base.join(p),
            _ => p.to_path_buf(),
        }
    }

    /// The decoded sample, loading it on first use: in place (blocking on file I/O, so never
    /// on the audio thread), or for a background cache by asking its thread and answering
    /// `None` until it is in.
    pub fn get(&mut self, source: &str) -> Option<Arc<Stereo>> {
        let path = self.resolve(source);
        if let Some(loaded) = self.entries.get(&path) {
            return loaded.as_ref().ok().cloned();
        }
        if let Some(loader) = &mut self.loader {
            if !loader.waiting.contains(&path) && loader.requests.send(path.clone()).is_ok() {
                loader.waiting.insert(path);
            }
            return None;
        }
        let loaded = load(&path);
        let sample = loaded.as_ref().ok().cloned();
        self.entries.insert(path, loaded);
        sample
    }

    /// Why a sample could not be loaded, if it was tried and failed.
    pub fn error(&self, source: &str) -> Option<&str> {
        match self.entries.get(&self.resolve(source)) {
            Some(Err(e)) => Some(e),
            _ => None,
        }
    }

    /// Drops a sample (or a remembered failure) so the next use reads the file again.
    pub fn forget(&mut self, source: &str) {
        let path = self.resolve(source);
        self.entries.remove(&path);
    }

    /// Drops samples no longer used by any clip in `in_use`.
    pub fn retain_sources<'a>(&mut self, in_use: impl Iterator<Item = &'a str>) {
        let keep: HashSet<PathBuf> = in_use.map(|s| self.resolve(s)).collect();
        self.entries.retain(|p, _| keep.contains(p));
    }
}

/// An audio clip ready to play: its sample and settings, resolved off the audio thread.
pub struct AudioClipPlan {
    pub clip: Id,
    pub sample: Arc<Stereo>,
    /// Where the clip starts and ends in the arrangement, in seconds (through the tempo map).
    pub start: f64,
    pub end: f64,
    pub offset_seconds: f64,
    pub gain: f32,
    /// Fade lengths in seconds.
    pub fade_in: f64,
    pub fade_out: f64,
}

impl AudioClipPlan {
    /// The plan for `clip` if it is an audio clip whose sample loads. Its place is worked out
    /// in seconds here, so playback is right under tempo changes.
    pub fn new(clip: &Clip, project: &Project, cache: &mut SampleCache) -> Option<Self> {
        let ClipContent::Audio {
            source,
            offset_seconds,
            gain_db,
            fade_in_beats,
            fade_out_beats,
            ..
        } = &clip.content
        else {
            return None;
        };
        let at = |beat: Beats| project.beats_to_seconds(beat);
        let (start, end) = (at(clip.start), at(clip.start + clip.length));
        Some(Self {
            clip: clip.id,
            sample: cache.get(source)?,
            start,
            end,
            offset_seconds: *offset_seconds,
            gain: db_to_gain(*gain_db),
            fade_in: at(clip.start + fade_in_beats) - start,
            fade_out: end - at(clip.start + clip.length - fade_out_beats),
        })
    }

    /// Adds the clip's audio for the block starting `start` seconds into the arrangement into
    /// `left`/`right`. The sample keeps its own speed whatever the tempo; its rate is converted
    /// by 4-point Hermite interpolation. Does not allocate.
    pub fn render(&self, start: f64, out_rate: f64, left: &mut [f32], right: &mut [f32]) {
        let frames = left.len().min(right.len());
        let end = start + frames as f64 / out_rate;
        if end <= self.start || start >= self.end || self.sample.is_empty() {
            return;
        }
        let length = self.end - self.start;
        let fade_in = self.fade_in.max(EDGE_FADE_SECONDS).min(length);
        let fade_out = self.fade_out.max(EDGE_FADE_SECONDS).min(length);
        let rate = self.sample.sample_rate as f64;
        let (sl, sr) = (&self.sample.left, &self.sample.right);
        let last = sl.len() - 1;

        let first = (((self.start - start) * out_rate).ceil().max(0.0)) as usize;
        for i in first..frames {
            let t = start + i as f64 / out_rate;
            if t >= self.end {
                break;
            }
            let into = t - self.start;
            let pos = (self.offset_seconds + into) * rate;
            let idx = pos as usize;
            if idx >= last {
                break;
            }
            let frac = (pos - idx as f64) as f32;
            let g = self.gain
                * (into / fade_in).min(1.0) as f32
                * ((self.end - t) / fade_out).min(1.0) as f32;
            let (a, b) = (idx.saturating_sub(1), (idx + 2).min(last));
            left[i] += g * hermite(sl[a], sl[idx], sl[idx + 1], sl[b], frac);
            right[i] += g * hermite(sr[a], sr[idx], sr[idx + 1], sr[b], frac);
        }
    }
}

/// A frozen track's audio: played from the start of the arrangement, at its own speed.
pub struct FrozenPlan {
    pub sample: Arc<Stereo>,
}

impl FrozenPlan {
    /// Writes (not adds) the audio for the block that starts `seconds` into the arrangement
    /// into `left`/`right`, silence outside the file. Does not allocate.
    pub fn render(&self, seconds: f64, out_rate: f64, left: &mut [f32], right: &mut [f32]) {
        let rate = self.sample.sample_rate as f64;
        let (sl, sr) = (&self.sample.left, &self.sample.right);
        let last = sl.len().saturating_sub(1);
        for (i, (l, r)) in left.iter_mut().zip(right.iter_mut()).enumerate() {
            let pos = (seconds + i as f64 / out_rate) * rate;
            if pos < 0.0 || pos as usize >= last {
                (*l, *r) = (0.0, 0.0);
                continue;
            }
            let idx = pos as usize;
            let frac = (pos - idx as f64) as f32;
            let (a, b) = (idx.saturating_sub(1), (idx + 2).min(last));
            *l = hermite(sl[a], sl[idx], sl[idx + 1], sl[b], frac);
            *r = hermite(sr[a], sr[idx], sr[idx + 1], sr[b], frac);
        }
    }
}

/// 4-point, 3rd-order Hermite interpolation between `x0` and `x1` at `t` in 0..1.
#[inline]
fn hermite(xm1: f32, x0: f32, x1: f32, x2: f32, t: f32) -> f32 {
    let c1 = 0.5 * (x1 - xm1);
    let c2 = xm1 - 2.5 * x0 + 2.0 * x1 - 0.5 * x2;
    let c3 = 0.5 * (x2 - xm1) + 1.5 * (x0 - x1);
    ((c3 * t + c2) * t + c1) * t + x0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan(sample: Stereo) -> AudioClipPlan {
        AudioClipPlan {
            clip: 1,
            sample: Arc::new(sample),
            // Beats 1 to 3 at 120 bpm.
            start: 0.5,
            end: 1.5,
            offset_seconds: 0.0,
            gain: 1.0,
            fade_in: 0.0,
            fade_out: 0.0,
        }
    }

    #[test]
    fn plays_at_its_place_with_rate_conversion() {
        // A 44.1 kHz ramp: sample n has value n / 44100 (seconds into the file).
        let n = 44_100;
        let ramp: Vec<f32> = (0..n).map(|i| i as f32 / n as f32).collect();
        let mut p = plan(Stereo {
            sample_rate: 44_100,
            left: ramp.clone(),
            right: ramp,
        });
        p.offset_seconds = 0.25;
        // 120 bpm at 48 kHz: one beat is 24000 frames.
        let (mut l, mut r) = (vec![0f32; 48_000 * 2], vec![0f32; 48_000 * 2]);
        p.render(0.0, 48_000.0, &mut l, &mut r);
        assert!(
            l[..24_000].iter().all(|x| *x == 0.0),
            "silent before the clip"
        );
        // Half a second into the clip (beat 2): the file position is offset + 0.5 s.
        let at = 48_000;
        assert!((l[at] - 0.75).abs() < 1e-3, "{}", l[at]);
        assert!((r[at + 4800] - 0.85).abs() < 1e-3);
        // The file ends 0.75 s into the clip (0.25 + 0.75 = 1 s): silent after.
        assert!(l[24_000 + 36_100..].iter().all(|x| *x == 0.0));
    }

    #[test]
    fn gain_and_fades_shape_it() {
        let ones = Stereo {
            sample_rate: 48_000,
            left: vec![1.0; 96_000],
            right: vec![1.0; 96_000],
        };
        let mut p = plan(ones);
        p.gain = 0.5;
        p.fade_in = 0.25;
        p.fade_out = 0.5;
        let (mut l, mut r) = (vec![0f32; 96_000], vec![0f32; 96_000]);
        p.render(0.0, 48_000.0, &mut l, &mut r);
        let at = |beat: f64| l[(beat * 24_000.0) as usize];
        assert!(
            (at(1.25) - 0.25).abs() < 1e-3,
            "half-way through the fade-in"
        );
        assert!((at(1.75) - 0.5).abs() < 1e-3, "full level");
        assert!(
            (at(2.5) - 0.25).abs() < 1e-3,
            "half-way through the fade-out"
        );
        assert_eq!(at(3.0), 0.0, "clip over");
    }

    #[test]
    fn cache_remembers_failures_and_resolves_relative_paths() {
        let dir = std::env::temp_dir().join(format!("studio-samples-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let tone = Stereo {
            sample_rate: 48_000,
            left: vec![0.5; 480],
            right: vec![0.5; 480],
        };
        wav::write(&dir.join("tone.wav"), &tone).unwrap();
        let mut c = SampleCache::new();
        c.set_base_dir(Some(dir.clone()));
        let s = c.get("tone.wav").unwrap();
        assert_eq!(s.len(), 480);
        assert!(Arc::ptr_eq(&s, &c.get("tone.wav").unwrap()), "cached");
        assert!(c.get("missing.wav").is_none());
        assert!(c.error("missing.wav").is_some());
        c.retain_sources(["tone.wav"].into_iter());
        assert!(c.error("missing.wav").is_none());
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn a_background_cache_loads_on_its_thread() {
        let dir = std::env::temp_dir().join(format!("studio-bg-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let tone = Stereo {
            sample_rate: 48_000,
            left: vec![0.25; 480],
            right: vec![0.25; 480],
        };
        wav::write(&dir.join("tone.wav"), &tone).unwrap();
        let mut c = SampleCache::background();
        c.set_base_dir(Some(dir.clone()));
        assert!(c.get("tone.wav").is_none(), "not in yet");
        assert!(c.get("missing.wav").is_none());
        assert!(c.is_loading());
        let t0 = std::time::Instant::now();
        while c.is_loading() {
            c.poll_loaded();
            assert!(t0.elapsed().as_secs() < 10, "loader stuck");
            std::thread::yield_now();
        }
        assert_eq!(c.get("tone.wav").unwrap().len(), 480);
        assert!(c.error("missing.wav").is_some());
        std::fs::remove_dir_all(dir).ok();
    }
}
