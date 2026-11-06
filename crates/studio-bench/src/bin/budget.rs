//! CPU budget report: `cargo run -p studio-bench --release --bin budget [-- --seconds N]`.
//!
//! Renders the stress project (16 tracks, every built-in synth and effect, dense notes) and
//! reports its real-time factor, then the cost of each built-in device on its own, as a share
//! of one core in real time. Prints Markdown, ready for `docs/PERFORMANCE.md`.

use std::time::Duration;
use studio_bench::*;

fn pct(spent: Duration, seconds: f64) -> f64 {
    spent.as_secs_f64() / seconds * 100.0
}

/// Best of `runs`: the least disturbed by whatever else the machine is doing.
fn best(runs: usize, mut f: impl FnMut() -> Duration) -> Duration {
    (0..runs).map(|_| f()).min().unwrap_or_default()
}

fn main() {
    let mut seconds = STRESS_SECONDS;
    let mut runs = 3;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--seconds" => seconds = args.next().and_then(|v| v.parse().ok()).unwrap_or(seconds),
            "--runs" => runs = args.next().and_then(|v| v.parse().ok()).unwrap_or(runs),
            _ => {
                eprintln!("usage: budget [--seconds N] [--runs N]");
                std::process::exit(2);
            }
        }
    }

    let project = stress_project();
    let notes: usize = project
        .clips
        .iter()
        .map(|c| match &c.content {
            studio_core::ClipContent::Midi { notes } => notes.len(),
            _ => 0,
        })
        .sum();
    let mut peak = 0f32;
    let whole = best(runs, || {
        let mut r = renderer_for(&project);
        let (t, p) = time_render(&mut r, &project, seconds);
        peak = p;
        t
    });
    let rtf = seconds / whole.as_secs_f64();
    println!("## Stress project\n");
    println!(
        "{} tracks, {} notes, {} effects, {seconds} s at {} Hz, block {}, best of {runs}.\n",
        project.tracks.len(),
        notes,
        project
            .tracks
            .iter()
            .map(|t| t.bus.effects.len())
            .sum::<usize>()
            + project.master.effects.len(),
        SAMPLE_RATE,
        studio_engine::BLOCK,
    );
    println!("| Metric | Value |\n| --- | --- |");
    println!("| Wall time | {:.3} s |", whole.as_secs_f64());
    println!("| Real-time factor | {rtf:.1}x |");
    println!("| CPU (one core) | {:.1} % |", pct(whole, seconds));
    println!(
        "| Per block ({} frames, {:.2} ms budget) | {:.1} µs |",
        studio_engine::BLOCK,
        studio_engine::BLOCK as f64 / SAMPLE_RATE as f64 * 1e3,
        whole.as_secs_f64() * 1e6 / (seconds * SAMPLE_RATE as f64 / studio_engine::BLOCK as f64)
    );
    println!("| Output peak | {peak:.3} |");
    let threads = studio_engine::default_threads();
    if threads > 1 {
        let par = best(runs, || {
            let mut r = renderer_with_threads(&project, threads);
            time_render(&mut r, &project, seconds).0
        });
        println!(
            "| Real-time factor, {threads} threads | {:.1}x ({:.2}x faster) |",
            seconds / par.as_secs_f64(),
            whole.as_secs_f64() / par.as_secs_f64()
        );
        println!(
            "| Per block, {threads} threads | {:.1} µs |",
            par.as_secs_f64() * 1e6 / (seconds * SAMPLE_RATE as f64 / studio_engine::BLOCK as f64)
        );
    }
    let idle = best(runs, || {
        let mut r = renderer_with_threads(&project, threads);
        time_idle(&mut r, &project, 12.0, seconds)
    });
    println!(
        "| Stopped, tails gone (an idle studio), {threads} threads | {:.2} % CPU |",
        pct(idle, seconds)
    );
    println!();

    let song = arrangement_project();
    let song_notes: usize = song
        .clips
        .iter()
        .map(|c| match &c.content {
            studio_core::ClipContent::Midi { notes } => notes.len(),
            _ => 0,
        })
        .sum();
    let from = (ARRANGEMENT_BARS * 2) as f64; // the middle of the song
    let t = best(runs, || {
        let mut r = renderer_for(&song);
        time_render_from(&mut r, &song, from, seconds).0
    });
    println!("## Arrangement project\n");
    println!(
        "{} tracks of `synth.gameboy`, {} clips, {song_notes} notes, {seconds} s from bar {}.\n",
        song.tracks.len(),
        song.clips.len(),
        ARRANGEMENT_BARS / 2 + 1,
    );
    println!("| Metric | Value |\n| --- | --- |");
    println!("| Real-time factor | {:.1}x |", seconds / t.as_secs_f64());
    println!("| CPU (one core) | {:.1} % |", pct(t, seconds));
    println!(
        "| Per block | {:.1} µs |\n",
        t.as_secs_f64() * 1e6 / (seconds * SAMPLE_RATE as f64 / studio_engine::BLOCK as f64)
    );

    println!("## Instruments (one instance, dense pattern)\n");
    println!("| Device | CPU (one core) | Real-time factor |\n| --- | ---: | ---: |");
    let mut rows = Vec::new();
    for (info, make) in studio_synths::REGISTRY {
        let t = best(runs, || {
            time_instrument(make(SAMPLE_RATE).as_mut(), seconds)
        });
        rows.push((info.kind, t));
    }
    rows.sort_by_key(|r| std::cmp::Reverse(r.1));
    for (k, t) in &rows {
        println!(
            "| `{k}` | {:.2} % | {:.0}x |",
            pct(*t, seconds),
            seconds / t.as_secs_f64()
        );
    }

    println!("\n## Effects (one instance, stereo saw + noise bursts)\n");
    println!("| Device | CPU (one core) | Real-time factor |\n| --- | ---: | ---: |");
    let mut rows = Vec::new();
    for (info, make) in studio_fx::REGISTRY {
        let t = best(runs, || time_effect(make(SAMPLE_RATE).as_mut(), seconds));
        rows.push((info.kind, t));
    }
    rows.sort_by_key(|r| std::cmp::Reverse(r.1));
    for (k, t) in &rows {
        println!(
            "| `{k}` | {:.2} % | {:.0}x |",
            pct(*t, seconds),
            seconds / t.as_secs_f64()
        );
    }
}
