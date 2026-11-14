//! The live path's performance profile: how much CPU the studio spends on what the human hears
//! while playing (draft, balanced, quality, precise). Renders and exports always use precise, so
//! changing it never changes a bounce.

use crate::{Ctx, Tool};
use serde_json::{json, Value};

pub fn tools() -> Vec<Tool> {
    vec![Tool {
        name: "performance_profile",
        description: "Read or set the studio's live performance profile, the per-user setting the status bar's selector shows (`{}` reads it). `draft` lets returns and the master sleep while silent (lighter on a slow laptop; its effect tails can differ after a wake-up); `balanced` is the default; `quality` and `precise` are the reference. Renders, bounces and exports always use precise whatever the live profile is. A change is logged as a profile event. Answers the profile, its knob values (`knobs`), the names it can be, and `before`.",
        input_schema: || json!({ "type": "object", "properties": {
            "set": { "enum": ["draft", "balanced", "quality", "precise"], "description": "The profile to switch to; absent reads it" },
        } }),
        call: performance_profile,
    }]
}

fn performance_profile(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let set = a.get("set").and_then(Value::as_str);
    let host = ctx
        .host
        .as_mut()
        .ok_or("no live engine here: this MCP server is not running inside the studio")?;
    let status = host.performance(set)?;
    if set.is_some() {
        let (before, after) = (status["before"].as_str(), status["profile"].as_str());
        if before != after {
            ctx.session.note_event(
                &ctx.actor,
                ctx.source,
                "profile",
                json!({ "from": before, "to": after }),
            );
        }
    }
    Ok(status)
}
