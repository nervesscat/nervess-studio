//! The soundbank library: list and search banks, add one (a file or folder on disk, or a URL),
//! download one on request, assign one to a track, and check what a project links.
//!
//! The library lives in the studio's data dir, not in the project, so adding, downloading and
//! removing are logged as events (taste: which banks the human keeps) rather than commands.
//! Assigning a bank edits the project: a batch of commands, one undo step.

use crate::plan::{reply, Plan};
use crate::{args, resolve, Ctx, Tool};
use serde_json::{json, Value};
use std::path::Path;
use std::sync::Arc;
use studio_core::{Command, Source};
use studio_soundbank::{
    assign_commands, credits, credits_text, entry_for_link, scrape, status, Downloads, Entry,
    Format, HttpFetch, Library, Licence, LinkRequest, Progress, ScrapeProgress, Scrapes, State,
    View,
};

const KIND: &str = "synth.multisampler";

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "list_soundbanks",
            description: "Every soundbank the user can use: the library's (downloaded, or linked from the user's own disk) and the vetted catalog's (not yet downloaded). Each has id, name, family, format (sf2, sfz, wav_folder), state (available, downloaded, linked, missing), size, licence and the attribution it needs, its source URL, and whether `download_soundbank` may fetch it (`downloadable`: a licence that allows redistribution and a source).",
            input_schema: || json!({ "type": "object", "properties": {} }),
            call: list_soundbanks,
        },
        Tool {
            name: "search_soundbanks",
            description: "Searches the soundbank library and catalog: every word of `query` must appear in a bank's name, family, licence, notes, tags or the source a discovered bank came from (\"piano\", \"cc0 mallets\", \"freepats\"); `family`, `format`, `state` and `discovered` narrow the result. Same fields as list_soundbanks.",
            input_schema: || json!({ "type": "object", "properties": {
                "query": { "type": "string" },
                "family": { "type": "string", "description": "Piano, Mallets, Organ, Strings, ..." },
                "format": { "type": "string", "enum": ["sf2", "sfz", "wav_folder"] },
                "state": { "type": "string", "enum": ["available", "downloaded", "linked", "missing"] },
                "discovered": { "type": "boolean", "description": "true: only candidates the scraper found; false: only the others" },
            } }),
            call: search_soundbanks,
        },
        Tool {
            name: "add_soundbank",
            description: "Adds a soundbank to the library, by `path` (an .sf2, an .sfz or a folder on this machine: linked in place, nothing is copied) or by `url` (an https link to an .sf2, .sfz, .zip, .tar, .tar.gz, .tar.xz or .7z: nothing is downloaded until download_soundbank). Give the licence (`licence_id` such as CC0-1.0 or CC-BY-4.0, with `attribution` text where it asks for a credit): a bank with an unknown or non-redistributable licence can be linked from disk but is never downloaded. For a `url`, `name` and `format` (sf2, sfz or wav_folder) are required, and `file` names the bank's main file inside the archive when there are several.",
            input_schema: || json!({ "type": "object", "properties": {
                "path": { "type": "string", "description": "An .sf2, .sfz or a folder on disk" },
                "url": { "type": "string", "description": "https link to the bank" },
                "name": { "type": "string" },
                "family": { "type": "string" },
                "format": { "type": "string", "enum": ["sf2", "sfz", "wav_folder"] },
                "file": { "type": "string", "description": "Main file inside the downloaded archive" },
                "licence_id": { "type": "string", "description": "SPDX id: CC0-1.0, CC-BY-4.0, MIT, ... (default unknown)" },
                "licence_name": { "type": "string" },
                "licence_url": { "type": "string" },
                "attribution": { "type": "string" },
            } }),
            call: add_soundbank,
        },
        Tool {
            name: "download_soundbank",
            description: "Downloads a soundbank into the library, only because you asked for it. Allowed for banks whose licence permits redistribution and that have a source URL; checks the size limit and the SHA-256 when the source gives one; unpacks archives without running anything and refuses paths that escape the bank's folder. Runs in the background: it waits up to `wait_seconds` and then returns the progress (inside the studio at most 2 s, default none, because the studio is locked meanwhile; offline up to 600, default 30); follow it with soundbank_status. Also re-fetches a bank a project links but this machine lacks (`id` of the project's link).",
            input_schema: || json!({ "type": "object", "properties": {
                "id": { "type": "string" },
                "wait_seconds": { "type": "integer", "minimum": 0, "maximum": 600 },
            }, "required": ["id"] }),
            call: download_soundbank,
        },
        Tool {
            name: "remove_soundbank",
            description: "Removes a soundbank from the library. A downloaded bank's files are deleted; a linked bank's files on the user's disk are never touched. Its imported SoundFont presets are removed too. Projects that link it report it missing until it is fetched or linked again.",
            input_schema: || json!({ "type": "object", "properties": { "id": { "type": "string" } }, "required": ["id"] }),
            call: remove_soundbank,
        },
        Tool {
            name: "soundbank_programs",
            description: "The presets (programs) of a soundbank that is on disk: a SoundFont's presets by name (use a name, an index or \"bank:program\" as `preset` of assign_soundbank); SFZ and sample folders have one, `Default`.",
            input_schema: || json!({ "type": "object", "properties": { "id": { "type": "string" } }, "required": ["id"] }),
            call: soundbank_programs,
        },
        Tool {
            name: "assign_soundbank",
            description: "Plays a library soundbank on a track: puts a synth.multisampler on the instrument track if it has another instrument, points it at the bank (as a link, so the project keeps the bank's source, licence and attribution) and picks the SoundFont `preset` (default the first). The bank must be on disk (download_soundbank first). One undoable step.",
            input_schema: || json!({ "type": "object", "properties": {
                "track": { "type": ["integer", "string"], "description": "Track id or name" },
                "id": { "type": "string", "description": "Soundbank id" },
                "preset": { "type": ["integer", "string"], "description": "SoundFont preset: name, index or bank:program" },
            }, "required": ["track", "id"] }),
            call: assign_soundbank,
        },
        Tool {
            name: "soundbank_status",
            description: "The soundbanks the project links and whether each is on this machine: ok, missing (not in the library here; `can_fetch` says whether download_soundbank can get it again) or changed (`verify` hashes the file and compares it with the project's link). Also lists downloads in progress.",
            input_schema: || json!({ "type": "object", "properties": {
                "verify": { "type": "boolean", "description": "Hash present banks (slow for big ones)" },
            } }),
            call: soundbank_status,
        },
        Tool {
            name: "soundbank_credits",
            description: "The credits owed for the soundbanks the project uses: name, licence and the attribution text of each, and the same as plain text to paste into a release's notes.",
            input_schema: || json!({ "type": "object", "properties": {} }),
            call: soundbank_credits,
        },
        Tool {
            name: "discover_soundbanks",
            description: "Looks for free and open-source soundbanks on the public sources the studio knows (see soundbank_sources) and adds what it finds to the library as candidates (`discovery` is set on them), grouped by source. Nothing is downloaded: it only reads the sources' pages, politely (robots.txt, a pause between requests, cached for a day; `force` asks again after an hour). Each candidate's licence is classified from what the page says, with the page and line kept as evidence: `open` (public domain, CC-BY, MIT-style) candidates with a direct link can be fetched with download_soundbank; `restricted` and `unclear` ones are links to the source's page, never downloaded by the studio. Re-running finds new and changed banks without duplicating. Runs in the background: it waits up to `wait_seconds` and returns the report so far (inside the studio at most 2 s, default none; offline up to 900, default 120); follow it with soundbank_sources.",
            input_schema: || json!({ "type": "object", "properties": {
                "source": { "type": "string", "description": "One source's id (default: all of them)" },
                "force": { "type": "boolean", "description": "Ask the sources again if the cached pages are older than an hour" },
                "wait_seconds": { "type": "integer", "minimum": 0, "maximum": 900 },
            } }),
            call: discover_soundbanks,
        },
        Tool {
            name: "soundbank_sources",
            description: "The sources discover_soundbanks reads (id, name, site, what it offers), what the latest run of each found (pages read, candidates found, added, updated, removed, how many open, restricted and unclear, errors) and whether a run is going now.",
            input_schema: || json!({ "type": "object", "properties": {} }),
            call: soundbank_sources,
        },
    ]
}

/// The library under the tool's data dir: what the studio, the offline tools and tests hold, and
/// the same one renders resolve banks from. (A process-wide [`Library::home`] is not consulted:
/// it belongs to whichever studio or test installed it last, and this call's data dir is the one
/// its tools read and write.)
pub(crate) fn library(ctx: &Ctx) -> Library {
    Library::open(&ctx.data_dir)
}

/// The linked soundbanks this machine lacks (empty when the project links none or all are here):
/// what `open_project` and the renders report so a silent track is explained.
pub(crate) fn missing(ctx: &Ctx) -> Vec<studio_soundbank::LinkStatus> {
    if ctx.session.project().soundbanks.is_empty() {
        return Vec::new();
    }
    status(ctx.session.project(), &library(ctx), false)
        .into_iter()
        .filter(|l| l.state != studio_soundbank::LinkState::Ok)
        .collect()
}

fn view_json(v: &View) -> Value {
    let e = &v.entry;
    json!({
        "id": e.id,
        "name": e.name,
        "family": e.family,
        "format": e.format,
        "file": e.file,
        "state": v.state,
        "downloadable": v.downloadable,
        "size_bytes": e.size_bytes,
        "sha256": e.sha256,
        "licence": { "id": e.licence.id, "name": e.licence.name, "url": e.licence.url,
                     "redistributable": e.licence.redistributable() },
        "attribution": e.attribution,
        "source_url": e.source.as_ref().map(|s| s.url.clone()),
        "bundled": e.origin == studio_soundbank::Origin::Bundled,
        "linked_path": match &e.origin { studio_soundbank::Origin::Linked { path } => Some(path.clone()), _ => None },
        "homepage": e.homepage,
        "notes": e.notes,
        "tags": e.tags,
        "discovery": e.discovery,
    })
}

fn list_soundbanks(ctx: &mut Ctx, _a: &Value) -> Result<Value, String> {
    let views = library(ctx).list();
    Ok(reply(
        ctx,
        json!({ "count": views.len(), "soundbanks": views.iter().map(view_json).collect::<Vec<_>>() }),
    ))
}

fn parse_format(s: &str) -> Result<Format, String> {
    match s {
        "sf2" => Ok(Format::Sf2),
        "sfz" => Ok(Format::Sfz),
        "wav_folder" => Ok(Format::WavFolder),
        _ => Err(format!("`format` is sf2, sfz or wav_folder, not {s:?}")),
    }
}

fn search_soundbanks(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let format = args::opt_str(a, "format")?.map(parse_format).transpose()?;
    let state = match args::opt_str(a, "state")? {
        None => None,
        Some("available") => Some(State::Available),
        Some("downloaded") => Some(State::Downloaded),
        Some("linked") => Some(State::Linked),
        Some("missing") => Some(State::Missing),
        Some(s) => {
            return Err(format!(
                "`state` is available, downloaded, linked or missing, not {s:?}"
            ))
        }
    };
    let views = library(ctx).search(
        args::opt_str(a, "query")?.unwrap_or(""),
        args::opt_str(a, "family")?,
        format,
        state,
        args::opt_bool(a, "discovered")?,
    );
    Ok(reply(
        ctx,
        json!({ "count": views.len(), "soundbanks": views.iter().map(view_json).collect::<Vec<_>>() }),
    ))
}

fn note(ctx: &mut Ctx, what: &str, detail: Value) {
    let actor = ctx.actor.clone();
    ctx.session.note_event(&actor, Source::Mcp, what, detail);
}

fn licence_arg(a: &Value) -> Result<Option<Licence>, String> {
    let Some(id) = args::opt_str(a, "licence_id")? else {
        return Ok(None);
    };
    Ok(Some(Licence {
        id: id.trim().to_string(),
        name: args::opt_str(a, "licence_name")?.unwrap_or("").to_string(),
        url: args::opt_str(a, "licence_url")?.unwrap_or("").to_string(),
    }))
}

fn add_soundbank(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let lib = library(ctx);
    let licence = licence_arg(a)?;
    let attribution = args::opt_str(a, "attribution")?.map(str::to_string);
    let family = args::opt_str(a, "family")?.map(str::to_string);
    let name = args::opt_str(a, "name")?.map(str::to_string);
    let entry: Entry = match (args::opt_str(a, "path")?, args::opt_str(a, "url")?) {
        (Some(_), Some(_)) => return Err("give a `path` or a `url`, not both".into()),
        (None, None) => return Err("give a `path` (a bank on this machine) or a `url`".into()),
        (Some(path), None) => {
            let p = Path::new(path.trim());
            let abs = if p.is_absolute() {
                p.to_path_buf()
            } else {
                ctx.data_dir.join(p)
            };
            lib.add_link(
                &abs,
                LinkRequest {
                    name,
                    family,
                    licence,
                    attribution,
                    homepage: None,
                },
            )?
        }
        (None, Some(url)) => {
            let name = name.ok_or("a bank added by `url` needs a `name`")?;
            let format = parse_format(args::str(a, "format").map_err(|_| {
                "a bank added by `url` needs its `format` (sf2, sfz or wav_folder)".to_string()
            })?)?;
            lib.add_remote(
                url.trim(),
                &name,
                format,
                args::opt_str(a, "file")?.unwrap_or(""),
                licence.unwrap_or_else(Licence::unknown),
                attribution.as_deref().unwrap_or(""),
                family.as_deref(),
            )?
        }
    };
    let view = lib.view(entry);
    note(
        ctx,
        "soundbank_added",
        json!({ "id": view.entry.id, "state": view.state, "licence": view.entry.licence.id }),
    );
    let mut out = view_json(&view);
    if !view.entry.licence.redistributable() {
        out["warning"] = json!("its licence is not known to allow redistribution: it can be used from disk but will not be offered for download");
    }
    Ok(reply(ctx, json!({ "soundbank": out })))
}

fn progress_json(p: &Option<Progress>) -> Value {
    match p {
        None => Value::Null,
        Some(Progress::Done) => json!({ "state": "done" }),
        Some(Progress::Failed(e)) => json!({ "state": "failed", "error": e }),
        Some(Progress::Running {
            bytes,
            total,
            stage,
        }) => {
            json!({ "state": "running", "stage": stage, "bytes": bytes, "total": total })
        }
    }
}

fn download_soundbank(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let lib = library(ctx);
    let id = args::str(a, "id")?.trim().to_string();
    // Every argument is checked before anything is touched or started.
    let (default, most) = if ctx.host.is_some() {
        (0, 2)
    } else {
        (30, 600)
    };
    let wait = args::opt_u64(a, "wait_seconds")?
        .unwrap_or(default)
        .min(most);
    // A bank the project links but this library lacks: rebuild its entry from the link, and
    // keep it only if it may be downloaded (a refused one leaves nothing behind).
    if lib.get(&id).is_none() {
        let link = ctx
            .session
            .project()
            .soundbanks
            .iter()
            .find(|l| l.id == id)
            .cloned();
        match link.as_ref().and_then(entry_for_link) {
            Some(e) => {
                studio_soundbank::download::check_entry(&e)?;
                lib.put(e)?
            }
            None => {
                return Err(format!(
                    "no soundbank `{id}` in the library, the catalog or the project's links"
                ))
            }
        }
    }
    let jobs = Downloads::global();
    jobs.start(&lib, &id, Arc::new(HttpFetch))?;
    note(ctx, "soundbank_download", json!({ "id": id }));
    // Inside the studio this call holds the studio lock, so it waits only a moment (follow the
    // download with soundbank_status); an offline tool call has nothing else to serve and waits
    // for the transfer, which would otherwise end with the process.
    let p = jobs.wait(&id, wait);
    let view = lib.get(&id).map(|e| lib.view(e));
    Ok(reply(
        ctx,
        json!({
            "id": id,
            "download": progress_json(&p),
            "soundbank": view.as_ref().map(view_json),
        }),
    ))
}

fn remove_soundbank(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let id = args::str(a, "id")?.trim().to_string();
    let lib = library(ctx);
    let used = ctx.session.project().soundbanks.iter().any(|l| l.id == id);
    if !lib.remove(&id)? {
        return Err(format!(
            "no soundbank `{id}` in the library (catalog banks cannot be removed)"
        ));
    }
    // Imported SoundFont presets point at this entry: remove them with it, so a later import
    // of different content under the same name (which reuses the id) cannot revive them.
    let store = studio_files::presets::PresetStore::new(&ctx.data_dir);
    let mut presets_removed = 0;
    for preset in store.list_devices(None) {
        let bank = preset
            .data
            .get("sf2")
            .and_then(|v| studio_synths::bankref::parse(v));
        // Only presets this feature registered for the bank (tagged `soundfont` and the entry's
        // id) are removed; a preset the user saved that merely references the bank stays.
        let imported =
            preset.tags.iter().any(|t| t == "soundfont") && preset.tags.iter().any(|t| t == &id);
        if imported
            && bank.is_some_and(|(bank_id, _)| bank_id == id)
            && store.delete_device(&preset.kind, &preset.name).is_ok()
        {
            presets_removed += 1;
        }
    }
    note(ctx, "soundbank_removed", json!({ "id": id }));
    Ok(reply(
        ctx,
        json!({ "removed": id, "still_linked_by_the_project": used, "presets_removed": presets_removed }),
    ))
}

fn soundbank_programs(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let id = args::str(a, "id")?.trim().to_string();
    let programs = library(ctx).programs(&id)?;
    Ok(reply(ctx, json!({ "id": id, "programs": programs })))
}

fn assign_soundbank(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let lib = library(ctx);
    let id = args::str(a, "id")?.trim().to_string();
    let entry = lib
        .get(&id)
        .ok_or_else(|| format!("no soundbank `{id}`; list_soundbanks shows them"))?;
    let view = lib.view(entry.clone());
    if !matches!(view.state, State::Downloaded | State::Linked) {
        return Err(format!(
            "soundbank `{id}` is not on this machine ({:?}){}",
            view.state,
            if view.downloadable {
                ": download_soundbank it first"
            } else {
                ": link its file with add_soundbank"
            }
        ));
    }
    let preset = match a.get("preset") {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.trim().to_string(),
        Some(Value::Number(n)) => n.to_string(),
        Some(v) => {
            return Err(format!(
                "`preset` is a name, index or \"bank:program\", got {v}"
            ))
        }
    };
    if !preset.is_empty() && entry.format == Format::Sf2 {
        let programs = lib.programs(&id)?;
        let known = programs.iter().any(|p| p.eq_ignore_ascii_case(&preset))
            || preset.parse::<usize>().is_ok_and(|i| i < programs.len())
            || preset.contains(':');
        if !known {
            return Err(format!(
                "no preset {preset:?} in `{id}`; it has: {}",
                programs.join(", ")
            ));
        }
    }
    let track = resolve::track_arg(ctx.session.project(), a, "track")?;
    let mut plan = Plan::new(ctx);
    let has = plan
        .project()
        .track(track)
        .and_then(|t| t.instrument.as_ref())
        .map(|d| (d.id, d.kind == KIND));
    let device = match has {
        Some((d, true)) => d,
        _ => {
            plan.push(Command::SetInstrument {
                track,
                kind: KIND.into(),
                name: None,
            })?;
            plan.project()
                .track(track)
                .and_then(|t| t.instrument.as_ref())
                .map(|d| d.id)
                .ok_or("that track takes no instrument (it is not an instrument track)")?
        }
    };
    for c in assign_commands(
        &entry,
        device,
        (!preset.is_empty()).then_some(preset.as_str()),
    ) {
        plan.push(c)?;
    }
    plan.commit(ctx)?;
    Ok(reply(
        ctx,
        json!({
            "track": track,
            "device": device,
            "soundbank": view_json(&view),
            "preset": preset,
        }),
    ))
}

fn soundbank_status(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let lib = library(ctx);
    let verify = args::bool_or(a, "verify", false)?;
    let links = status(ctx.session.project(), &lib, verify);
    let missing = links
        .iter()
        .filter(|l| l.state != studio_soundbank::LinkState::Ok)
        .count();
    let downloads: Vec<Value> = Downloads::global()
        .all()
        .iter()
        .map(|(id, p)| json!({ "id": id, "progress": progress_json(&Some(p.clone())) }))
        .collect();
    Ok(reply(
        ctx,
        json!({ "links": links, "problems": missing, "downloads": downloads,
                "discovery": scrape_json(&Scrapes::global().progress()) }),
    ))
}

fn scrape_json(p: &Option<ScrapeProgress>) -> Value {
    match p {
        None => Value::Null,
        Some(ScrapeProgress::Running {
            source,
            done,
            total,
        }) => json!({ "state": "running", "source": source, "done": done, "total": total }),
        Some(ScrapeProgress::Done(r)) => json!({ "state": "done", "reports": r }),
        Some(ScrapeProgress::Failed(e)) => json!({ "state": "failed", "error": e }),
    }
}

fn discover_soundbanks(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let lib = library(ctx);
    let source = args::opt_str(a, "source")?.map(|s| s.trim().to_string());
    let force = args::bool_or(a, "force", false)?;
    let ids: Vec<String> = source.into_iter().filter(|s| !s.is_empty()).collect();
    // Every argument is checked before anything starts.
    let (default, most) = if ctx.host.is_some() {
        (0, 2)
    } else {
        (120, 900)
    };
    let wait = args::opt_u64(a, "wait_seconds")?
        .unwrap_or(default)
        .min(most);
    let jobs = Scrapes::global();
    jobs.start(&lib, &ids, Arc::new(scrape::polite_for(&lib, force)))?;
    note(
        ctx,
        "soundbank_discovery",
        json!({ "sources": if ids.is_empty() { json!("all") } else { json!(ids) }, "force": force }),
    );
    // As for a download: inside the studio this call holds the studio lock, so it waits only a
    // moment; an offline call has nothing else to serve and waits for the run.
    let p = jobs.wait(wait);
    Ok(reply(ctx, json!({ "discovery": scrape_json(&p) })))
}

fn soundbank_sources(ctx: &mut Ctx, _a: &Value) -> Result<Value, String> {
    let lib = library(ctx);
    let last = scrape::last_reports(&lib);
    let sources: Vec<Value> = scrape::sources::all()
        .iter()
        .map(|s| {
            json!({
                "id": s.id(),
                "name": s.name(),
                "site": s.site(),
                "about": s.about(),
                "last_run": last.iter().find(|r| r.source == s.id()),
            })
        })
        .collect();
    Ok(reply(
        ctx,
        json!({ "sources": sources, "running": scrape_json(&Scrapes::global().progress()) }),
    ))
}

fn soundbank_credits(ctx: &mut Ctx, _a: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    Ok(reply(
        ctx,
        json!({ "credits": credits(p), "text": credits_text(p) }),
    ))
}

#[cfg(test)]
mod tests {
    use crate::testing::Studio;
    use serde_json::json;

    fn sf2(s: &Studio) -> String {
        std::fs::create_dir_all(&s.data_dir).unwrap();
        let p = s.data_dir.join("tiny.sf2");
        std::fs::write(&p, studio_synths::sf2::tests_support::tiny_sf2()).unwrap();
        p.to_string_lossy().into_owned()
    }

    #[test]
    fn lists_searches_and_adds_banks() {
        let mut s = Studio::new();
        let v = s.ok("list_soundbanks", json!({}));
        assert!(v["count"].as_u64().unwrap() >= 4);
        let x = &s.ok(
            "search_soundbanks",
            json!({ "query": "xylophone", "format": "sfz" }),
        )["soundbanks"];
        assert_eq!(x.as_array().unwrap().len(), 1);
        assert_eq!(x[0]["licence"]["id"], "CC0-1.0");
        assert_eq!(x[0]["state"], "available");
        assert_eq!(x[0]["downloadable"], true);
        assert!(s
            .call("search_soundbanks", json!({ "state": "nope" }))
            .is_err());

        // A bank on disk is linked, with no licence claimed: usable, never downloadable.
        let path = sf2(&s);
        let v = s.ok(
            "add_soundbank",
            json!({ "path": path, "name": "Tiny", "family": "Test" }),
        );
        assert_eq!(v["soundbank"]["id"], "tiny");
        assert_eq!(v["soundbank"]["state"], "linked");
        assert_eq!(v["soundbank"]["downloadable"], false);
        assert!(v["soundbank"]["warning"]
            .as_str()
            .unwrap()
            .contains("redistribution"));
        let e = s
            .call("download_soundbank", json!({ "id": "tiny" }))
            .unwrap_err();
        assert!(e.contains("no download source"), "{e}");
        assert_eq!(
            s.ok("soundbank_programs", json!({ "id": "tiny" }))["programs"],
            json!(["Test"])
        );

        // A URL is only recorded; an http one or one without its name is refused.
        let v = s.ok(
            "add_soundbank",
            json!({ "url": "https://example.org/a/b.zip", "name": "Remote", "format": "sf2",
            "licence_id": "CC-BY-4.0", "attribution": "By Someone" }),
        );
        assert_eq!(v["soundbank"]["state"], "available");
        assert_eq!(v["soundbank"]["downloadable"], true);
        assert!(s
            .call(
                "add_soundbank",
                json!({ "url": "http://example.org/a.zip", "name": "X", "format": "sf2" })
            )
            .is_err());
        assert!(s
            .call(
                "add_soundbank",
                json!({ "url": "https://example.org/a.zip", "format": "sf2" })
            )
            .is_err());
        let v = s.ok(
            "add_soundbank",
            json!({ "url": "https://example.org/c.zip", "name": "Locked", "format": "sf2" }),
        );
        assert_eq!(v["soundbank"]["downloadable"], false);
        let e = s
            .call("download_soundbank", json!({ "id": "locked" }))
            .unwrap_err();
        assert!(e.contains("does not allow redistributing"), "{e}");
        // Removing a link leaves the file.
        let v = s.ok("remove_soundbank", json!({ "id": "tiny" }));
        assert_eq!(v["removed"], "tiny");
        assert!(std::path::Path::new(&path).exists());
        assert!(s.call("remove_soundbank", json!({ "id": "tiny" })).is_err());
    }

    #[test]
    fn the_discovery_sources_are_listed_and_a_bad_one_is_refused() {
        let mut s = Studio::new();
        let v = s.ok("soundbank_sources", json!({}));
        let ids: Vec<&str> = v["sources"]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| x["id"].as_str().unwrap())
            .collect();
        assert!(ids.contains(&"freepats") && ids.contains(&"musical-artifacts"));
        assert!(ids.len() >= 3);
        // Refused before anything is fetched.
        let e = s
            .call("discover_soundbanks", json!({ "source": "nope" }))
            .unwrap_err();
        assert!(e.contains("no discovery source"), "{e}");
        assert!(s
            .call("discover_soundbanks", json!({ "force": "yes" }))
            .is_err());
        // A bad `wait_seconds` is refused before a run starts (so a corrected call is not told
        // a run is already going).
        assert!(s
            .call("discover_soundbanks", json!({ "wait_seconds": "x" }))
            .is_err());
        assert!(studio_soundbank::Scrapes::global().progress().is_none());
        // Candidates in the library show with their licence evidence, and filter as discovered.
        let lib = studio_soundbank::Library::open(&s.data_dir);
        let c = studio_soundbank::scrape::Candidate::new(
            "x",
            "Found Bank",
            "https://t.example/x",
            studio_soundbank::Format::Sf2,
        );
        let mut c = c;
        c.licence_lines = vec!["Non-commercial use only".into()];
        lib.merge_discovered(
            "test",
            vec![studio_soundbank::scrape::entry_for("test", &c, 1)],
            false,
        )
        .unwrap();
        let v = s.ok("search_soundbanks", json!({ "discovered": true }));
        assert_eq!(v["count"], 1);
        let b = &v["soundbanks"][0];
        assert_eq!(b["discovery"]["class"], "restricted");
        assert_eq!(
            b["discovery"]["evidence"]["line"],
            "Non-commercial use only"
        );
        assert_eq!(b["downloadable"], false);
        let e = s
            .call("download_soundbank", json!({ "id": b["id"] }))
            .unwrap_err();
        assert!(e.contains("no download source"), "{e}");
        assert!(
            s.ok("search_soundbanks", json!({ "discovered": false }))["count"]
                .as_u64()
                .unwrap()
                >= 4
        );
    }

    #[test]
    fn assigning_a_bank_links_it_and_undoes() {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Keys", "instrument": "synth.basic" }),
        );
        let path = sf2(&s);
        s.ok(
            "add_soundbank",
            json!({ "path": path, "name": "Tiny", "licence_id": "CC0-1.0" }),
        );
        // A bank that is not on disk cannot be assigned, and says what to do.
        let e = s
            .call(
                "assign_soundbank",
                json!({ "track": "Keys", "id": "freepats-kalimba-sf2" }),
            )
            .unwrap_err();
        assert!(e.contains("download_soundbank"), "{e}");
        let e = s
            .call(
                "assign_soundbank",
                json!({ "track": "Keys", "id": "tiny", "preset": "Nope" }),
            )
            .unwrap_err();
        assert!(e.contains("Test"), "{e}");

        s.ok(
            "assign_soundbank",
            json!({ "track": "Keys", "id": "tiny", "preset": "Test" }),
        );
        let p = s.project();
        let d = p.tracks[0].instrument.as_ref().unwrap();
        assert_eq!(d.kind, "synth.multisampler");
        assert_eq!(
            d.data.get("sf2").map(String::as_str),
            Some("soundbank:tiny/tiny.sf2")
        );
        assert_eq!(d.data.get("sf2_preset").map(String::as_str), Some("Test"));
        assert_eq!(p.soundbanks.len(), 1);
        assert_eq!(p.soundbanks[0].licence_id, "CC0-1.0");
        // Status: the bank is here. Credits name it.
        let st = s.ok("soundbank_status", json!({ "verify": true }));
        assert_eq!(st["links"][0]["state"], "ok");
        assert_eq!(st["problems"], 0);
        let c = s.ok("soundbank_credits", json!({}));
        assert_eq!(c["credits"][0]["name"], "Tiny");
        // Removed from the library, the project reports it missing (and cannot fetch a linked bank).
        s.ok("remove_soundbank", json!({ "id": "tiny" }));
        let st = s.ok("soundbank_status", json!({}));
        assert_eq!(st["links"][0]["state"], "missing");
        assert_eq!(st["links"][0]["can_fetch"], false);
        assert_eq!(st["problems"], 1);
        // One undo takes the whole assignment back, the instrument swap included.
        s.ok("undo", json!({}));
        let p = s.project();
        assert!(p.soundbanks.is_empty());
        assert_eq!(p.tracks[0].instrument.as_ref().unwrap().kind, "synth.basic");
    }
}

#[cfg(test)]
mod render_tests {
    use crate::testing::Studio;
    use serde_json::json;

    #[test]
    fn a_render_credits_the_banks_and_names_the_missing_ones() {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Keys", "instrument": "synth.basic" }),
        );
        let plain = s.ok("render_and_analyze", json!({ "seconds": 0.2 }));
        assert!(plain.get("soundbank_credits").is_none());
        std::fs::create_dir_all(&s.data_dir).unwrap();
        let p = s.data_dir.join("t.sf2");
        std::fs::write(&p, studio_synths::sf2::tests_support::tiny_sf2()).unwrap();
        s.ok("add_soundbank", json!({ "path": p, "name": "Tiny", "licence_id": "CC-BY-4.0", "attribution": "Tiny by Test (CC BY 4.0)" }));
        s.ok("assign_soundbank", json!({ "track": "Keys", "id": "tiny" }));
        let v = s.ok("render_and_analyze", json!({ "seconds": 0.2 }));
        assert!(v["soundbank_credits"]
            .as_str()
            .unwrap()
            .contains("Tiny by Test (CC BY 4.0)"));
        assert!(v.get("missing_soundbanks").is_none());
        s.ok("remove_soundbank", json!({ "id": "tiny" }));
        let v = s.ok("render_and_analyze", json!({ "seconds": 0.2 }));
        assert_eq!(v["missing_soundbanks"][0]["id"], "tiny");
    }
}

#[cfg(test)]
mod fetch_again_tests {
    use crate::testing::Studio;
    use serde_json::json;

    #[test]
    fn a_refused_fetch_again_leaves_no_entry_behind() {
        let mut s = Studio::new();
        s.ok(
            "execute",
            json!({ "commands": [{ "type": "link_soundbank", "link": {
                "id": "prop", "name": "Prop", "format": "sf2", "file": "p.sf2",
                "source_url": "https://example.org/p.zip", "licence_id": "Proprietary" } }] }),
        );
        let e = s
            .call("download_soundbank", json!({ "id": "prop" }))
            .unwrap_err();
        assert!(e.contains("does not allow redistributing"), "{e}");
        let v = s.ok("list_soundbanks", json!({}));
        assert!(v["soundbanks"]
            .as_array()
            .unwrap()
            .iter()
            .all(|b| b["id"] != "prop"));
    }
}
