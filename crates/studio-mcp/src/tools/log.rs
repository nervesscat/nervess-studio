//! Reading the action log: what the human (and other agents) did.

use crate::{Ctx, Tool};
use serde_json::{json, Value};

pub fn tools() -> Vec<Tool> {
    vec![Tool {
        name: "read_actions",
        description: "Recent entries of the action log (newest last): every command, undo, redo and event, with who did it (human or agent) and from where. Use it to learn the human's taste: what they keep, change back, tweak and replay.",
        input_schema: || json!({
            "type": "object",
            "properties": {
                "limit": { "type": "integer", "description": "How many, default 100" },
                "actor": { "type": "string", "enum": ["human", "agent"], "description": "Only this kind of actor" }
            }
        }),
        call: read_actions,
    }]
}

fn read_actions(ctx: &mut Ctx, args: &Value) -> Result<Value, String> {
    let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(100) as usize;
    let kind = args.get("actor").and_then(Value::as_str);
    let path = ctx.data_dir.join("actions.jsonl");
    let entries = studio_log::read_all(&path).unwrap_or_default();
    let filtered: Vec<_> = entries
        .into_iter()
        .filter(|e| kind.is_none_or(|k| serde_json::to_value(e.actor.kind).ok() == Some(json!(k))))
        .collect();
    let start = filtered.len().saturating_sub(limit);
    serde_json::to_value(&filtered[start..]).map_err(|e| e.to_string())
}
