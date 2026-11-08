//! `nervess log`: read an action log from the shell: filtered entries, the sessions it holds,
//! and the taste profile agents learn from (`studio_log`'s query, sessions and taste).

use anyhow::Result;
use clap::Subcommand;
use serde_json::{json, Value};
use std::fmt::Write;
use std::path::PathBuf;
use studio_core::{Action, ActorKind};
use studio_log::brief;
use studio_log::corrections::Corrections;
use studio_log::query::{self, Filter};
use studio_log::Entry;

#[derive(Subcommand)]
pub enum LogCmd {
    /// Entries matching filters, newest last.
    Show {
        log: PathBuf,
        /// human or agent.
        #[arg(long)]
        actor: Option<String>,
        /// Only this agent (by name).
        #[arg(long)]
        agent: Option<String>,
        /// Command types, e.g. set_param (repeatable).
        #[arg(long = "type")]
        types: Vec<String>,
        /// Event kinds, e.g. play (repeatable).
        #[arg(long = "event")]
        events: Vec<String>,
        /// Actions: command, rejected, undo, redo, event (repeatable).
        #[arg(long = "action")]
        actions: Vec<String>,
        /// Unix milliseconds, inclusive.
        #[arg(long)]
        since: Option<u64>,
        #[arg(long)]
        until: Option<u64>,
        /// The newest this many.
        #[arg(long, default_value_t = 50)]
        limit: usize,
        #[arg(long)]
        rotated: bool,
        #[arg(long, value_enum, default_value = "md")]
        format: crate::OutFormat,
    },
    /// The sessions in the log: when, how long, who acted, what kinds of actions.
    Sessions {
        log: PathBuf,
        /// A pause this long starts a new session.
        #[arg(long, default_value_t = 30)]
        gap_minutes: u64,
        #[arg(long)]
        rotated: bool,
        #[arg(long, value_enum, default_value = "md")]
        format: crate::OutFormat,
    },
    /// The taste profile learnt from the log: devices, presets, notes, mix, what is kept (the
    /// human's corrections next to the log applied).
    Taste {
        log: PathBuf,
        #[arg(long)]
        rotated: bool,
        #[arg(long, value_enum, default_value = "md")]
        format: crate::OutFormat,
    },
    /// The taste as agents read it (get_taste): a line per fact with its evidence and confidence,
    /// the human's pins and forgets applied.
    Brief {
        log: PathBuf,
        /// Learn only from this project.
        #[arg(long)]
        project: Option<String>,
        /// Learn only from the projects tagged with this genre.
        #[arg(long)]
        genre: Option<String>,
        #[arg(long)]
        rotated: bool,
        #[arg(long, value_enum, default_value = "md")]
        format: crate::OutFormat,
    },
    /// Why one fact of the brief holds (a key such as tempo or device:fx.delay).
    Explain {
        log: PathBuf,
        key: String,
        #[arg(long)]
        project: Option<String>,
        #[arg(long)]
        genre: Option<String>,
        #[arg(long)]
        rotated: bool,
        #[arg(long, value_enum, default_value = "md")]
        format: crate::OutFormat,
    },
}

/// A device parameter's default, from the device's own description.
fn device_default(kind: &str, param: &str) -> Option<f64> {
    studio_engine::device_infos()
        .into_iter()
        .find(|i| i.kind == kind)?
        .params
        .iter()
        .find(|p| p.id == param)
        .map(|p| p.default as f64)
}

/// The profile of `entries` in the scope the human's corrections give for `project` / `genre`,
/// as learnt (forgets not yet applied), with the corrections.
fn learn(
    log: &std::path::Path,
    entries: &[Entry],
    project: Option<&str>,
    genre: Option<&str>,
) -> (studio_log::taste::TasteProfile, Corrections) {
    let mut c = Corrections::load(log);
    c.infer_genres(entries);
    let mut b = studio_log::taste::TasteBuilder::scoped(c.scope(project, genre));
    b.catch_up(entries);
    (b.profile(), c)
}

fn read(log: &std::path::Path, rotated: bool) -> Result<Vec<Entry>> {
    crate::replay::read(log, rotated)
}

pub fn run(cmd: LogCmd) -> Result<()> {
    match cmd {
        LogCmd::Show {
            log,
            actor,
            agent,
            types,
            events,
            actions,
            since,
            until,
            limit,
            rotated,
            format,
        } => {
            let entries = read(&log, rotated)?;
            let actor_kind = match actor.as_deref() {
                None => None,
                Some("human") => Some(ActorKind::Human),
                Some("agent") => Some(ActorKind::Agent),
                Some(o) => anyhow::bail!("--actor is human or agent, not {o:?}"),
            };
            let filter = Filter {
                actor_kind,
                actor_name: agent,
                command_types: types,
                event_whats: events,
                actions,
                since_ms: since,
                until_ms: until,
                limit: Some(limit),
                ..Default::default()
            };
            let found = query::query(&entries, &filter);
            match format {
                crate::OutFormat::Json => crate::print_json(&Value::Array(
                    found
                        .iter()
                        .map(|e| serde_json::to_value(e).unwrap_or_default())
                        .collect(),
                )),
                crate::OutFormat::Md => {
                    let mut s = String::new();
                    for e in found {
                        let _ = writeln!(s, "{}", line(e));
                    }
                    crate::out(&s);
                }
            }
        }
        LogCmd::Sessions {
            log,
            gap_minutes,
            rotated,
            format,
        } => {
            let entries = read(&log, rotated)?;
            let spans = query::sessions(&entries, gap_minutes * 60_000);
            match format {
                crate::OutFormat::Json => crate::print_json(&serde_json::to_value(&spans)?),
                crate::OutFormat::Md => {
                    let mut s = String::from(
                        "| # | Seq | Start (UTC) | Minutes | Entries | Human | Agent | Agents | Projects |\n|---|---|---|---|---|---|---|---|---|\n",
                    );
                    for sp in &spans {
                        let _ = writeln!(
                            s,
                            "| {} | {}-{} | {} | {:.0} | {} | {} | {} | {} | {} |",
                            sp.index,
                            sp.start_seq,
                            sp.end_seq,
                            utc(sp.start_ms),
                            (sp.end_ms - sp.start_ms) as f64 / 60_000.0,
                            sp.entries,
                            sp.by_actor.get("human").unwrap_or(&0),
                            sp.by_actor.get("agent").unwrap_or(&0),
                            sp.agents.join(", "),
                            sp.projects.join(", ")
                        );
                    }
                    crate::out(&s);
                }
            }
        }
        LogCmd::Taste {
            log,
            rotated,
            format,
        } => {
            let entries = read(&log, rotated)?;
            let (mut profile, c) = learn(&log, &entries, None, None);
            c.apply(&mut profile);
            match format {
                crate::OutFormat::Json => crate::print_json(&serde_json::to_value(&profile)?),
                crate::OutFormat::Md => crate::out(&studio_log::taste_md::to_markdown(&profile)),
            }
        }
        LogCmd::Brief {
            log,
            project,
            genre,
            rotated,
            format,
        } => {
            let entries = read(&log, rotated)?;
            let (p, c) = learn(&log, &entries, project.as_deref(), genre.as_deref());
            let b = brief::brief_with_devices(&p, &c, &device_default);
            match format {
                crate::OutFormat::Json => crate::print_json(&serde_json::to_value(&b)?),
                crate::OutFormat::Md => print!("{}", brief::to_text(&b)),
            }
        }
        LogCmd::Explain {
            log,
            key,
            project,
            genre,
            rotated,
            format,
        } => {
            let entries = read(&log, rotated)?;
            let (p, c) = learn(&log, &entries, project.as_deref(), genre.as_deref());
            let e = brief::explain_with_devices(&p, &c, key.trim(), &device_default);
            match format {
                crate::OutFormat::Json => crate::print_json(&serde_json::to_value(&e)?),
                crate::OutFormat::Md => {
                    let mut s = match &e.fact {
                        Some(f) => format!("{} = {}\n", e.key, f.text),
                        None if e.forgotten => format!("{}: forgotten\n", e.key),
                        None => format!("{}: nothing learnt\n", e.key),
                    };
                    if let Some(l) = &e.learnt {
                        let _ = writeln!(s, "- learnt: {}", l.text);
                    }
                    for b in &e.because {
                        let _ = writeln!(s, "- {b}");
                    }
                    print!("{s}");
                }
            }
        }
    }
    Ok(())
}

/// One entry as a line: `#12 2026-11-06 18:03:12 agent:claude command set_param {...}`.
fn line(e: &Entry) -> String {
    let who = match e.actor.kind {
        ActorKind::Human => "human".to_string(),
        ActorKind::Agent => format!("agent:{}", e.actor.name),
    };
    let what = match &e.action {
        Action::Command { command, .. } => {
            format!("{} {}", query::command_type(command), brief(command))
        }
        Action::Rejected { command, error } => {
            format!("rejected {} ({error})", query::command_type(command))
        }
        Action::Undo => "undo".into(),
        Action::Redo => "redo".into(),
        Action::Event { what, detail } => {
            let d = if detail.get("project").is_some() {
                json!("(project snapshot)")
            } else {
                detail.clone()
            };
            format!("event {what} {}", short(&d.to_string()))
        }
    };
    format!("#{} {} {who} {what}", e.seq, utc(e.at_ms))
}

fn brief(c: &studio_core::Command) -> String {
    let mut v = serde_json::to_value(c).unwrap_or_default();
    if let Some(o) = v.as_object_mut() {
        o.remove("type");
    }
    short(&v.to_string())
}

fn short(s: &str) -> String {
    if s.chars().count() > 120 {
        format!("{}…", s.chars().take(119).collect::<String>())
    } else {
        s.to_string()
    }
}

/// `YYYY-MM-DD HH:MM:SS` in UTC from Unix milliseconds (civil-from-days, no time crate).
pub fn utc(ms: u64) -> String {
    let secs = ms / 1000;
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!(
        "{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02}",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utc_dates() {
        assert_eq!(utc(0), "1970-01-01 00:00:00");
        assert_eq!(utc(1_709_210_096_000), "2024-02-29 12:34:56");
    }
}
