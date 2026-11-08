//! Warping of audio clips: how a clip's sample lines up with beats.
//!
//! A warped clip follows the project's tempo: its sample is stretched so each moment of it plays
//! on a beat. The line-up is a piecewise-linear map between *clip beats* (beats from the clip's
//! start in the arrangement) and *sample seconds* (seconds into the sample file):
//!
//! - no warp markers: clip beat 0 is `offset_seconds` into the sample and the sample runs at its
//!   original tempo (`original_bpm`, or the project's tempo when it is unknown);
//! - one marker: that moment sits on its beat and the sample runs at its original tempo around it;
//! - two or more: the sample is stretched between neighbouring markers so each sits on its beat;
//!   before the first and after the last it keeps the tempo of the nearest segment.
//!
//! With markers, the clip's `offset_seconds` is kept equal to the sample second at clip beat 0
//! (clamped at the file's start), so code that only reads the offset still finds the right sound.
//! Pitch (transpose, cents, formants) is independent of warping: an unwarped clip keeps its
//! sample's speed and can still be transposed.

use crate::{Beats, Id};
use serde::{Deserialize, Serialize};

/// How a clip's audio is stretched.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WarpMode {
    /// Phase vocoder with phase locking and transient preservation: pads, vocals, full mixes.
    #[default]
    Tonal,
    /// Waveform-similarity overlap-add: drums and percussive loops keep tight attacks.
    Beats,
    /// Varispeed like tape: speed and pitch change together (transpose does not apply: the
    /// speed sets the pitch).
    Repitch,
}

impl WarpMode {
    pub const ALL: [WarpMode; 3] = [WarpMode::Tonal, WarpMode::Beats, WarpMode::Repitch];

    pub fn name(self) -> &'static str {
        match self {
            WarpMode::Tonal => "tonal",
            WarpMode::Beats => "beats",
            WarpMode::Repitch => "repitch",
        }
    }
}

/// Pins a moment of the sample to a beat of the clip.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WarpMarker {
    pub id: Id,
    /// Seconds into the sample file.
    pub sample_seconds: f64,
    /// Beats from the clip's start in the arrangement.
    pub beat: Beats,
}

/// An audio clip's stretch and pitch settings. The default is a plain clip: not warped, not
/// transposed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Warp {
    /// Follow the project's tempo (stretch the sample through the map). Off: the sample plays at
    /// its own speed from `offset_seconds`, as an unwarped clip always has.
    #[serde(default)]
    pub enabled: bool,
    /// The tempo the sample was played at (from detection or set by hand).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original_bpm: Option<f64>,
    #[serde(default)]
    pub mode: WarpMode,
    /// Sorted by sample time; beats rise with it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub markers: Vec<WarpMarker>,
    /// Pitch change in semitones (-48..48), added to `cents`.
    #[serde(default)]
    pub transpose: f32,
    /// Fine pitch in cents (-100..100).
    #[serde(default)]
    pub cents: f32,
    /// Keep the voice's character (its formants) when transposing.
    #[serde(default)]
    pub preserve_formants: bool,
}

impl Default for Warp {
    fn default() -> Self {
        Self {
            enabled: false,
            original_bpm: None,
            mode: WarpMode::Tonal,
            markers: Vec::new(),
            transpose: 0.0,
            cents: 0.0,
            preserve_formants: false,
        }
    }
}

/// Smallest gap kept between neighbouring markers, in beats and in seconds.
pub const MARKER_GAP_BEATS: Beats = 1.0 / 64.0;
pub const MARKER_GAP_SECONDS: f64 = 0.001;

pub const MIN_BPM: f64 = 20.0;
pub const MAX_BPM: f64 = 999.0;

impl Warp {
    /// True when the clip plays its sample untouched (the default; not written to files).
    pub fn is_plain(&self) -> bool {
        *self == Warp::default()
    }

    /// Whether playback needs the stretch engine (warped, or pitched).
    pub fn needs_render(&self) -> bool {
        self.enabled || self.pitch_semitones() != 0.0
    }

    /// The total pitch change in semitones.
    pub fn pitch_semitones(&self) -> f64 {
        self.transpose as f64 + self.cents as f64 / 100.0
    }

    /// The pitch change as a frequency ratio (2 = an octave up).
    pub fn pitch_ratio(&self) -> f64 {
        2f64.powf(self.pitch_semitones() / 12.0)
    }

    /// The map between clip beats and sample seconds, for a clip whose offset is
    /// `offset_seconds`. `fallback_bpm` stands in for an unknown original tempo.
    pub fn map(&self, offset_seconds: f64, fallback_bpm: f64) -> WarpMap<'_> {
        let bpm = self
            .original_bpm
            .filter(|b| b.is_finite() && *b > 0.0)
            .unwrap_or(fallback_bpm)
            .max(1.0);
        WarpMap {
            markers: &self.markers,
            anchor: (0.0, offset_seconds),
            beats_per_second: bpm / 60.0,
        }
    }

    /// The marker with this id.
    pub fn marker(&self, id: Id) -> Option<&WarpMarker> {
        self.markers.iter().find(|m| m.id == id)
    }
}

/// A piecewise-linear map between clip beats and sample seconds (see the module docs). Does
/// not allocate: it borrows the markers.
#[derive(Debug, Clone, Copy)]
pub struct WarpMap<'a> {
    markers: &'a [WarpMarker],
    /// Used without markers: clip beat 0 sits at this sample second.
    anchor: (Beats, f64),
    /// Original tempo, used with fewer than two markers.
    beats_per_second: f64,
}

impl WarpMap<'_> {
    /// Beats per sample second in segment `i` (between markers `i` and `i + 1`).
    fn slope(&self, i: usize) -> f64 {
        let (a, b) = (&self.markers[i], &self.markers[i + 1]);
        let ds = b.sample_seconds - a.sample_seconds;
        if ds > 1e-12 {
            (b.beat - a.beat) / ds
        } else {
            self.beats_per_second
        }
    }

    /// The clip beat at which `sample_seconds` into the sample plays.
    pub fn beat_at(&self, sample_seconds: f64) -> Beats {
        let m = self.markers;
        match m.len() {
            0 => self.anchor.0 + (sample_seconds - self.anchor.1) * self.beats_per_second,
            1 => m[0].beat + (sample_seconds - m[0].sample_seconds) * self.beats_per_second,
            n => {
                // The segment holding the point, the outer ones extended.
                let i = m
                    .partition_point(|x| x.sample_seconds <= sample_seconds)
                    .clamp(1, n - 1)
                    - 1;
                m[i].beat + (sample_seconds - m[i].sample_seconds) * self.slope(i)
            }
        }
    }

    /// The sample second that plays at clip beat `beat`: the inverse of [`WarpMap::beat_at`].
    pub fn seconds_at(&self, beat: Beats) -> f64 {
        let m = self.markers;
        match m.len() {
            0 => self.anchor.1 + (beat - self.anchor.0) / self.beats_per_second,
            1 => m[0].sample_seconds + (beat - m[0].beat) / self.beats_per_second,
            n => {
                let i = m.partition_point(|x| x.beat <= beat).clamp(1, n - 1) - 1;
                let k = self.slope(i);
                m[i].sample_seconds + (beat - m[i].beat) / k
            }
        }
    }

    /// The sample's speed at clip beat `beat`, in beats per sample second.
    pub fn beats_per_second_at(&self, beat: Beats) -> f64 {
        let m = self.markers;
        if m.len() < 2 {
            return self.beats_per_second;
        }
        let i = m.partition_point(|x| x.beat <= beat).clamp(1, m.len() - 1) - 1;
        self.slope(i)
    }
}

/// Rounds `beat` (a clip beat of a clip starting at `clip_start`) so it lands on a multiple of
/// `grid` in the arrangement. A grid of 0 or less leaves it.
pub fn snap_clip_beat(beat: Beats, clip_start: Beats, grid: Beats) -> Beats {
    if !(grid.is_finite() && grid > 0.0) {
        return beat;
    }
    ((clip_start + beat) / grid).round() * grid - clip_start
}

// The commands' work (see `Command::SetAudioWarp` and the marker commands).

use crate::command::CommandError;
use crate::model::{ClipContent, Project};

fn invalid(msg: impl Into<String>) -> CommandError {
    CommandError::Invalid(msg.into())
}

fn audio_warp<'a>(
    p: &'a mut Project,
    clip: Id,
) -> Result<(Beats, &'a mut f64, &'a mut Warp), CommandError> {
    let c = p
        .clips
        .iter_mut()
        .find(|c| c.id == clip)
        .ok_or(CommandError::NoClip(clip))?;
    match &mut c.content {
        ClipContent::Audio {
            offset_seconds,
            warp,
            ..
        } => Ok((c.start, offset_seconds, warp)),
        ClipContent::Midi { .. } => Err(invalid("not an audio clip")),
    }
}

/// With warp on and markers set, the offset follows the markers (see the module docs).
pub(crate) fn sync_offset(offset_seconds: &mut f64, warp: &Warp, fallback_bpm: f64) {
    if warp.enabled && !warp.markers.is_empty() {
        let at = warp.map(*offset_seconds, fallback_bpm).seconds_at(0.0);
        if at.is_finite() {
            *offset_seconds = at.max(0.0);
        }
    }
}

/// The sample second that plays `beats` into the clip, warped or not.
pub(crate) fn seconds_into_sample(
    p: &Project,
    clip_start: Beats,
    offset_seconds: f64,
    warp: &Warp,
    beats: Beats,
) -> f64 {
    if warp.enabled {
        warp.map(offset_seconds, p.tempo_bpm).seconds_at(beats)
    } else {
        offset_seconds + p.beats_to_seconds(clip_start + beats) - p.beats_to_seconds(clip_start)
    }
}

/// Moves the markers with a clip edit that moves the clip's start by `d` beats (a trim or a
/// cut): they stay on the same sound.
pub(crate) fn shift_markers(warp: &mut Warp, d: Beats) {
    for m in &mut warp.markers {
        m.beat -= d;
    }
}

pub(crate) fn set_warp(
    p: &mut Project,
    clip: Id,
    enabled: Option<bool>,
    original_bpm: Option<f64>,
    mode: Option<WarpMode>,
) -> Result<(), CommandError> {
    if let Some(b) = original_bpm {
        if !(b.is_finite() && (MIN_BPM..=MAX_BPM).contains(&b)) {
            return Err(invalid(format!(
                "original_bpm must be between {MIN_BPM} and {MAX_BPM}"
            )));
        }
    }
    let fallback = p.tempo_bpm;
    let start = p.clip(clip).ok_or(CommandError::NoClip(clip))?.start;
    let here = p.tempo_at(start);
    let (_, offset, warp) = audio_warp(p, clip)?;
    if let Some(b) = original_bpm {
        warp.original_bpm = Some(b);
    }
    if let Some(m) = mode {
        warp.mode = m;
    }
    if let Some(e) = enabled {
        // Nothing moves when warp comes on: an unknown tempo is the one the clip plays at.
        if e && warp.original_bpm.is_none() {
            warp.original_bpm = Some(here);
        }
        warp.enabled = e;
    }
    sync_offset(offset, warp, fallback);
    Ok(())
}

pub(crate) fn set_pitch(
    p: &mut Project,
    clip: Id,
    transpose: Option<f32>,
    cents: Option<f32>,
    preserve_formants: Option<bool>,
) -> Result<(), CommandError> {
    for v in [transpose, cents].into_iter().flatten() {
        if !v.is_finite() {
            return Err(invalid("pitch must be a finite number"));
        }
    }
    let (_, _, warp) = audio_warp(p, clip)?;
    if let Some(t) = transpose {
        warp.transpose = t.clamp(-48.0, 48.0);
    }
    if let Some(c) = cents {
        warp.cents = c.clamp(-100.0, 100.0);
    }
    if let Some(f) = preserve_formants {
        warp.preserve_formants = f;
    }
    Ok(())
}

/// Keeps `beat` strictly between the neighbours' beats (by the marker gap).
fn fit_between(
    beat: Beats,
    prev: Option<&WarpMarker>,
    next: Option<&WarpMarker>,
) -> Result<Beats, CommandError> {
    let lo = prev.map_or(f64::NEG_INFINITY, |m| m.beat + MARKER_GAP_BEATS);
    let hi = next.map_or(f64::INFINITY, |m| m.beat - MARKER_GAP_BEATS);
    if lo > hi {
        return Err(invalid("no room for a warp marker between its neighbours"));
    }
    Ok(beat.clamp(lo, hi))
}

/// Far beyond any sample or song, and small enough that the maps' sums stay finite.
const LIMIT: f64 = 1e7;

fn check_seconds(s: f64) -> Result<(), CommandError> {
    if s.is_finite() && (0.0..LIMIT).contains(&s) {
        Ok(())
    } else {
        Err(invalid("sample_seconds must be >= 0"))
    }
}

fn check_beat(b: Option<Beats>) -> Result<(), CommandError> {
    match b {
        Some(b) if !(b.is_finite() && b.abs() < LIMIT) => {
            Err(invalid("beat must be a finite number"))
        }
        _ => Ok(()),
    }
}

pub(crate) fn add_marker(
    p: &mut Project,
    clip: Id,
    sample_seconds: f64,
    beat: Option<Beats>,
    snap: Option<Beats>,
) -> Result<Id, CommandError> {
    check_seconds(sample_seconds)?;
    check_beat(beat)?;
    check_beat(snap)?;
    let fallback = p.tempo_bpm;
    let id = p.next_id;
    let (start, offset, warp) = audio_warp(p, clip)?;
    let i = warp
        .markers
        .partition_point(|m| m.sample_seconds < sample_seconds);
    let near = |j: Option<usize>| {
        j.and_then(|j| warp.markers.get(j))
            .is_some_and(|m| (m.sample_seconds - sample_seconds).abs() < MARKER_GAP_SECONDS)
    };
    if near(Some(i)) || near(i.checked_sub(1)) {
        return Err(invalid("there is already a warp marker at that point"));
    }
    // By default the marker pins the sound where it plays now.
    let mut b = beat.unwrap_or_else(|| warp.map(*offset, fallback).beat_at(sample_seconds));
    if let Some(g) = snap {
        b = snap_clip_beat(b, start, g);
    }
    check_beat(Some(b))?;
    let b = fit_between(
        b,
        i.checked_sub(1).map(|j| &warp.markers[j]),
        warp.markers.get(i),
    )?;
    warp.markers.insert(
        i,
        WarpMarker {
            id,
            sample_seconds,
            beat: b,
        },
    );
    sync_offset(offset, warp, fallback);
    p.next_id += 1;
    Ok(id)
}

pub(crate) fn move_marker(
    p: &mut Project,
    clip: Id,
    marker: Id,
    beat: Beats,
    sample_seconds: Option<f64>,
    snap: Option<Beats>,
) -> Result<(), CommandError> {
    check_beat(Some(beat))?;
    check_beat(snap)?;
    if let Some(s) = sample_seconds {
        check_seconds(s)?;
    }
    let fallback = p.tempo_bpm;
    let (start, offset, warp) = audio_warp(p, clip)?;
    let i = warp
        .markers
        .iter()
        .position(|m| m.id == marker)
        .ok_or_else(|| invalid(format!("no warp marker {marker}")))?;
    let prev = i.checked_sub(1).map(|j| warp.markers[j]);
    let next = warp.markers.get(i + 1).copied();
    let mut b = beat;
    if let Some(g) = snap {
        b = snap_clip_beat(b, start, g);
    }
    let b = fit_between(b, prev.as_ref(), next.as_ref())?;
    let s = match sample_seconds {
        Some(s) => {
            let lo = prev.map_or(0.0, |m| m.sample_seconds + MARKER_GAP_SECONDS);
            let hi = next.map_or(f64::INFINITY, |m| m.sample_seconds - MARKER_GAP_SECONDS);
            s.clamp(lo, hi.max(lo))
        }
        None => warp.markers[i].sample_seconds,
    };
    let m = &mut warp.markers[i];
    m.beat = b;
    m.sample_seconds = s;
    sync_offset(offset, warp, fallback);
    Ok(())
}

pub(crate) fn remove_marker(p: &mut Project, clip: Id, marker: Id) -> Result<(), CommandError> {
    let fallback = p.tempo_bpm;
    let (_, offset, warp) = audio_warp(p, clip)?;
    let before = warp.markers.len();
    // The offset first, so the sound at the clip's start stays where it was.
    sync_offset(offset, warp, fallback);
    warp.markers.retain(|m| m.id != marker);
    if warp.markers.len() == before {
        return Err(invalid(format!("no warp marker {marker}")));
    }
    sync_offset(offset, warp, fallback);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn marker(id: Id, s: f64, b: Beats) -> WarpMarker {
        WarpMarker {
            id,
            sample_seconds: s,
            beat: b,
        }
    }

    #[test]
    fn without_markers_the_offset_and_original_tempo_place_the_sample() {
        let w = Warp {
            original_bpm: Some(90.0),
            ..Warp::default()
        };
        let m = w.map(2.0, 120.0);
        assert!((m.seconds_at(0.0) - 2.0).abs() < 1e-12);
        // 90 bpm: 1.5 beats per second.
        assert!((m.seconds_at(3.0) - 4.0).abs() < 1e-12);
        assert!((m.beat_at(4.0) - 3.0).abs() < 1e-12);
        // Unknown tempo: the fallback.
        let plain = Warp::default();
        assert!((plain.map(0.0, 120.0).seconds_at(2.0) - 1.0).abs() < 1e-12);
    }

    #[test]
    fn markers_stretch_between_and_extend_outside() {
        let w = Warp {
            original_bpm: Some(120.0),
            markers: vec![
                marker(1, 1.0, 0.0),
                marker(2, 2.0, 4.0),
                marker(3, 4.0, 6.0),
            ],
            ..Warp::default()
        };
        let m = w.map(0.0, 120.0);
        assert!((m.beat_at(1.5) - 2.0).abs() < 1e-12);
        assert!((m.beat_at(3.0) - 5.0).abs() < 1e-12);
        // Before the first: the first segment's 4 beats per second.
        assert!((m.beat_at(0.5) + 2.0).abs() < 1e-12);
        // After the last: the last segment's 1 beat per second.
        assert!((m.beat_at(5.0) - 7.0).abs() < 1e-12);
        for s in [0.25, 1.0, 1.7, 2.0, 3.3, 4.0, 6.0] {
            assert!((m.seconds_at(m.beat_at(s)) - s).abs() < 1e-9, "{s}");
        }
        assert!((m.beats_per_second_at(1.0) - 4.0).abs() < 1e-12);
        assert!((m.beats_per_second_at(5.0) - 1.0).abs() < 1e-12);
    }

    #[test]
    fn one_marker_pins_and_keeps_the_original_tempo() {
        let w = Warp {
            original_bpm: Some(60.0),
            markers: vec![marker(1, 3.0, 1.0)],
            ..Warp::default()
        };
        let m = w.map(0.0, 120.0);
        assert!((m.beat_at(3.0) - 1.0).abs() < 1e-12);
        assert!((m.seconds_at(0.0) - 2.0).abs() < 1e-12);
    }

    #[test]
    fn snapping_follows_the_arrangement_grid() {
        // A clip at beat 0.5: its beat 1.2 is arrangement beat 1.7, which snaps to 2.
        assert!((snap_clip_beat(1.2, 0.5, 1.0) - 1.5).abs() < 1e-12);
        assert_eq!(snap_clip_beat(1.2, 0.5, 0.0), 1.2);
    }

    #[test]
    fn pitch_adds_transpose_and_cents() {
        let w = Warp {
            transpose: 12.0,
            ..Warp::default()
        };
        assert!((w.pitch_ratio() - 2.0).abs() < 1e-12);
        assert!(w.needs_render() && !w.is_plain());
        let w = Warp {
            transpose: -1.0,
            cents: 50.0,
            ..Warp::default()
        };
        assert!((w.pitch_semitones() + 0.5).abs() < 1e-12);
        assert!(Warp::default().is_plain() && !Warp::default().needs_render());
    }

    mod commands {
        use crate::*;

        fn setup() -> (Session, Actor, Id) {
            let mut s = Session::new(Project::default());
            let me = Actor::human();
            let t = s
                .execute(
                    &me,
                    Source::Ui,
                    Command::AddTrack {
                        name: "Loop".into(),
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
                        start: 4.0,
                        length: 8.0,
                        source: "loop.wav".into(),
                        name: None,
                    },
                )
                .unwrap()
                .created[0];
            (s, me, c)
        }

        fn audio(s: &Session, c: Id) -> (f64, Warp) {
            match &s.project().clip(c).unwrap().content {
                ClipContent::Audio {
                    offset_seconds,
                    warp,
                    ..
                } => (*offset_seconds, warp.clone()),
                _ => panic!(),
            }
        }

        fn run(s: &mut Session, me: &Actor, cmd: Command) -> Result<Outcome, CommandError> {
            s.execute(me, Source::Ui, cmd)
        }

        fn warp_on(c: Id, bpm: Option<f64>) -> Command {
            Command::SetAudioWarp {
                clip: c,
                enabled: Some(true),
                original_bpm: bpm,
                mode: Some(WarpMode::Beats),
            }
        }

        #[test]
        fn warp_on_takes_the_project_tempo_and_undoes() {
            let (mut s, me, c) = setup();
            run(&mut s, &me, warp_on(c, None)).unwrap();
            let (_, w) = audio(&s, c);
            assert!(w.enabled);
            assert_eq!(w.original_bpm, Some(120.0));
            assert_eq!(w.mode, WarpMode::Beats);
            assert!(run(&mut s, &me, warp_on(c, Some(5.0))).is_err());
            assert!(s.undo(&me, Source::Ui));
            assert!(audio(&s, c).1.is_plain());
            // A plain clip is written as before.
            let v = serde_json::to_value(s.project()).unwrap();
            assert!(v["clips"][0]["content"].get("warp").is_none());
        }

        #[test]
        fn pitch_is_clamped_and_kept_apart_from_warp() {
            let (mut s, me, c) = setup();
            let pitch = |t: f32| Command::SetAudioPitch {
                clip: c,
                transpose: Some(t),
                cents: Some(-30.0),
                preserve_formants: Some(true),
            };
            run(&mut s, &me, pitch(60.0)).unwrap();
            let (_, w) = audio(&s, c);
            assert_eq!(
                (w.transpose, w.cents, w.preserve_formants),
                (48.0, -30.0, true)
            );
            assert!(!w.enabled && w.needs_render());
            assert!(run(&mut s, &me, pitch(f32::NAN)).is_err());
        }

        #[test]
        fn markers_pin_snap_stretch_and_stay_in_order() {
            let (mut s, me, c) = setup();
            run(&mut s, &me, warp_on(c, Some(120.0))).unwrap();
            let add = |sec: f64, beat: Option<f64>, snap: Option<f64>| Command::AddWarpMarker {
                clip: c,
                sample_seconds: sec,
                beat,
                snap,
            };
            // By default a marker pins the sound where it plays: 1 s at 120 bpm is beat 2.
            let a = run(&mut s, &me, add(1.0, None, None)).unwrap().created[0];
            let (_, w) = audio(&s, c);
            assert!((w.marker(a).unwrap().beat - 2.0).abs() < 1e-9);
            // Snapped to the bar grid of the arrangement: clip at 4, beat 3.3 is 7.3, so 8.
            let b = run(&mut s, &me, add(2.0, Some(3.3), Some(4.0)))
                .unwrap()
                .created[0];
            assert!((audio(&s, c).1.marker(b).unwrap().beat - 4.0).abs() < 1e-9);
            assert!(run(&mut s, &me, add(2.0, None, None)).is_err());
            // Moving b later stretches the audio between a and b.
            run(
                &mut s,
                &me,
                Command::MoveWarpMarker {
                    clip: c,
                    marker: b,
                    beat: 6.0,
                    sample_seconds: None,
                    snap: None,
                },
            )
            .unwrap();
            let (off, w) = audio(&s, c);
            let m = w.map(off, 120.0);
            assert!((m.seconds_at(4.0) - 1.5).abs() < 1e-9);
            // A marker cannot pass its neighbour.
            run(
                &mut s,
                &me,
                Command::MoveWarpMarker {
                    clip: c,
                    marker: b,
                    beat: -10.0,
                    sample_seconds: None,
                    snap: None,
                },
            )
            .unwrap();
            let (_, w) = audio(&s, c);
            assert!(w.markers[1].beat > w.markers[0].beat);
            run(
                &mut s,
                &me,
                Command::RemoveWarpMarker { clip: c, marker: a },
            )
            .unwrap();
            assert_eq!(audio(&s, c).1.markers.len(), 1);
            assert!(run(
                &mut s,
                &me,
                Command::RemoveWarpMarker { clip: c, marker: a }
            )
            .is_err());
            for _ in 0..5 {
                s.undo(&me, Source::Ui);
            }
            assert!(audio(&s, c).1.markers.is_empty());
        }

        #[test]
        fn markers_keep_the_offset_on_the_clip_start() {
            let (mut s, me, c) = setup();
            run(&mut s, &me, warp_on(c, Some(120.0))).unwrap();
            // Sample second 2 on clip beat 2: clip beat 0 is then sample second 1.
            run(
                &mut s,
                &me,
                Command::AddWarpMarker {
                    clip: c,
                    sample_seconds: 2.0,
                    beat: Some(2.0),
                    snap: None,
                },
            )
            .unwrap();
            assert!((audio(&s, c).0 - 1.0).abs() < 1e-9);
        }

        #[test]
        fn trims_and_cuts_of_warped_clips_keep_each_sound_on_its_beat() {
            let (mut s, me, c) = setup();
            run(&mut s, &me, warp_on(c, Some(60.0))).unwrap();
            for (sec, beat) in [(0.0, 0.0), (2.0, 4.0)] {
                run(
                    &mut s,
                    &me,
                    Command::AddWarpMarker {
                        clip: c,
                        sample_seconds: sec,
                        beat: Some(beat),
                        snap: None,
                    },
                )
                .unwrap();
            }
            // Where sample second 1 plays in the arrangement.
            let place = |s: &Session, c: Id| {
                let clip = s.project().clip(c).unwrap();
                let (off, w) = audio(s, c);
                clip.start + w.map(off, 120.0).beat_at(1.0)
            };
            let before = place(&s, c);
            assert!((before - 6.0).abs() < 1e-9);
            run(
                &mut s,
                &me,
                Command::TrimClipStart {
                    clip: c,
                    start: 5.0,
                },
            )
            .unwrap();
            assert!((place(&s, c) - before).abs() < 1e-9);
            assert!((audio(&s, c).0 - 0.5).abs() < 1e-9);
            let right = run(&mut s, &me, Command::SplitClip { clip: c, at: 7.0 })
                .unwrap()
                .created[0];
            assert!((place(&s, right) - before).abs() < 1e-9);
            assert!((audio(&s, right).0 - 1.5).abs() < 1e-9);
            // The two parts join back into one take.
            run(
                &mut s,
                &me,
                Command::JoinClips {
                    clips: vec![c, right],
                },
            )
            .unwrap();
            assert_eq!(audio(&s, c).1.markers.len(), 2);
            assert!((place(&s, c) - before).abs() < 1e-9);
        }
    }
}
