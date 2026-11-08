//! Audio clip playback: a cache of decoded samples and an allocation-free clip renderer.
//!
//! Samples are loaded off the audio thread and reach the renderer as `Arc`s, so the audio thread
//! only reads them. Offline renders load them while the [`crate::Syncer`] prepares; the realtime
//! controller uses a [`SampleCache::background`] cache that decodes on its own thread, so an
//! edit never waits on a file: the clip joins the mix once its sample is in.

use crate::stretch_cache::{Job, StretchCache};
use crate::{wav, Stereo};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc};
use studio_core::{
    AudioClipProps, Beats, Clip, ClipContent, FadeCurve, Id, NormalizeMode, Project,
};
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
    /// Renders of warped and transposed clips.
    stretch: StretchCache,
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
            stretch: StretchCache::background(),
            ..Self::default()
        }
    }

    /// Takes in what the loading thread finished; true if anything arrived (prepare again so
    /// the clips that use it play).
    pub fn poll_loaded(&mut self) -> bool {
        let mut any = self.stretch.poll();
        let Some(loader) = &mut self.loader else {
            return any;
        };
        while let Ok((path, loaded)) = loader.results.try_recv() {
            loader.waiting.remove(&path);
            self.entries.insert(path, loaded);
            any = true;
        }
        any
    }

    /// Whether a background cache is still decoding (or stretching) something.
    pub fn is_loading(&self) -> bool {
        self.loader.as_ref().is_some_and(|l| !l.waiting.is_empty()) || self.stretch.is_rendering()
    }

    /// Drops clip renders that were not asked for since the last call (or whose clip is gone).
    pub fn retain_stretched(&mut self, clips: impl Iterator<Item = Id>) {
        self.stretch.retain_used(&clips.collect());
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
    /// Clip gain times normalize gain, linear.
    pub gain: f32,
    /// Fade lengths in seconds.
    pub fade_in: f64,
    pub fade_out: f64,
    pub fade_in_curve: FadeCurve,
    pub fade_out_curve: FadeCurve,
    /// Plays file second `reverse_anchor - q` for content second `q`.
    pub reversed: bool,
    pub reverse_anchor: f64,
    /// Subtracted from each channel before gain (DC removal), or 0.
    pub dc: [f32; 2],
    /// `sample` is the clip's render (see [`crate::stretch_cache`]): read by time into the clip,
    /// already stretched, pitched and reversed.
    pub rendered: bool,
    /// The gain envelope as (content seconds, linear gain), sorted; empty is flat.
    pub envelope: Vec<(f64, f32)>,
}

impl AudioClipPlan {
    /// The plan for `clip` if it is an audio clip whose sample loads. Its place is worked out
    /// in seconds here, so playback is right under tempo changes. Normalize and DC removal
    /// measure the audio the clip plays here, off the audio thread.
    pub fn new(clip: &Clip, project: &Project, cache: &mut SampleCache) -> Option<Self> {
        let ClipContent::Audio {
            source,
            offset_seconds,
            gain_db,
            fade_in_beats,
            fade_out_beats,
            props,
            ..
        } = &clip.content
        else {
            return None;
        };
        let at = |beat: Beats| project.beats_to_seconds(beat);
        let (start, end) = (at(clip.start), at(clip.start + clip.length));
        let mut sample = cache.get(source)?;
        // A warped or transposed clip plays its render, which starts with the clip (reversed
        // in the render, if the clip is). The offset stays the clip's own: the gain envelope is
        // in content seconds.
        let rendered = match Job::new(clip, project, &sample) {
            Some(job) => {
                sample = cache.stretch.get(job)?;
                true
            }
            None => false,
        };
        let mut plan = Self {
            clip: clip.id,
            sample,
            rendered,
            start,
            end,
            offset_seconds: *offset_seconds,
            gain: db_to_gain(*gain_db),
            fade_in: at(clip.start + fade_in_beats) - start,
            fade_out: end - at(clip.start + clip.length - fade_out_beats),
            fade_in_curve: props.fade_in_curve,
            fade_out_curve: props.fade_out_curve,
            reversed: props.reversed && !rendered,
            reverse_anchor: props.reverse_anchor,
            dc: [0.0; 2],
            envelope: props
                .gain_envelope
                .iter()
                .map(|p| (p.seconds, db_to_gain(p.db)))
                .collect(),
        };
        plan.measure(props);
        Some(plan)
    }

    /// The file frames the clip plays, clamped to the file (all of a render).
    fn played_frames(&self) -> std::ops::Range<usize> {
        if self.rendered {
            return 0..self.sample.left.len();
        }
        let rate = self.sample.sample_rate as f64;
        let q0 = self.offset_seconds;
        let q1 = self.offset_seconds + (self.end - self.start);
        let (a, b) = (self.file_seconds(q0), self.file_seconds(q1));
        let (lo, hi) = (a.min(b), a.max(b));
        let n = self.sample.left.len();
        let lo = ((lo * rate).floor().max(0.0) as usize).min(n);
        let hi = ((hi * rate).ceil().max(0.0) as usize).min(n);
        lo..hi.max(lo)
    }

    fn measure(&mut self, props: &AudioClipProps) {
        if !(props.remove_dc || props.normalize) {
            return;
        }
        let range = self.played_frames();
        if range.is_empty() {
            return;
        }
        let (l, r) = (
            &self.sample.left[range.clone()],
            &self.sample.right[range.clone()],
        );
        if props.remove_dc {
            let n = range.len() as f64;
            let mean = |x: &[f32]| (x.iter().map(|v| *v as f64).sum::<f64>() / n) as f32;
            self.dc = [mean(l), mean(r)];
        }
        if props.normalize {
            let [dl, dr] = self.dc;
            let peak = l
                .iter()
                .map(|v| (v - dl).abs())
                .chain(r.iter().map(|v| (v - dr).abs()))
                .fold(0f32, f32::max);
            if peak > 1e-6 {
                let ceiling = db_to_gain(props.normalize_peak_db) / peak;
                // The loudness modes bring the level to their target, never the peak over the
                // ceiling; a clip too short to measure falls back to peak.
                let level = match props.normalize_mode {
                    NormalizeMode::Peak => None,
                    NormalizeMode::Rms => {
                        let n = (2 * l.len()) as f64;
                        let sq = l
                            .iter()
                            .map(|v| ((v - dl) as f64).powi(2))
                            .chain(r.iter().map(|v| ((v - dr) as f64).powi(2)))
                            .sum::<f64>();
                        let rms = (sq / n).sqrt() as f32;
                        (rms > 1e-9).then(|| 20.0 * rms.log10())
                    }
                    NormalizeMode::Lufs => {
                        let mut m = crate::loudness::LoudnessMeter::new(self.sample.sample_rate);
                        let (ld, rd): (Vec<f32>, Vec<f32>) =
                            l.iter().zip(r).map(|(a, b)| (a - dl, b - dr)).unzip();
                        m.process(&ld, &rd);
                        m.integrated()
                    }
                };
                self.gain *= match level {
                    Some(db) => db_to_gain(props.normalize_loudness_db - db).min(ceiling),
                    None => ceiling,
                };
            }
        }
    }

    #[inline]
    fn file_seconds(&self, q: f64) -> f64 {
        if self.reversed {
            self.reverse_anchor - q
        } else {
            q
        }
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
        let [dl, dr] = self.dc;
        let env = &self.envelope;
        // Envelope segment cursor: content time only rises within a block.
        let mut seg = 0usize;

        let first = (((self.start - start) * out_rate).ceil().max(0.0)) as usize;
        for i in first..frames {
            let t = start + i as f64 / out_rate;
            if t >= self.end {
                break;
            }
            let into = t - self.start;
            let q = self.offset_seconds + into;
            let pos = if self.rendered {
                into * rate
            } else {
                self.file_seconds(q) * rate
            };
            if pos < 0.0 {
                if self.reversed {
                    break;
                }
                continue;
            }
            let idx = pos as usize;
            if idx >= last {
                if self.reversed {
                    continue;
                }
                break;
            }
            let frac = (pos - idx as f64) as f32;
            let mut g = self.gain
                * self.fade_in_curve.gain((into / fade_in) as f32)
                * self.fade_out_curve.gain(((self.end - t) / fade_out) as f32);
            if !env.is_empty() {
                while seg + 1 < env.len() && env[seg + 1].0 < q {
                    seg += 1;
                }
                g *= if q <= env[0].0 {
                    env[0].1
                } else if seg + 1 >= env.len() {
                    env[env.len() - 1].1
                } else {
                    let (a, b) = (env[seg], env[seg + 1]);
                    let span = b.0 - a.0;
                    let x = if span > 0.0 {
                        ((q - a.0) / span) as f32
                    } else {
                        1.0
                    };
                    a.1 + (b.1 - a.1) * x
                };
            }
            let (a, b) = (idx.saturating_sub(1), (idx + 2).min(last));
            left[i] += g * (hermite(sl[a], sl[idx], sl[idx + 1], sl[b], frac) - dl);
            right[i] += g * (hermite(sr[a], sr[idx], sr[idx + 1], sr[b], frac) - dr);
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
            fade_in_curve: FadeCurve::Linear,
            fade_out_curve: FadeCurve::Linear,
            reversed: false,
            reverse_anchor: 0.0,
            dc: [0.0; 2],
            envelope: Vec::new(),
            rendered: false,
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

    fn ramp_plan() -> AudioClipPlan {
        // A 48 kHz ramp: sample n has value n / 48000 (seconds into the file).
        let ramp: Vec<f32> = (0..96_000).map(|i| i as f32 / 48_000.0).collect();
        plan(Stereo {
            sample_rate: 48_000,
            left: ramp.clone(),
            right: ramp,
        })
    }

    fn render_all(p: &AudioClipPlan) -> Vec<f32> {
        let (mut l, mut r) = (vec![0f32; 96_000], vec![0f32; 96_000]);
        p.render(0.0, 48_000.0, &mut l, &mut r);
        l
    }

    #[test]
    fn fade_curves_shape_the_fades() {
        let ones = Stereo {
            sample_rate: 48_000,
            left: vec![1.0; 96_000],
            right: vec![1.0; 96_000],
        };
        let mut p = plan(ones);
        p.fade_in = 0.5;
        for curve in FadeCurve::ALL {
            p.fade_in_curve = curve;
            let l = render_all(&p);
            // Half-way through the fade-in (0.25 s into the clip at 0.5 s).
            let got = l[36_000];
            assert!((got - curve.gain(0.5)).abs() < 1e-3, "{curve:?}: {got}");
        }
    }

    #[test]
    fn reversed_clips_play_their_window_backwards() {
        let mut p = ramp_plan();
        p.offset_seconds = 0.25;
        p.reversed = true;
        // The window 0.25..1.25 s mapped onto itself.
        p.reverse_anchor = 2.0 * 0.25 + 1.0;
        let l = render_all(&p);
        // 0.1 s into the clip plays file second 1.15; 0.9 s in plays 0.35.
        assert!((l[24_000 + 4_800] - 1.15).abs() < 1e-3, "{}", l[28_800]);
        assert!((l[24_000 + 43_200] - 0.35).abs() < 1e-3);
        // Past the file's start it is silent, not a panic.
        p.reverse_anchor = 0.5;
        let l = render_all(&p);
        assert!(l[24_000 + 43_200] == 0.0);
    }

    #[test]
    fn normalize_and_dc_removal_measure_the_clip() {
        // A square of ±0.25 riding on a 0.5 DC offset.
        let wave: Vec<f32> = (0..96_000)
            .map(|i| if (i / 100) % 2 == 0 { 0.75 } else { 0.25 })
            .collect();
        let sample = Stereo {
            sample_rate: 48_000,
            left: wave.clone(),
            right: wave,
        };
        let mut p = plan(sample);
        let props = AudioClipProps {
            remove_dc: true,
            normalize: true,
            normalize_peak_db: 0.0,
            ..Default::default()
        };
        p.measure(&props);
        assert!((p.dc[0] - 0.5).abs() < 1e-3);
        assert!((p.gain - 4.0).abs() < 1e-2, "0.25 peak to 1.0: {}", p.gain);
        let l = render_all(&p);
        let mid = &l[30_000..60_000];
        let peak = mid.iter().fold(0f32, |m, v| m.max(v.abs()));
        let mean = mid.iter().sum::<f32>() / mid.len() as f32;
        assert!(
            (peak - 1.0).abs() < 1e-2 && mean.abs() < 0.05,
            "{peak} {mean}"
        );
    }

    #[test]
    fn loudness_normalize_meets_its_target_under_the_ceiling() {
        // A 1 kHz sine at 0.1 peak: -20 dBFS peak, -23 dBFS RMS.
        let sine: Vec<f32> = (0..96_000)
            .map(|i| 0.1 * (i as f32 * 1000.0 * std::f32::consts::TAU / 48_000.0).sin())
            .collect();
        let sample = || Stereo {
            sample_rate: 48_000,
            left: sine.clone(),
            right: sine.clone(),
        };
        let gain_for = |mode, target, ceiling| {
            let mut p = plan(sample());
            p.measure(&AudioClipProps {
                normalize: true,
                normalize_mode: mode,
                normalize_loudness_db: target,
                normalize_peak_db: ceiling,
                ..Default::default()
            });
            20.0 * p.gain.log10()
        };
        // RMS -23 → -18: +5 dB.
        let g = gain_for(NormalizeMode::Rms, -18.0, 0.0);
        assert!((g - 5.0).abs() < 0.1, "{g}");
        // LUFS: a stereo 1 kHz sine at -23 dBFS RMS reads about -20 LUFS; to -14 is about +6.
        let g = gain_for(NormalizeMode::Lufs, -14.0, 0.0);
        assert!((g - 6.0).abs() < 0.7, "{g}");
        // The ceiling wins: the peak may only come up to -6 dBFS (+14 dB).
        let g = gain_for(NormalizeMode::Rms, 0.0, -6.0);
        assert!((g - 14.0).abs() < 0.1, "{g}");
    }

    #[test]
    fn the_gain_envelope_follows_the_content() {
        let ones = Stereo {
            sample_rate: 48_000,
            left: vec![1.0; 96_000],
            right: vec![1.0; 96_000],
        };
        let mut p = plan(ones);
        p.offset_seconds = 1.0;
        // Content seconds 1.0 (clip start) to 2.0 (clip end): from full to half.
        p.envelope = vec![(1.0, 1.0), (2.0, 0.5)];
        let l = render_all(&p);
        assert!((l[24_000 + 24_000] - 0.75).abs() < 1e-3, "{}", l[48_000]);
        assert!((l[24_000 + 12_000] - 0.875).abs() < 1e-3);
    }

    /// A fade, reverse or envelope never makes a step: the largest change between two
    /// neighbouring output samples stays near the sine's own.
    #[test]
    fn edits_play_click_free() {
        let n = 96_000;
        let sine: Vec<f32> = (0..n)
            .map(|i| (i as f32 * 440.0 * std::f32::consts::TAU / 48_000.0).sin())
            .collect();
        let own = (440.0 * std::f32::consts::TAU / 48_000.0) * 1.05;
        let sample = Stereo {
            sample_rate: 48_000,
            left: sine.clone(),
            right: sine,
        };
        let mut p = plan(sample);
        p.offset_seconds = 0.3;
        for (curve, reversed) in [
            (FadeCurve::Linear, false),
            (FadeCurve::EqualPower, true),
            (FadeCurve::Logarithmic, false),
            (FadeCurve::SCurve, true),
            (FadeCurve::Exponential, false),
        ] {
            p.fade_in_curve = curve;
            p.fade_out_curve = curve;
            p.fade_in = 0.05;
            p.reversed = reversed;
            p.reverse_anchor = 2.0 * 0.3 + 1.0;
            p.envelope = vec![(0.4, 1.0), (0.45, 0.2), (1.0, 0.8)];
            // Rendered in odd-sized blocks, as a device callback would.
            let (mut l, mut r) = (vec![0f32; n], vec![0f32; n]);
            let mut at = 0;
            while at < n {
                let len = 313.min(n - at);
                p.render(
                    at as f64 / 48_000.0,
                    48_000.0,
                    &mut l[at..at + len],
                    &mut r[at..at + len],
                );
                at += len;
            }
            let jump = l
                .windows(2)
                .map(|w| (w[1] - w[0]).abs())
                .fold(0f32, f32::max);
            assert!(jump < own, "{curve:?} reversed={reversed}: step of {jump}");
        }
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
