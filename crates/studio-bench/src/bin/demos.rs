//! Demo render report: `cargo run -p studio-bench --release --bin demos [-- --threads N]
//! [--runs N] [--seconds S] [demo-name ...]`.
//!
//! Renders every song under `demos/` (or the ones named) from the start, in [`BLOCK`]-frame
//! blocks as the realtime engine would, and prints its CPU as a share of one core in real time,
//! with a hash of the output's bits: two builds that print the same hash rendered bit-identical
//! audio, so a performance change can show it did not change the sound. A change that is
//! meant to move the sound a little can `--dump DIR` both builds' output and compare them.
//!
//! `--realtime` instead plays each demo through the realtime engine (`realtime::channel`, its
//! worker pool, meters and analysis) in 256-frame callbacks paced at real time, for `--seconds`
//! (default 20) from `--from` seconds in, and reports the whole process's CPU time (every
//! thread, from `/proc/self/stat`, Linux only) as a share of one core: what a laptop's
//! activity monitor shows for the engine while a song plays.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use studio_bench::{renderer_with_threads, SAMPLE_RATE};
use studio_engine::BLOCK;

/// `--dump DIR`: each render's output is also written there as raw little-endian `f32`,
/// left and right blocks interleaved, `<project name>.f32`.
static DUMP: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// FNV-1a over the bits of every sample.
fn hash(h: &mut u64, x: &[f32]) {
    for v in x {
        for b in v.to_bits().to_le_bytes() {
            *h ^= b as u64;
            *h = h.wrapping_mul(0x100_0000_01b3);
        }
    }
}

struct Run {
    spent: Duration,
    seconds: f64,
    peak: f32,
    hash: u64,
}

fn render(project: &studio_core::Project, threads: usize, limit: Option<f64>) -> Run {
    let mut r = renderer_with_threads(project, threads);
    let seconds = limit.unwrap_or_else(|| project.beats_to_seconds(project.length_beats()) + 2.0);
    let total = (seconds * SAMPLE_RATE as f64) as usize;
    let (mut l, mut rr) = ([0f32; BLOCK], [0f32; BLOCK]);
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    let mut peak = 0f32;
    let mut spent = Duration::ZERO;
    let mut pos = 0;
    let mut dump = DUMP.get().map(|d| {
        let path = Path::new(d).join(format!("{}.f32", project.name));
        std::io::BufWriter::new(
            std::fs::File::create(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display())),
        )
    });
    while pos < total {
        l.fill(0.0);
        rr.fill(0.0);
        let beat = project.seconds_to_beats(pos as f64 / SAMPLE_RATE as f64);
        let t0 = Instant::now();
        r.render_block(beat, &mut l, &mut rr);
        spent += t0.elapsed();
        peak = l.iter().chain(&rr).fold(peak, |m, x| m.max(x.abs()));
        hash(&mut h, &l);
        hash(&mut h, &rr);
        if let Some(f) = dump.as_mut() {
            use std::io::Write;
            for x in l.iter().chain(&rr) {
                f.write_all(&x.to_le_bytes()).unwrap();
            }
        }
        pos += BLOCK;
    }
    Run {
        spent,
        seconds,
        peak,
        hash: h,
    }
}

/// This process's user + system CPU time so far, every thread (Linux; zero elsewhere).
fn process_cpu() -> Duration {
    let Ok(stat) = std::fs::read_to_string("/proc/self/stat") else {
        return Duration::ZERO;
    };
    // Fields after the command name (which may hold spaces) start at field 3.
    let rest = stat.rsplit_once(')').map_or("", |(_, r)| r);
    let f: Vec<u64> = rest
        .split_whitespace()
        .map(|x| x.parse().unwrap_or(0))
        .collect();
    // utime and stime are fields 14 and 15, in clock ticks (100 Hz on Linux).
    let ticks = f.get(11).copied().unwrap_or(0) + f.get(12).copied().unwrap_or(0);
    Duration::from_millis(ticks * 10)
}

/// Plays `project` through the realtime engine at real-time pace for `seconds` from `from`;
/// returns the process CPU spent and the engine's own DSP load reading.
fn play_realtime(project: &studio_core::Project, from: f64, seconds: f64) -> (Duration, f32) {
    const FRAMES: usize = 256;
    let (mut ctl, mut proc) = studio_engine::realtime::channel(SAMPLE_RATE);
    ctl.set_project(project);
    ctl.seek(project.seconds_to_beats(from));
    ctl.play();
    let mut out = vec![0f32; FRAMES * 2];
    let period = Duration::from_secs_f64(FRAMES as f64 / SAMPLE_RATE as f64);
    let callbacks = (seconds / period.as_secs_f64()) as usize;
    let cpu0 = process_cpu();
    let t0 = Instant::now();
    let mut load = 0f32;
    for i in 0..callbacks {
        proc.process(&mut out, 2);
        if i % 64 == 0 {
            ctl.poll();
        }
        load += proc_load(&ctl);
        let due = t0 + period * (i as u32 + 1);
        if let Some(wait) = due.checked_duration_since(Instant::now()) {
            std::thread::sleep(wait);
        }
    }
    (process_cpu() - cpu0, load / callbacks.max(1) as f32)
}

fn proc_load(ctl: &studio_engine::realtime::Controller) -> f32 {
    ctl.monitor().transport().cpu_load
}

fn demo_files(only: &[String]) -> Vec<PathBuf> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../demos");
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .flatten()
        .filter(|e| e.path().is_dir())
        .flat_map(|e| std::fs::read_dir(e.path()).into_iter().flatten().flatten())
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "nervess"))
        .filter(|p| {
            only.is_empty()
                || only.iter().any(|n| {
                    p.file_stem()
                        .is_some_and(|s| s.to_string_lossy().contains(n))
                })
        })
        .collect();
    files.sort();
    files
}

fn main() {
    let mut threads = 1;
    let mut runs = 3;
    let mut limit = None;
    let mut only = Vec::new();
    let mut realtime = false;
    let mut from = 0.0;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--threads" => threads = args.next().and_then(|v| v.parse().ok()).unwrap_or(threads),
            "--runs" => runs = args.next().and_then(|v| v.parse().ok()).unwrap_or(runs),
            "--realtime" => realtime = true,
            "--dump" => {
                if let Some(d) = args.next() {
                    let _ = DUMP.set(d);
                }
            }
            "--from" => from = args.next().and_then(|v| v.parse().ok()).unwrap_or(from),
            "--seconds" => limit = args.next().and_then(|v| v.parse().ok()),
            "-h" | "--help" => {
                eprintln!("usage: demos [--realtime [--from S]] [--dump DIR] [--threads N] [--runs N] [--seconds S] [demo ...]");
                return;
            }
            name => only.push(name.to_string()),
        }
    }
    if realtime {
        let seconds = limit.unwrap_or(20.0);
        println!(
            "| Demo | Process CPU, realtime engine, {seconds} s from {from} s | Engine DSP load |"
        );
        println!("| --- | ---: | ---: |");
        for path in demo_files(&only) {
            let name = path.file_stem().unwrap().to_string_lossy().to_string();
            let Ok(project) = studio_files::project::open(&path) else {
                eprintln!("{name}: cannot open");
                continue;
            };
            let (cpu, load) = play_realtime(&project, from, seconds);
            println!(
                "| {name} | {:.1} % | {:.1} % |",
                cpu.as_secs_f64() / seconds * 100.0,
                load * 100.0
            );
        }
        return;
    }
    println!(
        "| Demo | Tracks | Devices | Audio | CPU (one core, {threads} thread{}) | Peak | Hash |",
        if threads == 1 { "" } else { "s" }
    );
    println!("| --- | ---: | ---: | ---: | ---: | ---: | --- |");
    for path in demo_files(&only) {
        let name = path.file_stem().unwrap().to_string_lossy().to_string();
        let project = match studio_files::project::open(&path) {
            Ok(p) => p,
            Err(e) => {
                eprintln!("{name}: {e}");
                continue;
            }
        };
        let devices: usize = project
            .tracks
            .iter()
            .map(|t| t.instrument.is_some() as usize + t.bus.effects.len())
            .sum::<usize>()
            + project.master.effects.len();
        // Best of `runs`: the least disturbed by whatever else the machine is doing.
        let best = (0..runs.max(1))
            .map(|_| render(&project, threads, limit))
            .min_by_key(|r| r.spent)
            .unwrap();
        println!(
            "| {name} | {} | {devices} | {:.1} s | {:.1} % | {:.3} | `{:016x}` |",
            project.tracks.len(),
            best.seconds,
            best.spent.as_secs_f64() / best.seconds * 100.0,
            best.peak,
            best.hash,
        );
    }
}
