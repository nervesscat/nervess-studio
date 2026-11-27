//! `nervess play`: audition a project on the default audio device from the terminal, with a
//! position and master peak line on stderr. Stops at the end of the range (or loops it).

use anyhow::Result;
use std::path::Path;
use studio_core::{Beats, Project};

#[cfg_attr(not(feature = "audio"), allow(dead_code))]
pub struct Range {
    pub from: Beats,
    /// Stop (or loop back) here; default the end of the last clip plus the tail.
    pub to: Option<Beats>,
    pub tail_seconds: f64,
    pub looped: bool,
    /// Stop after this many seconds whatever happens.
    pub max_seconds: Option<f64>,
}

/// The beat playback ends at.
#[cfg_attr(not(feature = "audio"), allow(dead_code))]
pub fn end_beat(project: &Project, range: &Range) -> Beats {
    range.to.unwrap_or_else(|| {
        // The tail, in beats at the tempo at the end.
        project.length_beats() + range.tail_seconds * project.tempo_bpm / 60.0
    })
}

#[cfg(feature = "audio")]
pub fn play(project: &Project, base_dir: Option<&Path>, range: &Range) -> Result<()> {
    use std::io::Write;
    use std::time::{Duration, Instant};
    use studio_engine::analysis::to_db;

    let end = end_beat(project, range);
    if end <= range.from {
        anyhow::bail!("nothing to play: the project has no clips after the start (give --to)");
    }
    let mut engine =
        studio_engine::AudioEngine::start().map_err(|e| anyhow::anyhow!("no audio output: {e}"))?;
    let info = engine.info().clone();
    eprintln!(
        "playing {:?} on {} at {} Hz (Ctrl-C stops)",
        project.name, info.device, info.sample_rate
    );
    let mut p = project.clone();
    if range.looped {
        p.loop_region = Some((range.from, end));
    } else {
        p.loop_region = None;
    }
    engine.set_sample_dir(base_dir.map(Path::to_path_buf));
    engine.set_project(&p);
    engine.seek(range.from);
    // The loop below ends playback at `end` (the tail after the last bar, or `--to`).
    engine.set_run_past_end(true);
    engine.play();
    let monitor = engine.monitor();
    let started = Instant::now();
    let mut last_pos = range.from;
    loop {
        std::thread::sleep(Duration::from_millis(50));
        engine.poll();
        let t = monitor.transport();
        let frame = monitor.meters().frame();
        let peak = frame.master[0].max(frame.master[1]);
        let bar = ((to_db(peak) + 60.0).clamp(0.0, 60.0) / 3.0) as usize;
        eprint!(
            "\r{:>8.2} / {:.2} beats  {:>6.1} dB {:<20}",
            t.position_beats,
            end,
            to_db(peak).max(-99.0),
            "#".repeat(bar)
        );
        let _ = std::io::stderr().flush();
        let timed_out = range
            .max_seconds
            .is_some_and(|m| started.elapsed().as_secs_f64() >= m);
        // Done: past the end (and not looping), stopped by the engine, or out of time.
        let done = (!range.looped && t.position_beats >= end)
            || (!t.playing && started.elapsed() > Duration::from_millis(500))
            || timed_out;
        if done {
            break;
        }
        last_pos = t.position_beats;
    }
    engine.stop();
    engine.poll();
    eprintln!("\nstopped at beat {last_pos:.2}");
    Ok(())
}

#[cfg(not(feature = "audio"))]
pub fn play(_project: &Project, _base_dir: Option<&Path>, _range: &Range) -> Result<()> {
    anyhow::bail!("this nervess was built without audio output (the `audio` feature)")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_end_is_the_last_clip_plus_the_tail() {
        let p = Project {
            tempo_bpm: 120.0,
            ..Default::default()
        };
        let r = Range {
            from: 0.0,
            to: None,
            tail_seconds: 1.0,
            looped: false,
            max_seconds: None,
        };
        assert_eq!(end_beat(&p, &r), 2.0, "an empty project: just the tail");
        let r = Range { to: Some(8.0), ..r };
        assert_eq!(end_beat(&p, &r), 8.0);
    }
}
