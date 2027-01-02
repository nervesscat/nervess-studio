//! The agent inbox: requests the human posts to agents ("make the bass darker") and the replies
//! agents mark them handled with. Neither is a project edit: both are taste events in the action
//! log, and the inbox is derived from the log, so it survives restarts.

use crate::{privacy, Entry};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::path::Path;
use studio_core::{Action, Actor, Id, Session, Source};

/// A request posted: `{id, text, track?}`.
pub const REQUEST_EVENT: &str = "agent_request";
/// A request handled: `{id, reply, by}`.
pub const HANDLED_EVENT: &str = "agent_request_handled";

/// A request taken back before an agent handled it: `{id, text}`.
pub const WITHDRAWN_EVENT: &str = "agent_request_withdrawn";

/// Every line of a request or reply event has this in its JSON (its `what`).
const REQUEST_NEEDLE: &[u8] = b"agent_request";

/// Longest request or reply text, in characters.
pub const MAX_TEXT: usize = 2000;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Request {
    pub id: u64,
    pub text: String,
    /// The track it is about, if the human picked one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track: Option<Id>,
    /// The name of the song it was written in; [`Request::seen_in`] leaves it out for the song open.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub song: String,
    /// Who posted it ("human", or an agent's name).
    pub by: String,
    pub at_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handled: Option<Handled>,
}

impl Request {
    /// As it reads while `song` is open: it names its song only when that is another one.
    pub fn seen_in(mut self, song: &str) -> Self {
        if self.song == song {
            self.song.clear();
        }
        self
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Handled {
    pub reply: String,
    pub by: String,
    pub at_ms: u64,
}

/// Every request in the log but those taken back, oldest first, with its reply if handled.
pub fn requests(entries: &[Entry]) -> Vec<Request> {
    let mut out: Vec<Request> = Vec::new();
    for e in entries {
        let Action::Event { what, detail } = &e.action else {
            continue;
        };
        let Some(id) = detail.get("id").and_then(|v| v.as_u64()) else {
            continue;
        };
        let text = |k: &str| detail.get(k).and_then(|v| v.as_str()).unwrap_or("");
        if what == REQUEST_EVENT {
            out.push(Request {
                id,
                text: text("text").into(),
                track: detail.get("track").and_then(|v| v.as_u64()),
                song: e.project.clone(),
                by: e.actor.name.clone(),
                at_ms: e.at_ms,
                handled: None,
            });
        } else if what == WITHDRAWN_EVENT {
            if let Some(i) = out.iter().rposition(|r| r.id == id) {
                out.remove(i);
            }
        } else if what == HANDLED_EVENT {
            if let Some(r) = out.iter_mut().rev().find(|r| r.id == id) {
                let by = match text("by") {
                    "" => e.actor.name.clone(),
                    b => b.into(),
                };
                r.handled = Some(Handled {
                    reply: text("reply").into(),
                    by,
                    at_ms: e.at_ms,
                });
            }
        }
    }
    out
}

/// The inbox of the log at `log`, oldest first.
pub fn read(log: &Path) -> Vec<Request> {
    // Polled every few seconds: parse only what the log gained since the last call, and only
    // the request and reply events (`requests` reads no other).
    crate::cache::with_rotated(log, REQUEST_NEEDLE, requests)
}

fn clean(text: &str, what: &str) -> Result<String, String> {
    let t = text.trim();
    if t.is_empty() || t.chars().count() > MAX_TEXT {
        return Err(format!("{what}: 1 to {MAX_TEXT} characters"));
    }
    Ok(t.to_string())
}

fn writable(log: &Path) -> Result<(), String> {
    if privacy::is_paused(log) {
        return Err(
            "logging is paused, so the inbox cannot record this; resume logging first".into(),
        );
    }
    Ok(())
}

/// Posts a request to agents, logged in `session` (whose log is at `log`).
pub fn post(
    session: &mut Session,
    log: &Path,
    actor: &Actor,
    source: Source,
    text: &str,
    track: Option<Id>,
) -> Result<Request, String> {
    let text = clean(text, "text")?;
    if let Some(t) = track.filter(|&t| session.project().track(t).is_none()) {
        return Err(format!("no track {t}"));
    }
    writable(log)?;
    let id = read(log).iter().map(|r| r.id).max().unwrap_or(0) + 1;
    let mut detail = json!({ "id": id, "text": text });
    if let Some(t) = track {
        detail["track"] = json!(t);
    }
    session.note_event(actor, source, REQUEST_EVENT, detail);
    read(log)
        .into_iter()
        .rev()
        .find(|r| r.id == id)
        .ok_or_else(|| "the request was not logged".into())
}

/// Takes request `id` back, if no agent has handled it: it leaves the inbox.
pub fn withdraw(
    session: &mut Session,
    log: &Path,
    actor: &Actor,
    source: Source,
    id: u64,
) -> Result<Request, String> {
    writable(log)?;
    let r = read(log)
        .into_iter()
        .rev()
        .find(|r| r.id == id)
        .ok_or_else(|| format!("no request {id} in the inbox"))?;
    if let Some(h) = &r.handled {
        return Err(format!("request {id} was already handled by {}", h.by));
    }
    let detail = json!({ "id": id, "text": r.text });
    session.note_event(actor, source, WITHDRAWN_EVENT, detail);
    Ok(r)
}

/// Marks request `id` handled with a short reply by `actor`.
pub fn mark_handled(
    session: &mut Session,
    log: &Path,
    actor: &Actor,
    source: Source,
    id: u64,
    reply: &str,
) -> Result<Request, String> {
    let reply = clean(reply, "reply")?;
    writable(log)?;
    let mut r = read(log)
        .into_iter()
        .rev()
        .find(|r| r.id == id)
        .ok_or_else(|| format!("no request {id} in the inbox"))?;
    if let Some(h) = &r.handled {
        return Err(format!("request {id} was already handled by {}", h.by));
    }
    let detail = json!({ "id": id, "reply": reply, "by": actor.name });
    session.note_event(actor, source, HANDLED_EVENT, detail);
    r.handled = read(log)
        .into_iter()
        .rev()
        .find(|x| x.id == id)
        .and_then(|x| x.handled);
    Ok(r)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ActionLog;
    use studio_core::Project;

    #[test]
    fn post_handle_and_read_back() {
        let dir = std::env::temp_dir().join(format!("studio-log-inbox-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("actions.jsonl");
        let log = ActionLog::open(&path).unwrap();
        let mut s = Session::new(Project::default()).with_sink(Box::new(log));
        let me = Actor::human();
        let a = post(&mut s, &path, &me, Source::Ui, " darker bass ", None).unwrap();
        let b = post(&mut s, &path, &me, Source::Ui, "breakdown at bar 33", None).unwrap();
        assert_eq!((a.id, b.id, a.text.as_str()), (1, 2, "darker bass"));
        assert!(post(&mut s, &path, &me, Source::Ui, "  ", None).is_err());
        assert!(post(&mut s, &path, &me, Source::Ui, "x", Some(99)).is_err());

        let agent = Actor::agent("claude");
        let done = mark_handled(&mut s, &path, &agent, Source::Mcp, 1, "cutoff down").unwrap();
        assert_eq!(done.handled.as_ref().unwrap().by, "claude");
        assert!(mark_handled(&mut s, &path, &agent, Source::Mcp, 1, "again").is_err());
        assert!(mark_handled(&mut s, &path, &agent, Source::Mcp, 7, "nope").is_err());

        let all = read(&path);
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].handled.as_ref().unwrap().reply, "cutoff down");
        assert!(all[1].handled.is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_request_can_be_taken_back_until_it_is_handled() {
        let dir = std::env::temp_dir().join(format!("nervess-withdraw-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("actions.jsonl");
        let log = ActionLog::open(&path).unwrap();
        let mut s = Session::new(Project::default()).with_sink(Box::new(log));
        let me = Actor::human();
        for text in ["darker", "a shaker"] {
            post(&mut s, &path, &me, Source::Ui, text, None).unwrap();
        }
        withdraw(&mut s, &path, &me, Source::Ui, 1).unwrap();
        assert_eq!(read(&path).iter().map(|r| r.id).collect::<Vec<_>>(), [2]);
        assert!(withdraw(&mut s, &path, &me, Source::Ui, 1).is_err());
        mark_handled(&mut s, &path, &Actor::agent("a"), Source::Mcp, 2, "done").unwrap();
        assert!(withdraw(&mut s, &path, &me, Source::Ui, 2).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
