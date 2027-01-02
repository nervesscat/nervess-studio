# Sample browser and library

The browser's **Samples** tab (beside **Devices**; the studio remembers which one you use)
finds sounds on disk: the built-in library, the samples you imported, and folders of your own.
It reads tempo and key for you, previews in time with the project, and puts what you pick on
the playlist, into a sampler, or onto a drum pad.

## The built-in library

On first run the studio renders a library from its own instruments and effects into
`<data>/library`, as 24-bit FLAC (a few seconds of work; the status line counts it). Nothing in it
is third-party audio, so there is nothing to license. It holds:

- **Drum kits** (`Drums/`): 808 Classic, 808 Trap, 808 Boom Bap, Miami Bass, 909 House,
  909 Techno, 909 Garage, Industrial, Tight Breaks (from the drum machine), and 707 Dance,
  LM-1 Classic, Linn Funk, Lo-Fi Crunch, Gated 80s, Dungeon 4-Bit, Latin Perc (from the PCM
  drum machine). Files are numbered by drum sampler pad (`01 Kick`, `03 Snare`, `07 Closed
  Hat`, …), so each folder is a ready kit, and each kit is also a **user preset** of the drum
  sampler named `<kit> (Library)`.
- **Loops**: drum loops from 85 to 174 BPM (boom bap, lo-fi, funk, house, techno, garage,
  trap, drum & bass, jungle and more) and musical loops in keys (acid, 101 and Juno bass, Detroit
  stabs, arps, pads, keys, Reese and growl bass). Every loop is a whole number of bars and
  repeats seamlessly.
- **One-shots**: bass, stabs, keys, leads and pads rooted on C.
- **Risers, impacts and FX**: noise, saw and hoover risers, a downlifter, booms, a reverse
  crash, a sub drop, sweeps, zaps and chip-game sounds.

## Places

The tabs along the top are places: **Library**, **Imported** (WAVs and FLACs you brought into
the studio) and your own folders. **+** adds a folder by path (`~` works); right-click a place to
remove it (its files stay on disk). **★** lists favourites, **⟲** the files you used recently.

The studio indexes places on a background thread and keeps the result in
`<data>/browser/index.json`, so the next start is instant. It notices files added, removed or
renamed within a couple of seconds, and sweeps for edited files every few minutes. WAV, FLAC and
MIDI files are indexed.

## Finding a sound

- **Search** matches every word against names, folders, tags, category and key.
- **Tags**: the strip under the filters holds the most used tags; click to require one. Tags
  come from names and folders (`bd` → kick, `hh` → hat, `conga` → percussion…), from the library
  itself, and from you: right-click → **Edit tags…** (or **T**). Your tags are kept in
  `<data>/browser/user_tags.json`.
- **Filters**: loops or one-shots, and a key.
- The search, the filters and the columns also work in **⟲** and in *Sounds like*, which otherwise keep
  their own order (latest first, closest first).
- **Columns**: BPM, key and length, read from the file name when it says (`Beat 128 BPM Am`),
  else measured: tempo from the onsets (snapped to whole bars for loops), key from the pitch
  content when the sound is clearly tonal. Click a header to sort.
- **Find similar sounds** (right-click, or **S**) lists the files closest in character
  (brightness, attack, sustain), length, loop or one-shot, tempo and tags.

## Previewing

Click a row to hear it (**Auto** previews as you move with the arrow keys; **Space** plays or
stops, **Esc** stops). The waveform below the list shows how far the preview has played.

- **Sync** time-stretches loops to the project tempo with their pitch kept (at half or double
  time when that is closer). While the transport plays, a synced loop starts on the next bar.
- **Key** repitches keyed samples to the key you pick (one-shots, or loops when Sync is off).
- MIDI files preview through the default instruments.

## Using a sound

- **Double-click** or **Enter**: place at the playhead, on the selected audio track or a new
  one. **Drag** onto the playlist to choose the lane and position. A MIDI file becomes tracks.
- **Drag onto a sampler** in the device rack to make it the sampler's sample, or onto a **drum
  sampler pad** (or the card: the pad its name suggests).
- **Right-click a sample** → load into the selected sampler or drum pad, favourite, copy its path.
- **Right-click a folder** → load it as the selected drum sampler's kit (or a new drum sampler
  track), or into a sampler as note-named zones (`piano_C4.wav`, …).

Audio is copied into `<data>/samples` before it is used, so a project keeps working if the
original moves. Every placement and load is one undoable step.

## Agents

Agents use the same browser through MCP: [`search_samples`](mcp/search_samples.md),
[`preview_sample`](mcp/preview_sample.md), [`place_sample`](mcp/place_sample.md),
[`similar_samples`](mcp/similar_samples.md), [`tag_sample`](mcp/tag_sample.md) and
[`load_kit`](mcp/load_kit.md) and [`sample_places`](mcp/sample_places.md).

## HTTP

`/api/browser/status`, `places` (`POST` to add, `places/remove`), `search`, `tags`,
`user-tags`, `similar`, `favourite`, `recent`, `thumb`, `audio` (a file as WAV for previews) and
`rescan`; see `crates/studio-server/src/routes/browser.rs`.
