//! `nervess call` and `nervess tools`: the studio's MCP tools without a server. A tool runs
//! against a project file in a session of its own (so its edits are commands, logged and
//! undoable as everywhere), and the project is saved when the tool changed it.

use anyhow::{anyhow, bail, Result};
use serde_json::{json, Value};
use std::fmt::Write;
use std::path::{Path, PathBuf};
use studio_core::Session;
use studio_mcp::{Ctx, Host, TransportAction, TransportStatus};

/// The host a CLI call runs in: it knows the project file, and has no transport or audio.
pub struct CliHost {
    pub file: Option<PathBuf>,
}

impl Host for CliHost {
    fn transport(
        &mut self,
        _project: &studio_core::Project,
        _action: TransportAction,
    ) -> Result<TransportStatus, String> {
        Err("no transport from the command line: render the project instead".into())
    }

    fn project_file(&self) -> Option<PathBuf> {
        self.file.clone()
    }

    fn set_project_file(&mut self, path: Option<PathBuf>, _revision: u64) {
        self.file = path;
    }
}

/// One tool call: `{"tool": "...", "arguments": {...}}` (`name` and `args` also accepted).
pub struct Call {
    pub tool: String,
    pub arguments: Value,
}

pub fn parse_batch(text: &str) -> Result<Vec<Call>> {
    let v: Value = serde_json::from_str(text)?;
    let items = match v {
        Value::Array(a) => a,
        o @ Value::Object(_) => vec![o],
        _ => bail!("expected an array of {{\"tool\": ..., \"arguments\": ...}}"),
    };
    items
        .into_iter()
        .enumerate()
        .map(|(i, c)| {
            let tool = c
                .get("tool")
                .or_else(|| c.get("name"))
                .and_then(Value::as_str)
                .ok_or_else(|| anyhow!("call {i}: no \"tool\""))?
                .to_string();
            let arguments = c
                .get("arguments")
                .or_else(|| c.get("args"))
                .cloned()
                .unwrap_or_else(|| json!({}));
            Ok(Call { tool, arguments })
        })
        .collect()
}

/// Runs the calls in order; stops at the first error. Returns each tool's result.
pub fn run(
    session: &mut Session,
    actor: studio_core::Actor,
    data_dir: &Path,
    host: &mut CliHost,
    calls: &[Call],
) -> Result<Vec<Value>> {
    let tools = studio_mcp::tools::all();
    let mut out = Vec::new();
    for (i, c) in calls.iter().enumerate() {
        let tool = tools.iter().find(|t| t.name == c.tool).ok_or_else(|| {
            anyhow!(
                "no tool {:?} (see `nervess tools`){}",
                c.tool,
                suggestion(&tools, &c.tool)
            )
        })?;
        let mut ctx = Ctx::new(session, actor.clone(), data_dir.to_path_buf());
        ctx.host = Some(host);
        let result = (tool.call)(&mut ctx, &c.arguments).map_err(|e| {
            anyhow!(
                "{}{}: {e}",
                c.tool,
                if calls.len() > 1 {
                    format!(" (call {i})")
                } else {
                    String::new()
                }
            )
        })?;
        out.push(result);
    }
    Ok(out)
}

fn suggestion(tools: &[studio_mcp::Tool], name: &str) -> String {
    let n = name.to_ascii_lowercase();
    let close: Vec<_> = tools
        .iter()
        .filter(|t| t.name.contains(&n) || n.contains(t.name))
        .map(|t| t.name)
        .take(5)
        .collect();
    if close.is_empty() {
        String::new()
    } else {
        format!("; did you mean {}?", close.join(", "))
    }
}

pub fn tools_json(query: Option<&str>) -> Value {
    Value::Array(
        selected(query)
            .iter()
            .map(|t| json!({ "name": t.name, "description": t.description, "input_schema": (t.input_schema)() }))
            .collect(),
    )
}

pub fn tools_markdown(query: Option<&str>) -> String {
    let mut s = String::new();
    for t in selected(query) {
        let _ = writeln!(s, "## `{}`\n\n{}\n", t.name, t.description.trim());
        let schema = (t.input_schema)();
        if let Some(props) = schema.get("properties").and_then(Value::as_object) {
            let required: Vec<&str> = schema
                .get("required")
                .and_then(Value::as_array)
                .map(|r| r.iter().filter_map(Value::as_str).collect())
                .unwrap_or_default();
            if !props.is_empty() {
                let _ = writeln!(s, "| Argument | Type | Description |\n|---|---|---|");
                for (k, v) in props {
                    let ty = v.get("type").map_or("any".to_string(), |t| match t {
                        Value::String(s) => s.clone(),
                        other => other.to_string(),
                    });
                    let desc = v
                        .get("description")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .replace('|', "\\|")
                        .replace('\n', " ");
                    let req = if required.contains(&k.as_str()) {
                        " (required)"
                    } else {
                        ""
                    };
                    let _ = writeln!(s, "| `{k}`{req} | {ty} | {desc} |");
                }
                s.push('\n');
            }
        }
    }
    s
}

fn selected(query: Option<&str>) -> Vec<studio_mcp::Tool> {
    let q = query.map(str::to_ascii_lowercase);
    studio_mcp::tools::all()
        .into_iter()
        .filter(|t| {
            q.as_ref().is_none_or(|q| {
                t.name.contains(q.as_str())
                    || t.description.to_ascii_lowercase().contains(q.as_str())
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use studio_core::{Actor, Project};

    #[test]
    fn a_tool_edits_the_session_through_commands() {
        let mut s = Session::new(Project::default());
        let mut host = CliHost { file: None };
        let dir = tempfile::tempdir().unwrap();
        let calls = parse_batch(r#"[{"tool": "create_track", "arguments": {"instrument": "synth.poly", "notes": "C4:1 E4:1"}}]"#).unwrap();
        run(&mut s, Actor::agent("cli"), dir.path(), &mut host, &calls).unwrap();
        assert_eq!(s.project().tracks.len(), 1);
        assert_eq!(s.project().clips.len(), 1);
        assert!(s.can_undo());
    }

    #[test]
    fn unknown_tools_are_refused_with_a_hint() {
        let mut s = Session::new(Project::default());
        let mut host = CliHost { file: None };
        let calls = parse_batch(r#"{"tool": "track"}"#).unwrap();
        let e = run(&mut s, Actor::human(), Path::new("."), &mut host, &calls)
            .unwrap_err()
            .to_string();
        assert!(e.contains("did you mean"), "{e}");
    }
}
