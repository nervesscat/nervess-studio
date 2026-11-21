//! What a project's soundbank links need, and what to credit.

use crate::library::{self, Library};
use serde::{Deserialize, Serialize};
use studio_core::{Project, SoundbankLink};

/// How a linked bank stands on this machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkState {
    Ok,
    /// The library has no such bank, or its file is gone.
    Missing,
    /// The file is there but is not the bank the project was made with (hash differs).
    Changed,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LinkStatus {
    pub id: String,
    pub name: String,
    pub state: LinkState,
    /// Whether "fetch again" can work: a redistributable licence and a source URL.
    pub can_fetch: bool,
    /// What is wrong and what to do, for a human or an agent.
    pub message: String,
}

/// Checks every bank the project links. With `verify`, a present bank's file is hashed and
/// compared with the link's hash (slow for big banks).
pub fn status(project: &Project, lib: &Library, verify: bool) -> Vec<LinkStatus> {
    project
        .soundbanks
        .iter()
        .map(|l| link_status(l, lib, verify))
        .collect()
}

fn link_status(l: &SoundbankLink, lib: &Library, verify: bool) -> LinkStatus {
    let licence_ok = crate::model::Licence::new(&l.licence_id).redistributable();
    let can_fetch = licence_ok && !l.source_url.is_empty();
    let present = lib.path_of(&l.id, "");
    let (state, message) = match present {
        None => (
            LinkState::Missing,
            if can_fetch {
                format!(
                    "`{}` is not on this machine: fetch it again from {}",
                    l.name, l.source_url
                )
            } else {
                format!(
                    "`{}` is not on this machine and cannot be downloaded (no source, or its licence does not allow it): link its file from your disk",
                    l.name
                )
            },
        ),
        Some(p) => {
            let changed = verify
                && !l.sha256.is_empty()
                && p.is_file()
                && library::sha256_file(&p).is_ok_and(|h| !h.eq_ignore_ascii_case(&l.sha256));
            if changed {
                (
                    LinkState::Changed,
                    format!(
                        "`{}` is a different file than the one this project was made with",
                        l.name
                    ),
                )
            } else {
                (LinkState::Ok, String::new())
            }
        }
    };
    LinkStatus {
        id: l.id.clone(),
        name: l.name.clone(),
        state,
        can_fetch,
        message,
    }
}

/// A line of credits: one linked bank.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Credit {
    pub id: String,
    pub name: String,
    pub licence_id: String,
    pub licence_name: String,
    pub licence_url: String,
    pub attribution: String,
    pub source_url: String,
    /// Whether the licence asks for the credit to be shown.
    pub required: bool,
}

/// The credits of every bank the project links, for an export or a render.
pub fn credits(project: &Project) -> Vec<Credit> {
    project
        .soundbanks
        .iter()
        .map(|l| Credit {
            id: l.id.clone(),
            name: l.name.clone(),
            licence_id: l.licence_id.clone(),
            licence_name: l.licence_name.clone(),
            licence_url: l.licence_url.clone(),
            attribution: l.attribution.clone(),
            source_url: l.source_url.clone(),
            required: crate::model::Licence::new(&l.licence_id).needs_attribution(),
        })
        .collect()
}

/// The credits as plain text, one line per bank.
pub fn credits_text(project: &Project) -> String {
    credits(project)
        .iter()
        .map(|c| {
            let who = if c.attribution.is_empty() {
                c.name.clone()
            } else {
                c.attribution.clone()
            };
            let lic = if c.licence_name.is_empty() {
                &c.licence_id
            } else {
                &c.licence_name
            };
            format!(
                "{who} ({lic}{})",
                if c.licence_url.is_empty() {
                    String::new()
                } else {
                    format!(", {}", c.licence_url)
                }
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}
