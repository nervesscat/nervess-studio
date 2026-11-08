//! `nervess errors`: the studio's dev error log from the shell: the errors grouped by problem,
//! the records themselves, following new ones, and the action-log entries around one error.
//! Reads `<data dir>/logs/errors.jsonl`; `--data` picks another data dir.

use anyhow::{bail, Result};
use clap::Args;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::path::PathBuf;
use std::time::Duration;
use studio_errors::query::{self, Filter};

#[derive(Args)]
pub struct ErrorsArgs {
    /// The data dir (default: the studio's own).
    #[arg(long)]
    data: Option<PathBuf>,
    /// Only errors at or after this unix time in ms.
    #[arg(long)]
    since: Option<u64>,
    /// warn, error or panic.
    #[arg(long)]
    level: Option<String>,
    /// server, engine, audio-thread, host, mcp, files, ui, desktop, other.
    #[arg(long)]
    source: Option<String>,
    /// The newest this many to show (default 200).
    #[arg(long, default_value_t = 200)]
    limit: usize,
    /// Print the records instead of the groups by problem.
    #[arg(long)]
    ungrouped: bool,
    /// Keep running and print each new record as it is written (one JSON line each).
    #[arg(long)]
    follow: bool,
    /// Print this error (by id) with the action-log entries around it.
    #[arg(long = "with-actions", value_name = "ID")]
    with_actions: Option<String>,
    /// How many action-log entries before and after the error to show.
    #[arg(long, default_value_t = 5)]
    around: u64,
}

pub fn run(args: ErrorsArgs) -> Result<i32> {
    let data = args
        .data
        .clone()
        .unwrap_or_else(studio_server::default_data_dir);
    let path = query::default_path(&data);
    if let Some(id) = &args.with_actions {
        return with_actions(&data, &path, id, args.around);
    }
    let filter = Filter {
        since_ms: args.since,
        level: args
            .level
            .as_deref()
            .map(query::parse_level)
            .transpose()
            .map_err(anyhow::Error::msg)?,
        source: args
            .source
            .as_deref()
            .map(query::parse_source)
            .transpose()
            .map_err(anyhow::Error::msg)?,
        limit: Some(args.limit.max(1)),
    };
    if args.follow {
        return follow(&path, &filter);
    }
    let records = query::query(&path, &filter)?;
    let out: Value = if args.ungrouped {
        serde_json::to_value(&records)?
    } else {
        serde_json::to_value(query::group(&records))?
    };
    println!("{}", serde_json::to_string_pretty(&out)?);
    Ok(0)
}

fn with_actions(
    data: &std::path::Path,
    path: &std::path::Path,
    id: &str,
    around: u64,
) -> Result<i32> {
    let Some(error) = query::find(path, id)? else {
        bail!("no error with id {id:?} in {}", path.display());
    };
    let actions = match error.action_seq {
        Some(seq) => {
            let entries = studio_log::read_all_rotated(&data.join("actions.jsonl"))?;
            studio_log::around(&entries, seq, around, around)
        }
        None => Vec::new(),
    };
    let out = json!({
        "error": error,
        "action_seq": error.action_seq,
        "action_paused": error.action_paused,
        "actions": actions,
    });
    println!("{}", serde_json::to_string_pretty(&out)?);
    Ok(0)
}

/// Prints the records as they are written, until interrupted.
fn follow(path: &std::path::Path, filter: &Filter) -> Result<i32> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut first = true;
    loop {
        for rec in query::query(
            path,
            &Filter {
                limit: None,
                ..filter.clone()
            },
        )? {
            if seen.insert(rec.id.clone()) && !first {
                println!("{}", serde_json::to_string(&rec)?);
            }
        }
        first = false;
        std::thread::sleep(Duration::from_millis(500));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unknown_id_is_an_error_and_a_known_one_prints() {
        let dir = std::env::temp_dir().join(format!("cli-errlog-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = query::default_path(&dir);
        let mut f = studio_errors::ErrorFile::open(&path).unwrap();
        let rec = studio_errors::Record::new(
            studio_errors::Level::Error,
            studio_errors::Source::Ui,
            "boom",
        );
        let id = rec.id.clone();
        f.append(&rec).unwrap();
        drop(f);
        assert!(with_actions(&dir, &path, "nope", 5).is_err());
        assert_eq!(with_actions(&dir, &path, &id, 5).unwrap(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
