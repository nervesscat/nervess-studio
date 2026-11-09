//! One error record: what went wrong, where, and which action-log entry it came after.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Warn,
    Error,
    /// A panic, on any thread.
    Panic,
}

/// Which part of the studio the record came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Source {
    Server,
    Engine,
    AudioThread,
    Host,
    Mcp,
    Files,
    Ui,
    Desktop,
    Other,
}

/// One line of `errors.jsonl`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Record {
    /// Unique across runs: the session and a counter within it. Names a record for
    /// `dev_error_context`.
    #[serde(default)]
    pub id: String,
    /// Unix time in milliseconds.
    pub ts_ms: u64,
    pub level: Level,
    pub source: Source,
    pub message: String,
    /// What was going on: route, command, device, plugin path, the thread, the call site.
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub context: Map<String, Value>,
    /// Panics only: the stack where it happened.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backtrace: Option<String>,
    pub version: String,
    /// The git sha the binary was built from, when built from a checkout.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git_sha: Option<String>,
    /// Which run of the studio this was (one per process).
    pub session: String,
    /// Seq of the last action-log entry written when this happened (none when no action log is
    /// open in this process).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action_seq: Option<u64>,
    /// The action log was paused then: nothing after `action_seq` was recorded.
    #[serde(default, skip_serializing_if = "is_false")]
    pub action_paused: bool,
    /// The same problem gets the same fingerprint: source, level and the message with its
    /// numbers replaced. Groups repeats.
    pub fingerprint: String,
}

fn is_false(b: &bool) -> bool {
    !*b
}

impl Record {
    /// A record stamped now, linked to the action log as it stands.
    pub fn new(level: Level, source: Source, message: impl Into<String>) -> Self {
        let message = message.into();
        let (action_seq, action_paused) = crate::action_link();
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let session = crate::session();
        Self {
            id: format!("{session}.{}", NEXT.fetch_add(1, Ordering::Relaxed)),
            ts_ms: now_ms(),
            level,
            source,
            fingerprint: fingerprint(source, level, &message),
            message,
            context: Map::new(),
            backtrace: None,
            version: env!("CARGO_PKG_VERSION").to_string(),
            git_sha: match env!("NERVESS_GIT_SHA") {
                "" => None,
                sha => Some(sha.to_string()),
            },
            session: session.to_string(),
            action_seq,
            action_paused,
        }
    }

    /// Adds one context field. A value that does not serialize is skipped.
    pub fn with(mut self, key: &str, value: impl Serialize) -> Self {
        if let Ok(v) = serde_json::to_value(value) {
            self.context.insert(key.to_string(), v);
        }
        self
    }

    /// Stamps the record with an earlier time (an audio-thread event's own).
    pub fn at(mut self, ts_ms: u64) -> Self {
        self.ts_ms = ts_ms;
        self
    }

    /// Links the record to an action-log seq (and whether the log was paused), as it was then.
    pub fn linked(mut self, action_seq: Option<u64>, action_paused: bool) -> Self {
        self.action_seq = action_seq;
        self.action_paused = action_paused;
        self
    }

    pub fn with_backtrace(mut self, backtrace: String) -> Self {
        self.backtrace = Some(backtrace);
        self
    }
}

/// Stable across runs and across the numbers in a message: FNV-1a over the source, level and
/// the first 200 characters of the message with every digit run turned into `#`.
pub fn fingerprint(source: Source, level: Level, message: &str) -> String {
    let mut text = format!("{source:?}|{level:?}|");
    let mut in_digits = false;
    for c in message.chars().take(200) {
        if c.is_ascii_digit() {
            if !in_digits {
                text.push('#');
            }
            in_digits = true;
        } else {
            in_digits = false;
            text.push(c);
        }
    }
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in text.bytes() {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x100_0000_01b3);
    }
    format!("{hash:016x}")
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_do_not_change_the_fingerprint() {
        let a = fingerprint(Source::Engine, Level::Error, "xrun at 1024 frames");
        let b = fingerprint(Source::Engine, Level::Error, "xrun at 4096 frames");
        assert_eq!(a, b);
        assert_ne!(
            a,
            fingerprint(Source::Ui, Level::Error, "xrun at 1024 frames")
        );
        assert_ne!(
            a,
            fingerprint(Source::Engine, Level::Warn, "xrun at 1024 frames")
        );
    }

    #[test]
    fn a_record_round_trips_and_leaves_out_empty_fields() {
        let rec = Record::new(Level::Warn, Source::Mcp, "slow tool").with("tool", "render");
        let line = serde_json::to_string(&rec).unwrap();
        assert!(!line.contains("backtrace") && !line.contains("action_paused"));
        let back: Record = serde_json::from_str(&line).unwrap();
        assert_eq!(back, rec);
        assert_eq!(back.context["tool"], "render");
    }
}
