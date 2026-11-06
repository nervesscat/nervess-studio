//! Rendering, so agents can check what they made without ears.

use crate::{Ctx, Tool};
use serde_json::{json, Value};
use studio_core::Source;

pub fn tools() -> Vec<Tool> {
    vec![Tool {
        name: "render_and_analyze",
        description: "Render the project (or a range) offline and measure it: peak and RMS in dB, clipped samples, stereo correlation, and the RMS envelope per 100 ms. Optionally writes a WAV and returns its path.",
        input_schema: || json!({
            "type": "object",
            "properties": {
                "from_beats": { "type": "number", "description": "Where to start, default 0" },
                "seconds": { "type": "number", "description": "How long; default to the end plus a 2 s tail" },
                "write_wav": { "type": "boolean" }
            }
        }),
        call: render_and_analyze,
    }]
}

fn render_and_analyze(ctx: &mut Ctx, args: &Value) -> Result<Value, String> {
    let from = args
        .get("from_beats")
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    let seconds = args
        .get("seconds")
        .and_then(Value::as_f64)
        .map(|s| s.clamp(0.1, 600.0));
    let audio = studio_engine::render(ctx.session.project(), 48_000, from, seconds);
    let analysis = studio_engine::analysis::analyze(&audio);
    let mut out = serde_json::to_value(&analysis).map_err(|e| e.to_string())?;
    if args
        .get("write_wav")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        let dir = ctx.data_dir.join("renders");
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let path = dir.join(format!("render-r{}.wav", ctx.session.revision()));
        studio_engine::wav::write(&path, &audio).map_err(|e| e.to_string())?;
        out["wav"] = json!(path);
    }
    let actor = ctx.actor.clone();
    ctx.session.note_event(
        &actor,
        Source::Mcp,
        "render",
        json!({ "from_beats": from, "seconds": analysis.seconds }),
    );
    Ok(out)
}
