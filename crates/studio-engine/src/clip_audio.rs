//! A clip's audio as it plays (offset, gain, fades and their curves, reverse, normalize, DC
//! removal and gain envelope applied; no track effects), rendered offline into a buffer of its
//! own: for slicing, consolidating and analysis. Allocates; never on the audio thread.

use crate::samples::{AudioClipPlan, SampleCache};
use crate::Stereo;
use studio_core::{Clip, Id, Project};

/// The audio clip `clip` plays, from its start to its end, at `rate`. `None` if it is not an
/// audio clip or its sample does not load.
pub fn render_clip(
    project: &Project,
    clip: &Clip,
    rate: u32,
    cache: &mut SampleCache,
) -> Option<Stereo> {
    let plan = AudioClipPlan::new(clip, project, cache)?;
    let frames = ((plan.end - plan.start) * rate as f64).ceil().max(0.0) as usize;
    let (mut left, mut right) = (vec![0f32; frames], vec![0f32; frames]);
    plan.render(plan.start, rate as f64, &mut left, &mut right);
    Some(Stereo {
        sample_rate: rate,
        left,
        right,
    })
}

/// What the audio clips of `track` play from song beat `from` to `to`, overlaps crossfaded as
/// the engine plays them: the material for consolidating a selection into one file.
pub fn render_region(
    project: &Project,
    track: Id,
    from: f64,
    to: f64,
    rate: u32,
    cache: &mut SampleCache,
) -> Stereo {
    let mut plans: Vec<AudioClipPlan> = project
        .clips
        .iter()
        .filter(|c| c.track == track)
        .filter_map(|c| AudioClipPlan::new(c, project, cache))
        .collect();
    crate::crossfade::auto_crossfade(&mut plans);
    let (start, end) = (project.beats_to_seconds(from), project.beats_to_seconds(to));
    let frames = ((end - start) * rate as f64).ceil().max(0.0) as usize;
    let (mut left, mut right) = (vec![0f32; frames], vec![0f32; frames]);
    for p in &plans {
        p.render(start, rate as f64, &mut left, &mut right);
    }
    Stereo {
        sample_rate: rate,
        left,
        right,
    }
}

/// The mono sum of `audio`.
pub fn mono(audio: &Stereo) -> Vec<f32> {
    audio
        .left
        .iter()
        .zip(&audio.right)
        .map(|(l, r)| 0.5 * (l + r))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use studio_core::{AudioClipProps, ClipContent};

    #[test]
    fn renders_what_the_clip_plays() {
        let dir = std::env::temp_dir().join(format!("studio-clip-audio-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let ramp: Vec<f32> = (0..48_000).map(|i| i as f32 / 48_000.0).collect();
        crate::wav::write(
            &dir.join("ramp.wav"),
            &Stereo {
                sample_rate: 48_000,
                left: ramp.clone(),
                right: ramp,
            },
        )
        .unwrap();
        let mut project = Project::default();
        // One beat at 120 bpm (0.5 s), from 0.25 s into the file, reversed.
        let clip = Clip {
            id: 1,
            track: 1,
            name: "r".into(),
            start: 4.0,
            length: 1.0,
            content: ClipContent::Audio {
                source: "ramp.wav".into(),
                offset_seconds: 0.25,
                gain_db: 0.0,
                fade_in_beats: 0.0,
                fade_out_beats: 0.0,
                props: AudioClipProps {
                    reversed: true,
                    reverse_anchor: 1.0,
                    ..Default::default()
                },
                warp: Default::default(),
            },
            takes: Vec::new(),
            active_take: None,
            link: None,
            controllers: Vec::new(),
            envelopes: Vec::new(),
        };
        project.clips.push(clip.clone());
        let mut cache = SampleCache::new();
        cache.set_base_dir(Some(dir.clone()));
        let a = render_clip(&project, &clip, 48_000, &mut cache).unwrap();
        assert_eq!(a.len(), 24_000);
        // 0.1 s in: content second 0.35 plays file second 0.65.
        assert!((a.left[4_800] - 0.65).abs() < 1e-3, "{}", a.left[4_800]);
        assert_eq!(mono(&a).len(), a.len());
        // The region around it: silence, then the clip, then silence.
        let r = render_region(&project, 1, 3.0, 6.0, 48_000, &mut cache);
        assert_eq!(r.len(), 72_000);
        assert_eq!(r.left[1000], 0.0);
        assert!((r.left[24_000 + 4_800] - 0.65).abs() < 1e-3);
        assert_eq!(r.left[60_000], 0.0);
        std::fs::remove_dir_all(dir).ok();
    }
}
