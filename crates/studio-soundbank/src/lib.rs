//! The soundbank library: every bank the user has (SF2, SFZ, WAV folders) with its licence and
//! attribution, linked rather than copied; safe, explicit downloads from a vetted catalog; and
//! the links projects keep to banks. See `docs/developer/soundbanks.md`.
//!
//! Banks live under `<data>/soundbanks`; [`Library::install_resolver`] lets the multisampler
//! (and so the soundbank plugin) read `soundbank:<id>/<file>` paths through it.

pub mod archive;
pub mod bundle;
pub mod catalog;
pub mod download;
pub mod library;
pub mod model;
pub mod scrape;
pub mod status;

#[cfg(test)]
mod tests;

pub use download::{Downloads, Fetch, HttpFetch, Progress};
pub use library::{default_data_dir, readable_name, Imported, Library, LinkRequest, Merge};
pub use model::*;
pub use scrape::{ScrapeProgress, Scrapes, SourceReport};
pub use status::{credits, credits_text, status, Credit, LinkState, LinkStatus};

use studio_core::{Command, SoundbankLink};

/// The project link for a library entry (what `LinkSoundbank` stores).
pub fn link_for(entry: &Entry) -> SoundbankLink {
    SoundbankLink {
        id: entry.id.clone(),
        name: entry.name.clone(),
        format: entry.format.as_str().into(),
        file: entry.file.clone(),
        source_url: entry
            .source
            .as_ref()
            .map(|s| s.url.clone())
            .unwrap_or_default(),
        sha256: entry.sha256.clone(),
        size_bytes: entry.size_bytes,
        licence_id: entry.licence.id.clone(),
        licence_name: entry.licence.name.clone(),
        licence_url: entry.licence.url.clone(),
        attribution: entry.attribution.clone(),
    }
}

/// The library entry a project link stands for, when this library has none: it names the same
/// source, so "fetch again" can download it.
pub fn entry_for_link(link: &SoundbankLink) -> Option<Entry> {
    let format = match link.format.as_str() {
        "sf2" => Format::Sf2,
        "sfz" => Format::Sfz,
        "wav_folder" => Format::WavFolder,
        _ => return None,
    };
    let url = link.source_url.clone();
    let archive = Archive::from_name(&url)?;
    Some(Entry {
        id: link.id.clone(),
        name: link.name.clone(),
        family: "Other".into(),
        format,
        file: link.file.clone(),
        origin: Origin::Catalog,
        source: Some(Source {
            url,
            sha256: String::new(),
            size: 0,
            archive,
        }),
        licence: Licence {
            id: link.licence_id.clone(),
            name: link.licence_name.clone(),
            url: link.licence_url.clone(),
        },
        attribution: link.attribution.clone(),
        homepage: String::new(),
        notes: String::new(),
        tags: Vec::new(),
        size_bytes: link.size_bytes,
        sha256: String::new(),
        discovery: None,
    })
}

/// True when a preset's data names a `soundbank:` SoundFont whose entry or copy is gone from
/// this library: such a preset cannot load and is left out of the lists.
pub fn data_bank_missing(lib: &Library, data: &std::collections::BTreeMap<String, String>) -> bool {
    let Some((id, rel)) = data
        .get("sf2")
        .and_then(|v| studio_synths::bankref::parse(v))
    else {
        return false;
    };
    lib.path_of(id, rel).is_none()
}

/// The link command for a preset whose data names a `soundbank:` SoundFont, only when the
/// project does not link that bank yet. A preset whose library entry or copy is gone is refused
/// with the bank and preset named, so nothing loads a missing or silent path.
pub fn preset_bank_command(
    project: &studio_core::Project,
    lib: &Library,
    data: &std::collections::BTreeMap<String, String>,
    preset: &str,
) -> Result<Option<Command>, String> {
    let Some((id, rel)) = data
        .get("sf2")
        .and_then(|v| studio_synths::bankref::parse(v))
    else {
        return Ok(None);
    };
    let entry = lib
        .get(id)
        .ok_or_else(|| format!("preset {preset:?}: soundbank `{id}` is not in the library"))?;
    if lib.path_of(id, rel).is_none() {
        return Err(format!(
            "preset {preset:?}: the SoundFont `{}` is missing from the soundbank library",
            entry.name
        ));
    }
    let link = link_for(&entry);
    // An absent link, or one from an older copy of the same id, is (re)written in the same step.
    let current = project.soundbanks.iter().find(|l| l.id == id);
    Ok((current != Some(&link)).then(|| Command::LinkSoundbank { link }))
}

/// The commands that point a multisampler (`device`) at a bank (and a preset of a SoundFont) and
/// link the bank to the project: one undo step when run as a batch. Other formats' data keys
/// are cleared so only this bank plays.
pub fn assign_commands(
    entry: &Entry,
    device: studio_core::Id,
    preset: Option<&str>,
) -> Vec<Command> {
    let mut cmds = vec![Command::LinkSoundbank {
        link: link_for(entry),
    }];
    let path = if entry.file.is_empty() {
        format!("soundbank:{}", entry.id)
    } else {
        format!("soundbank:{}/{}", entry.id, entry.file)
    };
    for key in ["sf2", "sfz", "folder"] {
        let value = if key == entry.format.data_key() {
            path.clone()
        } else {
            String::new()
        };
        cmds.push(Command::SetDeviceData {
            device,
            key: key.into(),
            value,
        });
    }
    if entry.format == Format::Sf2 {
        cmds.push(Command::SetDeviceData {
            device,
            key: "sf2_preset".into(),
            value: preset.unwrap_or("").into(),
        });
    }
    cmds
}
