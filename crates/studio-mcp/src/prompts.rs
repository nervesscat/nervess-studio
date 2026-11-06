//! MCP prompts: ready-made instructions for whole jobs ("make a track"), listed by
//! `prompts/list` and filled in by `prompts/get`. Add one by listing it in [`all`].

use serde_json::Value;

pub struct PromptArg {
    pub name: &'static str,
    pub description: &'static str,
    pub required: bool,
}

pub struct Prompt {
    pub name: &'static str,
    pub description: &'static str,
    pub arguments: &'static [PromptArg],
    /// The prompt text for these arguments (an object of strings).
    pub render: fn(&Value) -> Result<String, String>,
}

pub fn all() -> Vec<Prompt> {
    Vec::new()
}
