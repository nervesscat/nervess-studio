//! Live inputs: what the human has plugged in and is recording, so an agent can tell "play it
//! in on your keyboard" from "I will write it" and knows which tracks a performance would land on.

use crate::{Ctx, Tool};
use serde_json::{json, Value};

pub fn tools() -> Vec<Tool> {
    vec![Tool {
        name: "list_inputs",
        description: "The human's live inputs: MIDI inputs (and which are connected), audio inputs (channels, sample rate) and the one selected for recording, input monitoring, the record settings (overdub/replace, count-in, quantise, punch) and the record state (idle, count_in, recording). Also `armed_tracks`: the tracks a performance plays and records on. Read-only; only available when the MCP server runs inside the studio.",
        input_schema: || json!({ "type": "object", "properties": {} }),
        call: list_inputs,
    }]
}

fn list_inputs(ctx: &mut Ctx, _: &Value) -> Result<Value, String> {
    let mut v = ctx
        .host
        .as_deref()
        .and_then(|h| h.live_inputs())
        .ok_or("live inputs are only available inside the studio")?;
    let armed: Vec<Value> = ctx
        .session
        .project()
        .tracks
        .iter()
        .filter(|t| t.armed)
        .map(|t| {
            json!({
                "id": t.id,
                "name": t.name,
                "kind": t.kind,
            })
        })
        .collect();
    if let Some(o) = v.as_object_mut() {
        o.remove("input_peak");
        o.insert("armed_tracks".into(), Value::Array(armed));
    }
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Host, TransportAction, TransportStatus};
    use studio_core::{Actor, Command, Project, Session, Source, TrackKind};

    struct Fake;
    impl Host for Fake {
        fn transport(
            &mut self,
            _: &Project,
            _: TransportAction,
        ) -> Result<TransportStatus, String> {
            Err("none".into())
        }
        fn live_inputs(&self) -> Option<Value> {
            Some(
                json!({ "midi_inputs": [{ "id": "Keys", "connected": true }], "input_peak": [0, 0], "state": "idle" }),
            )
        }
    }

    #[test]
    fn lists_inputs_and_armed_tracks() {
        let mut s = Session::new(Project::default());
        let me = Actor::human();
        let t = s
            .execute(
                &me,
                Source::Ui,
                Command::AddTrack {
                    name: "Keys".into(),
                    kind: TrackKind::Instrument,
                    color: None,
                    index: None,
                },
            )
            .unwrap()
            .created[0];
        s.execute(
            &me,
            Source::Ui,
            Command::SetTrackArmed {
                track: t,
                armed: true,
            },
        )
        .unwrap();
        let mut ctx = Ctx::new(&mut s, Actor::agent("test"), std::env::temp_dir());
        assert!(
            list_inputs(&mut ctx, &json!({})).is_err(),
            "no studio, no inputs"
        );
        let mut host = Fake;
        ctx.host = Some(&mut host);
        let v = list_inputs(&mut ctx, &json!({})).unwrap();
        assert_eq!(v["midi_inputs"][0]["id"], "Keys");
        assert_eq!(v["armed_tracks"][0]["id"], t);
        assert!(v.get("input_peak").is_none());
    }
}
