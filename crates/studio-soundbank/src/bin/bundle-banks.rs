//! Fetches the starter sets that ship inside the app (see `studio_soundbank::bundle`):
//!
//!     cargo run --release -p studio-soundbank --bin bundle-banks -- --out build/soundbanks
//!
//! Each set comes from its pinned URL in the catalog and is checked against its SHA-256. A
//! mismatch fails the build (exit 1). Without a network the folder is still made, the sets that
//! could not be fetched are listed and the build goes on (exit 0): the app then offers them as
//! downloads. `--require` makes that an error too (release builds). `--ids a,b` picks other
//! sets than the starter ones.

use std::path::PathBuf;
use std::process::ExitCode;
use studio_soundbank::bundle::{self, Outcome};
use studio_soundbank::HttpFetch;

fn main() -> ExitCode {
    let mut out = PathBuf::from("build/soundbanks");
    let mut require = false;
    let mut ids: Option<Vec<String>> = None;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--out" => match args.next() {
                Some(v) => out = PathBuf::from(v),
                None => return usage("--out needs a folder"),
            },
            "--ids" => match args.next() {
                Some(v) => ids = Some(v.split(',').map(str::to_string).collect()),
                None => return usage("--ids needs a comma-separated list"),
            },
            "--require" => require = true,
            "-h" | "--help" => return usage(""),
            other => return usage(&format!("unknown argument `{other}`")),
        }
    }
    let entries = match &ids {
        None => bundle::starter_entries(),
        Some(ids) => {
            let all = studio_soundbank::catalog::entries();
            let mut picked = Vec::new();
            for id in ids {
                match all.iter().find(|e| e.id == *id) {
                    Some(e) => picked.push(e.clone()),
                    None => return usage(&format!("no catalog entry `{id}`")),
                }
            }
            picked
        }
    };
    let last = std::sync::Mutex::new((String::new(), String::new()));
    let progress = |id: &str, _b: u64, _t: Option<u64>, stage: &str| {
        let mut l = last.lock().unwrap();
        if (l.0.as_str(), l.1.as_str()) != (id, stage) {
            eprintln!("  {id}: {stage}");
            *l = (id.to_string(), stage.to_string());
        }
    };
    eprintln!(
        "bundle-banks: {} sets into {}",
        entries.len(),
        out.display()
    );
    let report = match bundle::build(&entries, &out, &HttpFetch, &progress) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("bundle-banks: error: {e}");
            return ExitCode::from(1);
        }
    };
    for (id, o) in &report.sets {
        match o {
            Outcome::Fetched { bytes } => {
                println!("fetched   {id} ({:.1} MB)", *bytes as f64 / 1e6)
            }
            Outcome::Kept => println!("kept      {id}"),
            Outcome::HashMismatch(e) => println!("MISMATCH  {id}: {e}"),
            Outcome::Unavailable(e) => println!("missing   {id}: {e}"),
        }
    }
    if !report.mismatches().is_empty() {
        eprintln!(
            "\nbundle-banks: FAILED: the download of {} does not match the SHA-256 pinned in the catalog. \
             Nothing from it was kept. Either the source changed (check it, then update the pin in \
             crates/studio-soundbank/src/catalog.json) or the download was tampered with.",
            report.mismatches().join(", ")
        );
        return ExitCode::from(1);
    }
    let missing = report.unavailable();
    if !missing.is_empty() {
        eprintln!(
            "\nbundle-banks: WARNING: {} of {} sets could not be fetched ({}). This build ships \
             without them; the app lists them in its Banks tab as downloads. {}",
            missing.len(),
            report.sets.len(),
            missing.join(", "),
            if require {
                "--require is set: failing."
            } else {
                "Run again with a network to bundle them."
            }
        );
        if require {
            return ExitCode::from(2);
        }
    }
    eprintln!(
        "bundle-banks: {} of {} sets bundled in {}",
        report.bundled(),
        report.sets.len(),
        out.display()
    );
    ExitCode::SUCCESS
}

fn usage(problem: &str) -> ExitCode {
    if !problem.is_empty() {
        eprintln!("bundle-banks: {problem}");
    }
    eprintln!("usage: bundle-banks [--out <folder>] [--ids <id,id>] [--require]");
    ExitCode::from(if problem.is_empty() { 0 } else { 64 })
}
