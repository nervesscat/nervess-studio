//! MCP resources: read-only views an agent can pull into its context (`resources/list`,
//! `resources/read`). Add one by listing it in [`all`].

use crate::Ctx;
use serde_json::json;

pub struct Resource {
    pub uri: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub mime_type: &'static str,
    pub read: fn(&mut Ctx) -> Result<String, String>,
}

pub fn all() -> Vec<Resource> {
    vec![
        Resource {
            uri: "studio://project",
            name: "project",
            description: "The whole project as JSON (same as get_project).",
            mime_type: "application/json",
            read: |ctx| {
                let mut v =
                    serde_json::to_value(ctx.session.project()).map_err(|e| e.to_string())?;
                v["revision"] = json!(ctx.session.revision());
                serde_json::to_string_pretty(&v).map_err(|e| e.to_string())
            },
        },
        Resource {
            uri: "studio://devices",
            name: "devices",
            description:
                "Every instrument and effect with its parameters, as JSON (same as list_devices).",
            mime_type: "application/json",
            read: |_| {
                serde_json::to_string_pretty(&studio_engine::device_infos())
                    .map_err(|e| e.to_string())
            },
        },
    ]
}
