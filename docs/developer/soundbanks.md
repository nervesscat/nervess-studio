# Soundbanks: the library and the soundbank plugin

Sampled instruments (SoundFont `.sf2`, `.sfz` with its samples, a folder of WAVs) are large,
shared between projects, and carry a licence the user must be able to see. This document is the
design of the soundbank **library** (`studio-soundbank`), how projects **link** to it, and the
**soundbank plugin** (`studio-soundbank-plugin`, CLAP and VST3).

## Library

- **Where:** `<data>/soundbanks/library.json` (one file per user, not per project: banks are big
  and shared) plus `<data>/soundbanks/banks/<id>/` for the banks the studio downloaded or copied
  in. Linked banks stay where the user keeps them; only their path is recorded.
- **Format:** `{ "version": 1, "entries": [Entry] }`, written atomically (temp file and rename).
  An `Entry` has: `id` (slug, unique), `name`, `family` (piano, mallets, organ, ...), `format`
  (`sf2` | `sfz` | `wav_folder`), `file` (the bank's main file or folder, relative to its folder),
  `origin` (`downloaded` | `linked`, with the linked path), `source` (url, optional `sha256`,
  optional `size`, archive kind), `licence` (`id`, `name`, `url`), `attribution`, `size_bytes`,
  `sha256` of the main file once present, `notes`.
- **Catalog:** the studio ships a small catalog of vetted sets (`catalog.json`, compiled in:
  no sample data in git). Catalog entries show in the library as *available* until downloaded,
  when they become `downloaded` entries of `library.json`. The catalog only lists sets whose
  licence was read at its source page (and in the bank's own readme) and allows redistribution:
  today 17 entries (16 sets) across piano, strings, winds, brass, guitar, drums, mallets and organ
  (CC0, plus CC-BY for Salamander and MuldjordKit), listed with their sources, sizes, what was
  rejected and why in [sample-sources.md](sample-sources.md). Each entry pins the download's SHA-256 and size.
  Rejected on purpose: GeneralUser GS (its licence says it cannot vouch for the origin of every
  sample), and SoundFonts over about 150 MB (the multisampler decodes a whole SoundFont into
  memory: 5 GB for the Salamander one, which is offered as SFZ, and for the MuldjordKit one).
- **Bundled sets.** Seven small catalog sets (about 30 MB: `bundle::STARTER_IDS`) ship inside the
  app. A release or package build runs `bundle-banks`, which fetches them with the same checked
  download (pinned URL, SHA-256, size cap, safe unpacking) into `build/soundbanks/<id>/`, with a
  `NOTICE.txt` (licence, credit, source) and a `bundled.json` marker per set and one
  `ATTRIBUTIONS.txt`; the sets' own licence files stay in their folders. A hash mismatch fails the
  build; offline, the tool warns and the build ships without them. The folder is a Tauri
  resource (`soundbanks/`) of the desktop bundles and the Arch package, is found next to the
  executable or in `../lib/nervess-studio/soundbanks` by the headless server, and is embedded
  in the single binary (`embed-banks`, unpacked once into `<data>/soundbanks/bundled`).
  `Library` lists a set found there as `Origin::Bundled` (state `downloaded`, `bundled: true` in
  the tools' JSON): resolved in place with no network, never stored in `library.json`, not
  removable or downloadable again; a copy the user downloaded themselves takes precedence.
- **Licences travel with the bank.** Every entry has a licence and attribution text. A licence is
  *redistributable* only if its id is on a short allow-list (CC0-1.0, CC-BY-3.0/4.0, CC-BY-SA,
  MIT, public domain). An entry whose licence is not redistributable can be *linked* from disk but
  is never downloaded, and a catalog never lists one.
- **Linking, not copying, for the user's own banks:** a project or track points at an entry by
  id. `soundbank:<id>[/<path>]` is a path scheme the multisampler resolves through the library
  (`studio_synths::bankref`), so the same bank is shared and moving the data dir does not break a
  project. `add_soundbank path=` records a bank where the user keeps it; nothing is copied.

## Imported SoundFonts

Loading an `.sf2` into a multisampler (a drop or path in the device rack,
`POST /api/soundfonts/library`, or the MCP `load_multisample`) copies it into the library:
`<data>/soundbanks/banks/<id>/<file>`, an `Origin::Downloaded` entry with its file name, size and
SHA-256. The copy lands through a staging folder; the file is parsed and its preset selector (when
given) checked first, and a source file name with a backslash or null byte is refused before any
write, so a failed import leaves neither an entry nor a partial folder. The original is never moved
or changed; the device stores `soundbank:<id>/<file>`, so deleting or renaming the original does not
stop playback.

- **Once per content:** an import whose SHA-256 matches an on-disk SoundFont copy in the library
  reuses that entry and its file. Filename alone never dedupes: a different file with the same
  name gets a free id (`pokemon-dpp-2`) and a distinguishable display name (`Pokemon DPP 2`).
- **Presets follow:** every preset of the SoundFont becomes a `synth.multisampler` user preset
  (see [Presets](../manual/presets.md)), named `<Bank name> – <Preset>` with the bank name from
  the file stem (`Pokemon_DPP.sf2` → `Pokemon DPP – Ocarina`). Repeated preset names in one file
  carry their `bank:program`; a name an existing preset already uses gets a deterministic numeric
  suffix. Re-importing the same content reuses the presets and never overwrites another one.
- **Apply:** picking such a preset sets the device's `sf2` to the library reference and its
  `sf2_preset` to the preset's `bank:program`, clearing the other format keys, and links the bank
  to the project — one undo step. A preset whose entry or copy is gone is refused before the
  project changes and left out of the preset lists.
- **Removing:** `remove_soundbank` deletes the copy folder and the SoundFont's imported presets.
  A later import of different content under the same file name can reuse the id, so it starts with
  only its own presets (and updates a project link to the new copy); any project that linked the
  removed bank reports it missing.

## Downloads

Explicit only: nothing downloads until the UI user or an agent asks for that entry.

- https only (plain http only to loopback, for tests); redirects are followed by hand, checked at every hop and only ever lead to https (a download that began at loopback http, a local test server, may stay there). The body timeout is three hours, for a big bank on a slow link; a server has 60 s to start answering (30 s to take the request), so a silent one cannot hold a download or a discovery run.
- `Fetch` in the plugin and "Get" in the UI only fetch a bank that is not on disk. Inside the studio `download_soundbank` waits at most 2 s (the studio is locked meanwhile): follow it with `soundbank_status`.
- The entry's licence must be redistributable.
- Size is capped (declared size, else 2 GiB); the stream is cut when it exceeds the cap. A
  `sha256` is verified when the entry has one (a mismatch deletes the download).
- Written to `download.part` in a staging folder (`banks/.staging-<id>-<pid>/`) inside the data dir; the finished bank is moved into `banks/<id>` only after every check passed, and the staging folder is always removed. Archives (`zip`, `tar`,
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
gone), `changed` (the file's SHA-256 differs from the link's, checked only on request: it hashes the file). A missing bank says so (MCP `soundbank_status`, `GET
/api/soundbanks/status`, a banner in the Soundbanks panel) and `can_fetch` tells whether
the source allows downloading it again; "Fetch again" downloads it from the link's source.

**Credits:** `credits(project)` lists name, licence and attribution of every linked bank; the
`render_and_analyze` / `render` result and `soundbank_credits` carry it.

## Plugin

`studio-soundbank-plugin` builds one shared library that exports **CLAP** (`clap_entry`, id
`nervess.soundbank`) and **VST3** (`GetPluginFactory`, one component that is its own edit
controller). Both are thin: `Core` (parameters, library, selection, state, a worker thread) and
`Engine` (the audio thread's half) are shared. It plays banks through the same
`synth.multisampler` the studio uses, so there is no second loader. The VST3 layout of this
object follows the `vst3` crate's `gain` example (MIT / Apache-2.0).

- **Parameters**, so any host's generic UI browses: `Bank` (0 = the saved bank, `n` = the n-th
  entry of the library sorted by id, without the discovered candidates that are only a link to
  their source; past 128 entries the banks on this machine come first; its value text is "Name · LICENCE", with "(not downloaded)"
  when it is not on disk), `Program` (0 = saved, `n` = the n-th preset), `Fetch` (a trigger that
  downloads the selected bank when it is not on disk), then every parameter of the multisampler
  from its own `DeviceInfo`. A host that sends all defaults when it loads the plugin (Bank 0)
  changes nothing: only a non-zero value it moves selects a bank.
- **State** (JSON): bank id, the project link (source URL, hash, licence, attribution), preset,
  parameter values. A machine whose library lacks the bank rebuilds an entry from the link, so
  `Fetch` downloads it again.
- **Threads:** activation builds the selected bank on the calling thread (so an offline render
  needs no waiting and is repeatable); later changes (a moved `Bank`, `Fetch`) are built on a
  worker. `process` never allocates, locks or blocks: a finished instrument arrives through a
  lock-free queue, the one it replaces goes back through another to be dropped on the worker.
- **Where the library is:** `NERVESS_DATA_DIR`, else the studio's default data dir
  (`studio_soundbank::default_data_dir`). Set the variable when the studio runs with `--data`.
- **Not in the first version:** an editor window (hosts show the parameters; the studio's
  Soundbanks tab is the browser), the pitch wheel and mod wheel in the VST3 build (CLAP takes
  MIDI).

## Discovery (the scraper)

`studio_soundbank::scrape` finds free and open-source soundbanks on public sources and adds them
to the library as **candidates**. It never downloads a bank: downloading stays the explicit,
per-bank step above. Run it from the Soundbanks tab (**Find free banks**), the MCP tool
`discover_soundbanks` (`soundbank_sources` lists the sources and what each run found) or
`nervess soundbanks discover [--source ID] [--force]` (also `nervess soundbanks sources|list`).

- **Sources are adapters** (`scrape/sources/<name>.rs`, one line in `sources::all`): `seeds()` names
  the pages a run starts from, `parse(url, body)` reads one page into candidates and further pages
  of the same site, `max_pages()` bounds a run. Shipped: **FreePats** (the instrument pages state
  their licence; direct SFZ/SF2 archives), the **SFZ Instruments** catalogue (a licence per row;
  links to each instrument's page, paid products left out), **Musical Artifacts** (its JSON API,
  a licence field per artifact; its file host answers automated clients with a Cloudflare challenge
  (403) which is not worked around, so these are links to the artifact's page, never downloads). archive.org and GitHub were left out for now: archive.org's search is
  keyword-based with no field for "a soundbank", GitHub's terms and rate limits ask for tokens.
- **Behaviour** (`scrape/client.rs`): the generic client name `nervess-studio-soundbanks`; each
  host's robots.txt is read first (a missing one allows, an unreadable one forbids; the group for
  this client, else `*`; longest rule wins) and obeyed; a redirect is held to the same rules: it is followed only within the site and to a path its robots.txt allows; at least 2 s between requests to one host,
  or its `Crawl-delay` when longer (up to 30 s; Musical Artifacts asks for 5); pages are capped at
  4 MiB, https only, public addresses only, redirects only to https; pages are cached in
  `<data>/soundbanks/cache/` for a day (`force` / the CLI's `--force`: an hour), so a second run
  within the day does not touch any site. A full run is about 55 pages: FreePats 40 and SFZ
  Instruments 17 (2 s apart) and Musical Artifacts 6 (5 s apart), about 3 minutes the first time.
- **Licences are classified, not trusted** (`scrape/licence.rs`): the adapter hands over the lines
  of the page that state a licence; the classifier sorts them into `open` (CC0 / public domain,
  CC-BY, CC-BY-SA, MIT-style), `restricted` (non-commercial, no derivatives, no redistribution,
  copyleft, paid) or `unclear` (nothing found, or non-standard terms). Any restriction found beats
  an open line elsewhere on the page. The class and its **evidence** (the page and the line) are
  stored on the entry (`discovery`). Only an `open` candidate with a direct link in a format the
  studio unpacks and loads (and, for a SoundFont, small enough to be decoded into memory whole:
  150 MB) gets a `source`, and so can be downloaded; everything else is a link to
  the source's page ("get it from the source") that `download_soundbank` refuses.
- **Re-runs do not duplicate:** a candidate's id is `<source>-<key>` (the key is stable: a file name
  without its version date, an artifact id, a page address). The same bank found again is the same
  entry (`unchanged`); a changed page updates it (`updated`, keeping when it was first found); a
  bank the user downloaded or linked is left alone; one whose download is already in the shipped
  catalog is skipped; one the user removed (**Dismiss**) stays removed; what a source no longer
  lists goes, but only after a complete reading (a page that failed, or a source that answered
  nothing, removes nothing). A source that is down is reported and leaves the others and the
  library as they were.
- **What comes from a page is cleaned:** control characters are dropped, lengths are capped, a link
  that is not http(s) is dropped (it is shown and opened), a download link must pass the same URL
  check as any download.
- **Runs in the background** (`Scrapes`, like `Downloads`): the studio never holds its lock for a
  run; the status (`GET /api/soundbanks/status`, `discovery`) reports progress; the last report
  of each source is kept in `<data>/soundbanks/discovery.json`.
- **Tests** run on saved copies of the pages (`scrape/fixtures/`, trimmed): adapters, classification,
  robots.txt, rate limit and cache (a fake HTTP layer), merging, re-runs. None reaches a network.

## Formats in the first version

SF2 (presets by index, `bank:program` or name), SFZ (regions, velocity layers, round robins,
loops, as the multisampler reads them) and WAV/FLAC folders (auto-mapped). Archives: zip, tar,
tar.gz, tar.xz, 7z (LZMA, LZMA2, Deflate and BZip2 members; the same safety rules as the rest).
SFZ regions that want a controller in a range (`locc` / `hicc`) are left out unless the
controller's start value (`set_ccN`, else 0) is inside it, and `<opcode>_onccN` is folded into the
opcode at that start value (several controllers on one opcode add up); a `sw_last` region is kept
only when it is the bank's `sw_default`.

## Tests

Library (add, link, search, persistence, licence rules), downloader (path escape, size cap, hash
mismatch, bad scheme, bomb guard, explicit download), loader (a generated tiny SF2 and SFZ), the
commands (undo), the plugin (loads, plays through the studio's own host, repeatable render).
