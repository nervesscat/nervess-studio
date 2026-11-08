//! `nervess run`: a JSON list of commands against a project file, as one undo step.
//!
//! The input is a JSON array of [`Command`]s, `{"commands": [...]}`, a single command, or one
//! command per line. A string `"$N"` anywhere in a command is the first id command `N` (0-based)
//! created, and `"$N.M"` its `M`th: so a script can add a track and then put a clip on it. The
//! references are resolved on a scratch copy; the resolved commands then run through
//! `Session::execute_batch`, so they are atomic and logged like any edit.

use anyhow::{anyhow, bail, Context, Result};
use serde_json::Value;
use studio_core::{apply, Actor, Command, Id, Project, Session, Source};

/// Parses the commands text into JSON values (one per command).
pub fn parse(text: &str) -> Result<Vec<Value>> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }
    match serde_json::from_str::<Value>(trimmed) {
        Ok(Value::Array(a)) => Ok(a),
        Ok(Value::Object(mut o)) if o.contains_key("commands") => {
            match o.remove("commands").unwrap() {
                Value::Array(a) => Ok(a),
                _ => bail!("\"commands\" must be an array"),
            }
        }
        Ok(v @ Value::Object(_)) => Ok(vec![v]),
        Ok(_) => bail!("expected an array of commands"),
        // JSON lines.
        Err(whole) => trimmed
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with("//"))
            .enumerate()
            .map(|(i, l)| {
                serde_json::from_str(l).map_err(|e| {
                    if i == 0 {
                        anyhow!("not JSON: {whole}")
                    } else {
                        anyhow!("line {}: {e}", i + 1)
                    }
                })
            })
            .collect(),
    }
}

/// Resolves `"$N"` / `"$N.M"` references and checks every command applies, on a copy of
/// `project`. Returns the typed commands and what each created.
pub fn resolve(project: &Project, raw: Vec<Value>) -> Result<(Vec<Command>, Vec<Vec<Id>>)> {
    let mut scratch = project.clone();
    let mut created: Vec<Vec<Id>> = Vec::new();
    let mut commands = Vec::new();
    for (i, mut v) in raw.into_iter().enumerate() {
        substitute(&mut v, &created).with_context(|| format!("command {i}"))?;
        let c: Command = serde_json::from_value(v).with_context(|| format!("command {i}"))?;
        let out = apply(&mut scratch, &c).map_err(|e| anyhow!("command {i}: {e}"))?;
        created.push(out.created);
        commands.push(c);
    }
    Ok((commands, created))
}

fn substitute(v: &mut Value, created: &[Vec<Id>]) -> Result<()> {
    match v {
        Value::String(s) => {
            if let Some(r) = s.strip_prefix('$') {
                let (n, m) = r.split_once('.').unwrap_or((r, "0"));
                if let (Ok(n), Ok(m)) = (n.parse::<usize>(), m.parse::<usize>()) {
                    let id = created
                        .get(n)
                        .ok_or_else(|| anyhow!("${n} refers to a later command"))?
                        .get(m)
                        .ok_or_else(|| anyhow!("command {n} created no id #{m}"))?;
                    *v = Value::from(*id);
                }
            }
        }
        Value::Array(a) => a.iter_mut().try_for_each(|x| substitute(x, created))?,
        Value::Object(o) => o.values_mut().try_for_each(|x| substitute(x, created))?,
        _ => {}
    }
    Ok(())
}

/// Runs the commands on the session as one undo step.
pub fn execute(session: &mut Session, actor: &Actor, commands: Vec<Command>) -> Result<()> {
    if commands.is_empty() {
        return Ok(());
    }
    session
        .execute_batch(actor, Source::Script, commands)
        .map(|_| ())
        .map_err(|e| anyhow!("{e}"))
}

/// What one command did in a `--keep-going` run.
#[derive(Debug, serde::Serialize)]
pub struct Each {
    pub index: usize,
    pub ok: bool,
    pub created: Vec<Id>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Runs each command as its own undo step, going on past failures. A `"$N"` reference to a
/// command that failed fails too.
pub fn execute_each(session: &mut Session, actor: &Actor, raw: Vec<Value>) -> Vec<Each> {
    let mut created: Vec<Vec<Id>> = Vec::new();
    let mut out = Vec::new();
    for (i, mut v) in raw.into_iter().enumerate() {
        let result = substitute(&mut v, &created)
            .and_then(|_| serde_json::from_value::<Command>(v).map_err(|e| anyhow!("{e}")))
            .and_then(|c| {
                session
                    .execute(actor, Source::Script, c)
                    .map_err(|e| anyhow!("{e}"))
            });
        match result {
            Ok(o) => {
                created.push(o.created.clone());
                out.push(Each {
                    index: i,
                    ok: true,
                    created: o.created,
                    error: None,
                });
            }
            Err(e) => {
                created.push(Vec::new());
                out.push(Each {
                    index: i,
                    ok: false,
                    created: Vec::new(),
                    error: Some(e.to_string()),
                });
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn references_resolve_to_created_ids() {
        let raw = vec![
            json!({"type": "add_track", "name": "Bass", "kind": "instrument", "color": null, "index": null}),
            json!({"type": "rename_track", "track": "$0", "name": "Sub"}),
        ];
        let (cmds, created) = resolve(&Project::default(), raw).unwrap();
        assert_eq!(cmds.len(), 2);
        let id = created[0][0];
        let mut s = Session::new(Project::default());
        execute(&mut s, &Actor::agent("cli"), cmds).unwrap();
        assert_eq!(s.project().tracks[0].id, id);
        assert_eq!(s.project().tracks[0].name, "Sub");
        assert!(s.can_undo());
        s.undo(&Actor::human(), Source::Script);
        assert!(s.project().tracks.is_empty(), "one undo step");
    }

    #[test]
    fn forward_references_and_bad_commands_fail_whole() {
        let raw = vec![json!({"type": "rename_track", "track": "$1", "name": "x"})];
        assert!(resolve(&Project::default(), raw).is_err());
        let raw = vec![json!({"type": "rename_track", "track": 99, "name": "x"})];
        let e = resolve(&Project::default(), raw).unwrap_err().to_string();
        assert!(e.contains("command 0"), "{e}");
    }

    #[test]
    fn keep_going_runs_past_failures_one_step_each() {
        let raw = vec![
            json!({"type": "add_track", "name": "A", "kind": "instrument"}),
            json!({"type": "rename_track", "track": 999, "name": "x"}),
            json!({"type": "rename_track", "track": "$1", "name": "y"}),
            json!({"type": "rename_track", "track": "$0", "name": "B"}),
        ];
        let mut s = Session::new(Project::default());
        let r = execute_each(&mut s, &Actor::human(), raw);
        let ok: Vec<bool> = r.iter().map(|e| e.ok).collect();
        assert_eq!(ok, [true, false, false, true]);
        assert_eq!(s.project().tracks[0].name, "B");
        s.undo(&Actor::human(), Source::Script);
        assert_eq!(
            s.project().tracks[0].name,
            "A",
            "each command is its own step"
        );
    }

    #[test]
    fn accepts_arrays_objects_and_lines() {
        assert_eq!(parse("[{\"a\":1},{\"b\":2}]").unwrap().len(), 2);
        assert_eq!(parse("{\"commands\":[{\"a\":1}]}").unwrap().len(), 1);
        assert_eq!(parse("{\"type\":\"x\"}").unwrap().len(), 1);
        assert_eq!(parse("{\"a\":1}\n{\"b\":2}\n").unwrap().len(), 2);
        assert!(parse("nope").is_err());
    }
}
