//! The instruments and effects available.

use crate::{Ctx, Tool};
use serde_json::{json, Value};

pub fn tools() -> Vec<Tool> {
    vec![Tool {
        name: "list_devices",
        description: "Every instrument and effect you can add, with its kind (for set_instrument / add_effect), category, description and parameters (id, range, default, unit).",
        input_schema: || json!({ "type": "object", "properties": { "role": { "type": "string", "enum": ["instrument", "effect"] } } }),
        call: list_devices,
    }]
}

fn list_devices(_: &mut Ctx, args: &Value) -> Result<Value, String> {
    let role = args.get("role").and_then(Value::as_str);
    let infos: Vec<_> = studio_engine::device_infos()
        .into_iter()
        .filter(|i| role.is_none_or(|r| serde_json::to_value(i.role).ok() == Some(json!(r))))
        .collect();
    serde_json::to_value(infos).map_err(|e| e.to_string())
}
