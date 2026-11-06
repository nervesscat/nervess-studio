//! The project's file: its status, save, open, new and the recent projects. The host keeps the
//! file ([`crate::ProjectFiles`]); these tools only reach it.

use crate::{Ctx, ProjectFiles, Tool};
use serde_json::{json, Value};
use studio_core::{Actor, Session};

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "project_file",
            description: "The project's file status: {path (null for a project never saved), name, dirty (unsaved changes), revision}.",
            input_schema: || json!({ "type": "object", "properties": {} }),
            call: project_file,
        },
        Tool {
            name: "save_project",
            description: "Saves the project. With path: save as, to that file, which becomes the project's file. Without: saves to the current file (an error if the project was never saved). A relative path goes inside the data dir's projects folder (an absolute one is used as given) and the .nervess extension is added when the path has none. Saving is not an edit: it is logged as an event. Answers the file status.",
            input_schema: || json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "Save as this file, e.g. \"night drive\" → <data>/projects/night drive.nervess" }
                }
            }),
            call: save_project,
        },
        Tool {
            name: "open_project",
            description: "Opens a project file, replacing the open project (unsaved changes are autosaved first, so nothing is lost). A relative path goes inside the data dir's projects folder (an absolute one is used as given) and the .nervess extension is added when the path has none; list_recent_projects lists files to open. Answers the file status.",
            input_schema: || json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "The project file" }
                },
                "required": ["path"]
            }),
            call: open_project,
        },
        Tool {
            name: "new_project",
            description: "Starts a new, empty project with no file yet (save it with save_project and a path), replacing the open one (unsaved changes are autosaved first). Answers the file status.",
            input_schema: || json!({
                "type": "object",
                "properties": {
                    "name": { "type": "string", "description": "The new project's name" }
                }
            }),
            call: new_project,
        },
        Tool {
            name: "list_recent_projects",
            description: "Project files recently opened or saved, most recent first: [{path, name, at (unix seconds)}].",
            input_schema: || json!({ "type": "object", "properties": {} }),
            call: list_recent_projects,
        },
    ]
}

const NO_FILES: &str = "this host does not manage project files";

/// The session, the caller and the host's files, borrowed apart.
fn parts<'c>(
    ctx: &'c mut Ctx,
) -> Result<(&'c mut Session, &'c Actor, &'c mut dyn ProjectFiles), String> {
    let Ctx {
        session,
        actor,
        files,
        ..
    } = ctx;
    let files = files.as_deref_mut().ok_or(NO_FILES)?;
    Ok((session, actor, files))
}

/// An optional string argument: `None` when absent or null, an error when empty or not a string.
fn opt_str(args: &Value, key: &str) -> Result<Option<String>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if s.trim().is_empty() => Err(format!("{key} is empty")),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(_) => Err(format!("{key} must be a string")),
    }
}

fn project_file(ctx: &mut Ctx, _: &Value) -> Result<Value, String> {
    let (session, _, files) = parts(ctx)?;
    Ok(files.status(session))
}

fn save_project(ctx: &mut Ctx, args: &Value) -> Result<Value, String> {
    let path = opt_str(args, "path")?;
    let (session, actor, files) = parts(ctx)?;
    files.save(session, actor, path.as_deref())
}

fn open_project(ctx: &mut Ctx, args: &Value) -> Result<Value, String> {
    let path = opt_str(args, "path")?.ok_or("open_project needs a path")?;
    let (session, actor, files) = parts(ctx)?;
    files.open(session, actor, &path)
}

fn new_project(ctx: &mut Ctx, args: &Value) -> Result<Value, String> {
    let name = opt_str(args, "name")?;
    let (session, actor, files) = parts(ctx)?;
    files.new_project(session, actor, name.as_deref())
}

fn list_recent_projects(ctx: &mut Ctx, _: &Value) -> Result<Value, String> {
    let (_, _, files) = parts(ctx)?;
    Ok(files.recent())
}

#[cfg(test)]
mod tests {
    use crate::testing::Studio;
    use serde_json::json;

    #[test]
    fn without_a_host_file_the_tools_say_so() {
        let mut s = Studio::new();
        for tool in ["project_file", "save_project", "new_project"] {
            let e = s.call(tool, json!({})).unwrap_err();
            assert!(e.contains("does not manage project files"), "{tool}: {e}");
        }
        assert!(s.call("open_project", json!({})).is_err());
        assert!(s.call("save_project", json!({ "path": " " })).is_err());
    }
}
