# Soundbanks: the library and the soundbank plugin

Sampled instruments (SoundFont `.sf2`, `.sfz` with its samples, a folder of WAVs) are large,
shared between projects, and carry a licence the user must be able to see. This document is the
design of the soundbank **library** (`studio-soundbank`), how projects **link** to it, and the
**soundbank plugin** (`studio-soundbank-plugin`, CLAP and VST3).

## Library

- **Where:** `<data>/soundbanks/library.json` (one file per user, not per project: banks are big
  and shared) plus `<data>/soundbanks/banks/<id>/` for the banks the studio downloaded. Linked
  banks stay where the user keeps them; only their path is recorded.
- **Format:** `{ "version": 1, "entries": [Entry] }`, written atomically (temp file and rename).
  An `Entry` has: `id` (slug, unique), `name`, `family` (piano, mallets, organ, ...), `format`
  (`sf2` | `sfz` | `wav_folder`), `file` (the bank's main file or folder, relative to its folder),
  `origin` (`downloaded` | `linked`, with the linked path), `source` (url, optional `sha256`,
  optional `size`, archive kind), `licence` (`id`, `name`, `url`), `attribution`, `size_bytes`,
  `sha256` of the main file once present, `notes`.
- **Catalog:** the studio ships a small catalog of vetted sets (`catalog.json`, compiled in:
  no sample data in git). Catalog entries show in the library as *available* until downloaded,
  when they become `downloaded` entries of `library.json`. The catalog only lists sets whose
  licence was read at its source page and allows redistribution (CC0, CC-BY).
- **Licences travel with the bank.** Every entry has a licence and attribution text. A licence is
  *redistributable* only if its id is on a short allow-list (CC0-1.0, CC-BY-3.0/4.0, CC-BY-SA,
  MIT, public domain). An entry whose licence is not redistributable can be *linked* from disk but
  is never downloaded, and a catalog never lists one.
- **Linking, not copying:** a project or track points at an entry by id. `soundbank:<id>[/<path>]`
  is a path scheme the multisampler resolves through the library (`studio_synths::bankref`), so
  the same bank is shared and moving the data dir does not break a project.

## Downloads

Explicit only: nothing downloads until the UI user or an agent asks for that entry.

- https only (plain http only to loopback, for tests); redirects stay on https.
- The entry's licence must be redistributable.
- Size is capped (declared size, else 2 GiB); the stream is cut when it exceeds the cap. A
  `sha256` is verified when the entry has one (a mismatch deletes the download).
- Written to `<id>.part` inside the data dir and renamed on success. Archives (`zip`, `tar`,
  `tar.gz`, `tar.xz`) are unpacked into a fresh staging folder, then moved into place; every member
  is checked: no absolute paths, no `..`, no links, no device files, only inert file types (audio,
  `sf2`, `sfz`, text, licence and image files), bounded count and total size (zip-bomb guard).
  Nothing from an archive is ever executed.
- Runs on its own thread (`Downloads`), never the audio thread; progress is polled.

## Project links

`Project.soundbanks: Vec<SoundbankLink>`, edited only by commands `LinkSoundbank` (add or update
by id) and `UnlinkSoundbank`. A link carries what is needed to find the bank again on another
machine: id, name, format, file, source url, sha256, size, licence and attribution. A device uses
the bank through its data (`sf2` / `sfz` / `folder` = `soundbank:<id>/<file>`).
`assign_soundbank` is one batch: link, point the multisampler at the bank, pick the preset.

**Missing banks:** `status` compares every link with the library: `ok`, `missing` (entry or file
gone), `changed` (size differs). A missing bank says so (MCP `soundbank_status`, `GET
/api/soundbanks/status`, a banner in the Soundbanks panel) and `can_fetch` tells whether
the source allows downloading it again; "Fetch again" downloads it from the link's source.

**Credits:** `credits(project)` lists name, licence and attribution of every linked bank; the
`render_and_analyze` / `render` result and `soundbank_credits` carry it.

## Plugin

`studio-soundbank-plugin` builds one shared library that exports **CLAP** and **VST3** (the CLAP
entry and the VST3 factory share one core, `Core`). It plays banks through the same
`synth.multisampler` the studio uses (no second loader).

- Parameters (so any host's generic UI browses): `Bank` (stepped, labelled with the library
  entry's name), `Program` (stepped, the bank's presets), `Licence` (read-only, labelled with the
  licence of the selected bank), `Fetch` (a trigger that downloads the selected bank when it is
  not on disk), `Gain`.
- State: bank id and program (JSON), so a host project restores them.
- Loading, decoding and downloading run on a worker thread; `process` never allocates, locks or
  blocks: a finished instrument is handed over through a lock-free slot.
- It reads the same `library.json` as the studio (`NERVESS_DATA_DIR`, else the studio's default
  data dir), so banks linked or downloaded in the studio show in any DAW.

## Formats in the first version

SF2 (presets by index, `bank:program` or name), SFZ (regions, velocity layers, round robins,
loops, as the multisampler reads them) and WAV/FLAC folders (auto-mapped). Archives: zip, tar,
tar.gz, tar.xz. 7z archives are not unpacked (the catalog prefers the other packagings).

## Tests

Library (add, link, search, persistence, licence rules), downloader (path escape, size cap, hash
mismatch, bad scheme, bomb guard, explicit download), loader (a generated tiny SF2 and SFZ), the
commands (undo), the plugin (loads, plays through the studio's own host, repeatable render).
