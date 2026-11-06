//! MCP tools, one module per area. Add a module, then list its tools in [`all`].

pub mod devices;
pub mod log;
pub mod project;
pub mod render;

use crate::Tool;

pub fn all() -> Vec<Tool> {
    let mut v = Vec::new();
    v.extend(project::tools());
    v.extend(devices::tools());
    v.extend(render::tools());
    v.extend(log::tools());
    v
}
