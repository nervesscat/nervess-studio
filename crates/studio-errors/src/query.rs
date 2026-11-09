//! Reading the dev error log back: filters, groups by fingerprint, one record by id, clearing.

use crate::file::{self, rotated, ROTATED_KEPT};
use crate::{Level, Record, Source};
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::Path;

/// What to keep. Every field is optional; `limit` keeps the newest matches.
#[derive(Debug, Default, Clone)]
pub struct Filter {
    /// Only records at or after this unix ms.
    pub since_ms: Option<u64>,
    pub level: Option<Level>,
    pub source: Option<Source>,
    pub limit: Option<usize>,
}

impl Filter {
    fn matches(&self, r: &Record) -> bool {
        self.since_ms.is_none_or(|t| r.ts_ms >= t)
            && self.level.is_none_or(|l| r.level == l)
            && self.source.is_none_or(|s| r.source == s)
    }
}

/// The file the studio writes by default: `<data dir>/logs/errors.jsonl` (the server's log dir
/// is `logs` in the data dir unless `log.dir` says otherwise).
pub fn default_path(data_dir: &Path) -> std::path::PathBuf {
    data_dir.join("logs").join("errors.jsonl")
}

/// A level as the API and tools write it: `warn`, `error` or `panic`.
pub fn parse_level(text: &str) -> Result<Level, String> {
    serde_json::from_value(serde_json::Value::String(text.into()))
        .map_err(|_| format!("level {text:?} is not warn, error or panic"))
}

/// A source as the API and tools write it, e.g. `audio-thread`, `host`, `ui`.
pub fn parse_source(text: &str) -> Result<Source, String> {
    serde_json::from_value(serde_json::Value::String(text.into())).map_err(|_| {
        format!("source {text:?} is not one of server, engine, audio-thread, host, mcp, files, ui, desktop, other")
    })
}

/// The matching records, oldest first; with a `limit`, the newest that many.
pub fn query(path: &Path, filter: &Filter) -> std::io::Result<Vec<Record>> {
    let mut out: Vec<Record> = file::read_all(path)?
        .into_iter()
        .filter(|r| filter.matches(r))
        .collect();
    if let Some(n) = filter.limit {
        let skip = out.len().saturating_sub(n);
        out.drain(..skip);
    }
    Ok(out)
}

/// One problem seen many times: records with the same fingerprint.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Group {
    pub fingerprint: String,
    pub level: Level,
    pub source: Source,
    /// The message of the latest record.
    pub message: String,
    pub count: usize,
    pub first_ts_ms: u64,
    pub last_ts_ms: u64,
    /// The latest record's id, for `dev_error_context`.
    pub last_id: String,
    /// The latest record's action-log seq, when it had one.
    pub last_action_seq: Option<u64>,
}

/// Groups records by fingerprint, most recent first.
pub fn group(records: &[Record]) -> Vec<Group> {
    let mut by: BTreeMap<&str, Group> = BTreeMap::new();
    for r in records {
        by.entry(r.fingerprint.as_str())
            .and_modify(|g| {
                g.count += 1;
                g.first_ts_ms = g.first_ts_ms.min(r.ts_ms);
                if r.ts_ms >= g.last_ts_ms {
                    g.last_ts_ms = r.ts_ms;
                    g.message = r.message.clone();
                    g.last_id = r.id.clone();
                    g.last_action_seq = r.action_seq;
                }
            })
            .or_insert_with(|| Group {
                fingerprint: r.fingerprint.clone(),
                level: r.level,
                source: r.source,
                message: r.message.clone(),
                count: 1,
                first_ts_ms: r.ts_ms,
                last_ts_ms: r.ts_ms,
                last_id: r.id.clone(),
                last_action_seq: r.action_seq,
            });
    }
    let mut out: Vec<Group> = by.into_values().collect();
    out.sort_by(|a, b| b.last_ts_ms.cmp(&a.last_ts_ms));
    out
}

/// The record with this id, if the live or a rotated file has it.
pub fn find(path: &Path, id: &str) -> std::io::Result<Option<Record>> {
    Ok(file::read_all(path)?.into_iter().find(|r| r.id == id))
}

/// Deletes the live file and every rotated one. Returns how many files were removed.
pub fn clear(path: &Path) -> std::io::Result<usize> {
    let mut removed = 0;
    for p in std::iter::once(path.to_path_buf()).chain((1..=ROTATED_KEPT).map(|n| rotated(path, n)))
    {
        if p.exists() {
            std::fs::remove_file(&p)?;
            removed += 1;
        }
    }
    Ok(removed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file::ErrorFile;

    fn rec(ts: u64, msg: &str, seq: Option<u64>) -> Record {
        let mut r = Record::new(Level::Error, Source::Ui, msg);
        r.ts_ms = ts;
        r.action_seq = seq;
        r
    }

    #[test]
    fn filters_groups_finds_and_clears() {
        let dir = std::env::temp_dir().join(format!("errquery-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("errors.jsonl");
        let mut f = ErrorFile::open(&path).unwrap();
        let a = rec(100, "save failed at 1", Some(3));
        let b = rec(200, "save failed at 2", Some(5));
        let mut c = Record::new(Level::Warn, Source::Engine, "xrun");
        c.ts_ms = 300;
        for r in [&a, &b, &c] {
            f.append(r).unwrap();
        }
        drop(f);

        let errs = query(
            &path,
            &Filter {
                level: Some(Level::Error),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(errs.len(), 2);
        let newest = query(
            &path,
            &Filter {
                limit: Some(1),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(newest[0].message, "xrun");
        let since = query(
            &path,
            &Filter {
                since_ms: Some(150),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(since.len(), 2);

        let groups = group(&[a.clone(), b.clone(), c.clone()]);
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].message, "xrun", "most recent first");
        let save = groups.iter().find(|g| g.count == 2).unwrap();
        assert_eq!(save.last_action_seq, Some(5));
        assert_eq!(save.last_id, b.id);

        assert_eq!(find(&path, &a.id).unwrap().unwrap().message, a.message);
        assert!(find(&path, "nope").unwrap().is_none());
        assert_eq!(clear(&path).unwrap(), 1);
        assert!(query(&path, &Filter::default()).unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
