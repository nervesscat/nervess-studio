//! The agent inbox: requests the human posted from the UI ("make the bass darker", "add a
//! breakdown at bar 33"), and marking them handled with a short reply the UI shows.

use crate::{Ctx, Tool};
use serde_json::{json, Value};
use studio_core::Source;
use studio_log::inbox;

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "inbox",
            description: "Requests the human posted to agents from the UI, oldest first: {id, text, track?, song?, by, at_ms, handled?}. Open ones only by default. `song` is there only when the request was written in a song of another name than the one open: its track and bars are that song's, so do not do it here unless this is that song renamed. Check it at the start of a session and after finishing a task; do what an open request asks, then mark it with inbox_done.",
            input_schema: || {
                json!({
                    "type": "object",
                    "properties": {
                        "include_handled": { "type": "boolean", "description": "Also list handled requests, with their replies" }
                    }
                })
            },
            call: list,
        },
        Tool {
            name: "inbox_done",
            description: "Mark an inbox request handled, with a short reply the human sees next to it (what you did, or why you could not).",
            input_schema: || {
                json!({
                    "type": "object",
                    "properties": {
                        "id": { "type": "integer", "description": "The request's id, from inbox" },
                        "reply": { "type": "string", "description": "One or two sentences: what you did" }
                    },
                    "required": ["id", "reply"]
                })
            },
            call: done,
        },
    ]
}

fn list(ctx: &mut Ctx, args: &Value) -> Result<Value, String> {
    let all = args.get("include_handled").and_then(Value::as_bool) == Some(true);
    let song = ctx.session.project().name.clone();
    let requests: Vec<_> = inbox::read(&super::taste::log_path(ctx))
        .into_iter()
        .map(|r| r.seen_in(&song))
        .filter(|r| all || r.handled.is_none())
        .collect();
    serde_json::to_value(requests).map_err(|e| e.to_string())
}

fn done(ctx: &mut Ctx, args: &Value) -> Result<Value, String> {
    let id = args
        .get("id")
        .and_then(Value::as_u64)
        .ok_or("id: the request's id, from inbox")?;
    let reply = args
        .get("reply")
        .and_then(Value::as_str)
        .ok_or("reply: what you did")?;
    let path = super::taste::log_path(ctx);
    let actor = ctx.actor.clone();
    let r = inbox::mark_handled(ctx.session, &path, &actor, Source::Mcp, id, reply)?;
    let r = r.seen_in(&ctx.session.project().name);
    serde_json::to_value(r).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use crate::testing::Studio;
    use serde_json::json;
    use studio_core::{Actor, Project, Session, Source};

    #[test]
    fn lists_open_requests_and_marks_them_done() {
        let mut s = Studio::new();
        let path = s.data_dir.join("actions.jsonl");
        let log = studio_log::ActionLog::open(&path).unwrap();
        s.session = Session::new(Project::default()).with_sink(Box::new(log));
        for text in ["make the bass darker", "add a breakdown at bar 33"] {
            let human = Actor::human();
            studio_log::inbox::post(&mut s.session, &path, &human, Source::Ui, text, None).unwrap();
        }
        let open = s.ok("inbox", json!({}));
        assert_eq!(open.as_array().unwrap().len(), 2);
        assert_eq!(open[0]["text"], "make the bass darker");
        assert!(open[0].get("song").is_none(), "written in this song");

        let r = s.ok(
            "inbox_done",
            json!({ "id": 1, "reply": "Lowered the cutoff." }),
        );
        assert_eq!(r["handled"]["by"], "test");
        assert!(s
            .call("inbox_done", json!({ "id": 1, "reply": "again" }))
            .is_err());
        assert!(s
            .call("inbox_done", json!({ "id": 9, "reply": "x" }))
            .is_err());
        assert!(s
            .call("inbox_done", json!({ "id": 2, "reply": " " }))
            .is_err());

        let open = s.ok("inbox", json!({}));
        assert_eq!(open.as_array().unwrap().len(), 1);
        assert_eq!(open[0]["id"], 2);
        let all = s.ok("inbox", json!({ "include_handled": true }));
        assert_eq!(all[0]["handled"]["reply"], "Lowered the cutoff.");

        // The same log while another song is open: each says where it was written.
        let other = Project {
            name: "Other".into(),
            ..Default::default()
        };
        s.session = Session::new(other);
        let open = s.ok("inbox", json!({}));
        assert_eq!(open[0]["song"], Project::default().name);
        let _ = std::fs::remove_dir_all(&s.data_dir);
    }
}
