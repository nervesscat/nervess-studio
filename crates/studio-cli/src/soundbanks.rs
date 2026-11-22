//! `nervess soundbanks`: the soundbank library's discovery from the command line.
//!
//! - `nervess soundbanks sources`: the sources discovery reads and what their latest runs found.
//! - `nervess soundbanks discover [--source ID] [--force]`: reads the sources (politely: robots.txt,
//!   a pause between requests, pages cached for a day) and adds what it finds to the library as
//!   candidates. Nothing is downloaded.
//! - `nervess soundbanks list [--discovered]`: the library, with each bank's state and licence.

use crate::{print_json, OutFormat};
use anyhow::{bail, Result};
use clap::{Args, Subcommand};
use serde_json::{json, Value};
use std::path::PathBuf;
use studio_soundbank::{scrape, Library};

#[derive(Subcommand)]
pub enum SoundbankCmd {
    /// The sources discovery reads, and what their latest runs found.
    Sources(CommonArgs),
    /// Look for free and open-source soundbanks on the known sources and add them to the library
    /// as candidates (nothing is downloaded; each licence is classified, with its evidence).
    Discover(DiscoverArgs),
    /// The library: downloaded, linked and discovered banks, and the shipped catalog.
    List(ListArgs),
}

#[derive(Args)]
pub struct CommonArgs {
    /// The studio's data dir (default: the platform's, or NERVESS_DATA_DIR).
    #[arg(long)]
    data: Option<PathBuf>,
    #[arg(long, value_enum, default_value = "md")]
    format: OutFormat,
}

#[derive(Args)]
pub struct DiscoverArgs {
    /// Read only this source (its id, see `sources`); default all.
    #[arg(long)]
    source: Option<String>,
    /// Ask the sources again when the cached pages are older than an hour (default: a day).
    #[arg(long)]
    force: bool,
    #[command(flatten)]
    common: CommonArgs,
}

#[derive(Args)]
pub struct ListArgs {
    /// Only candidates the scraper found.
    #[arg(long)]
    discovered: bool,
    /// Words that must appear in the name, family, licence, notes or tags.
    query: Vec<String>,
    #[command(flatten)]
    common: CommonArgs,
}

fn library(c: &CommonArgs) -> Library {
    let lib = Library::open(
        &c.data
            .clone()
            .unwrap_or_else(studio_soundbank::default_data_dir),
    );
    // Renders and tools in this process read the same library the command works on.
    lib.install_resolver();
    lib
}

pub fn run(cmd: SoundbankCmd) -> Result<i32> {
    match cmd {
        SoundbankCmd::Sources(c) => {
            let lib = library(&c);
            let last = scrape::last_reports(&lib);
            let v: Vec<Value> = scrape::sources::all()
                .iter()
                .map(|s| {
                    json!({ "id": s.id(), "name": s.name(), "site": s.site(), "about": s.about(),
                            "last_run": last.iter().find(|r| r.source == s.id()) })
                })
                .collect();
            match c.format {
                OutFormat::Json => print_json(&json!({ "sources": v })),
                OutFormat::Md => {
                    let mut s = String::new();
                    for x in &v {
                        s += &format!(
                            "- **{}** (`{}`) {}\n  {}\n",
                            x["name"].as_str().unwrap_or(""),
                            x["id"].as_str().unwrap_or(""),
                            x["site"].as_str().unwrap_or(""),
                            x["about"].as_str().unwrap_or("")
                        );
                        match x["last_run"].as_object() {
                            Some(r) => {
                                s += &format!(
                                    "  last run: {}, {} candidates ({} open, {} restricted, {} unclear)\n",
                                    r["status"].as_str().unwrap_or(""),
                                    r["found"],
                                    r["open"],
                                    r["restricted"],
                                    r["unclear"]
                                )
                            }
                            None => s += "  not run yet\n",
                        }
                    }
                    print!("{s}");
                }
            }
            Ok(0)
        }
        SoundbankCmd::Discover(a) => {
            let lib = library(&a.common);
            let ids: Vec<String> = a.source.into_iter().collect();
            let adapters = scrape::sources::select(&ids).map_err(anyhow::Error::msg)?;
            let pages = scrape::polite_for(&lib, a.force);
            let reports = scrape::discover(
                &lib,
                &adapters,
                &pages,
                scrape::client::now_secs(),
                &|source, done, total| {
                    if !source.is_empty() {
                        eprintln!("nervess: reading {source} ({}/{total})…", done + 1);
                    }
                },
            );
            match a.common.format {
                OutFormat::Json => print_json(&json!({ "reports": reports })),
                OutFormat::Md => {
                    let mut s = String::from(
                        "| Source | Status | Pages | Found | Added | Updated | Removed | Open | Restricted | Unclear | Downloadable |\n|---|---|---|---|---|---|---|---|---|---|---|\n",
                    );
                    for r in &reports {
                        s += &format!(
                            "| {} | {} | {} ({} cached) | {} | {} | {} | {} | {} | {} | {} | {} |\n",
                            r.name, r.status, r.pages, r.from_cache, r.found, r.added, r.updated,
                            r.removed, r.open, r.restricted, r.unclear, r.downloadable
                        );
                    }
                    for r in &reports {
                        for e in &r.errors {
                            s += &format!("\n{}: {e}", r.name);
                        }
                    }
                    println!("{s}");
                }
            }
            if reports.iter().all(|r| r.status == "failed") {
                bail!("no source could be read");
            }
            Ok(0)
        }
        SoundbankCmd::List(a) => {
            let lib = library(&a.common);
            let views = lib.search(
                &a.query.join(" "),
                None,
                None,
                None,
                a.discovered.then_some(true),
            );
            match a.common.format {
                OutFormat::Json => print_json(&json!({
                    "count": views.len(),
                    "soundbanks": views.iter().map(|v| json!({
                        "id": v.entry.id, "name": v.entry.name, "family": v.entry.family,
                        "format": v.entry.format, "state": v.state, "downloadable": v.downloadable,
                        "licence": v.entry.licence.id, "homepage": v.entry.homepage,
                        "discovery": v.entry.discovery,
                    })).collect::<Vec<_>>(),
                })),
                OutFormat::Md => {
                    let mut s = String::from("| Id | Name | Format | State | Licence | Class |\n|---|---|---|---|---|---|\n");
                    for v in &views {
                        let class = v
                            .entry
                            .discovery
                            .as_ref()
                            .map_or(String::new(), |d| format!("{:?}", d.class).to_lowercase());
                        s += &format!(
                            "| {} | {} | {} | {:?} | {} | {} |\n",
                            v.entry.id,
                            v.entry.name,
                            v.entry.format.as_str(),
                            v.state,
                            v.entry.licence.id,
                            class
                        );
                    }
                    print!("{s}");
                }
            }
            Ok(0)
        }
    }
}
