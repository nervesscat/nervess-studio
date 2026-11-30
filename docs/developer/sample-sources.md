# Open sample sets: what was vetted, what the catalog offers

The built-in instruments are synths. For acoustic sounds (piano, strings, winds, brass, guitar,
drums, mallets and bells) the studio plays recorded sets through the multisampler. This page is
the written list behind the soundbank library's catalog (`crates/studio-soundbank/src/catalog.json`):
every set's licence was read **at its source** (the page, the repository's `LICENSE`, the bank's own
readme), and only sets that may be redistributed with the app and used in users' music without
limits are offered: CC0 / public domain, or permissive with attribution (CC-BY, MIT).

No sample data is in git. The catalog holds a name, a URL, a SHA-256, a size and the licence; a bank is
downloaded on request (`download_soundbank`, the Banks tab) into the data dir. Downloaded sets for
research and tests live outside the repo.

## In the catalog (17 entries, 16 sets: the xylophone is offered as SFZ and as SF2)

Sizes: the download, then on disk. "SR/bit" is what the sample files are, where the source says.

| Family | Set | Licence | Format | Size | Notes |
|---|---|---|---|---|---|
| Piano | Upright piano (Kawai), FreePats | CC0 | SFZ+FLAC (7z) | 33 MB / 34 MB | Zoom H1 in a living room, 2 velocity layers, loops in the bass. Warm, intimate, a little room noise. |
| Piano | Upright piano (Kawai), small | CC0 | SFZ+FLAC (7z) | 3.1 MB / 3.4 MB | Same instrument, fewer samples. The smallest real piano here. |
| Piano | Salamander Grand Piano V3 (FreePats packaging) | CC-BY 3.0 | SFZ+FLAC (tar.gz) | 742 MB / 1.2 GB | Yamaha C5, 48 kHz 24-bit, 16 velocity layers, release samples. The best piano; large. |
| Strings | Concert harp (VCSL, FreePats packaging) | CC0 | SFZ+FLAC (tar.gz) | 5.0 MB / 5.4 MB | 2 velocity layers, small room. |
| Strings | Double bass (Rubner 1958, D. Smolken, Karoryfer) | CC0 | SFZ (zip) | 265 MB / 288 MB | Arco, with noises; 24-bit. Quiet (peak about -30 dBFS): turn it up. |
| Winds | Clarinet (FreePats) | CC0 | SFZ+WAV (tar.xz) | 7.0 MB / 7.4 MB | One dynamic. |
| Winds | Tenor saxophone, small (VCSL, FreePats packaging) | CC0 | SFZ+FLAC (tar.gz) | 4.9 MB / 5.0 MB | Infinite sustain loops. |
| Brass | Tuba (Karoryfer War Tuba, solo poly) | CC0 | SFZ (zip) | 109 MB / 140 MB | Real tuba, polyphonic solo program, plays its default (staccato) articulation: the sampler does not follow the keyswitches or the amplitude controls, so both mic layers sound. |
| Guitar | Nylon-string classical guitar (FreePats) | CC0 | SFZ+FLAC (7z) | 4.7 MB / 5.3 MB | Noisy room cleaned with filters. |
| Guitar | Ukulele (tenor, FreePats) | CC0 | SFZ+FLAC (7z) | 2.4 MB / 2.5 MB | C4 to C6, plus a body tap and a chuck on B2 / C3. |
| Drums | MuldjordKit acoustic kit | CC-BY 4.0 | SFZ+FLAC (7z) | 165 MB / 168 MB | Kicks, snares, hats, rides, crashes, toms; velocity layers and random hits. Keys 48-66, not General MIDI. Loads in about 35 s and about 1.6 GB of memory. |
| Drums | Timpani (VCSL, FreePats packaging) | CC0 | SFZ+FLAC (7z) | 9.4 MB / 9.6 MB | Round robins. |
| Mallets | Xylophone, medium mallets (VCSL) | CC0 | SFZ+FLAC (tar.gz) and SF2 | 2.5 MB / 1.8 MB | 2 layers. |
| Mallets | Tubular bells (VCSL) | CC0 | SFZ+FLAC (7z) | 14 MB / 14 MB | Randomised layers. |
| Mallets | Kalimba | CC0 | SF2 (tar.xz) | 3.8 MB | Zoom H1 recordings. |
| Organ | Church organ (Aeolus) | CC0 | SF2 (tar.xz) | 13 MB | Recorded from an emulator. |

Attribution text for each is the `attribution` field of its entry; it is what a render's credits list
shows. CC0 entries carry a courtesy credit that nothing requires. CC-BY ones (Salamander, MuldjordKit)
must be credited.

Sources: FreePats <https://freepats.zenvoid.org> (each instrument page states its licence; the
packaging is by the project, the samples as credited); the Versilian Community Sample Library
<https://github.com/sgossner/VCSL> (CC0: "you can do whatever you want with these sounds, no royalties,
no credit"); Karoryfer Samples / SFZ Instruments <https://github.com/sfzinstruments> (a CC0 `LICENSE`
in each repository and in each release zip; the readmes say "royalty-free for all commercial and
non-commercial use").

## Proof: each set loads and plays in the multisampler

`cargo test -p studio-soundbank -- --ignored --nocapture real_sets_play_a_phrase` downloads a set
(from `SB_LOCAL`, a folder of archives, if it has the file), verifies its pinned hash, unpacks it,
loads it into the multisampler, renders a four-note phrase offline at 48 kHz and prints peak, rms,
clipped samples and the pitch it measured on each note. It fails on silence, clipping, or a pitch
more than 50 cents from the played key (a mapping a semitone off is 100; the detector is within a
few cents, and the worst of these sets, a tuba, is 34 off). Drums and bells have no single pitch and are only checked for sound. Results of
the last run are in the pull request.

## Chosen but not in the catalog

- **Karoryfer x bigcat cello** (CC0, 133 MB). Loads and sounds once the loader honours the
  controller start values (below), but it sounds an octave above the key played: its `A1` sample
  is mapped at key 33. Left out until there is a transposed program. The same maker's tuba and
  double bass map correctly.
- **MuldjordKit SoundFont** (219 MB unpacked): loading it takes 150 s and 5.5 GB of memory in the
  multisampler. The SFZ packaging is offered instead.

## Rejected, and why

| Set | Licence at the source | Why not |
|---|---|---|
| Salamander SF2 | CC-BY 3.0 | The multisampler decodes a whole SoundFont into memory: 5 GB. The SFZ is offered. |
| GeneralUser GS | its own licence | It says it cannot vouch for the origin of every sample (decided earlier). |
| Sonatina Symphonic Orchestra | Creative Commons Sampling Plus 1.0 | Sampling Plus lets samples be used in part or in whole in new works, but not redistributed unchanged as a set, and bars advertising use. Not "use in music without limits". |
| Virtual Playing Orchestra | A mix per instrument: CC BY-SA 3.0 / 4.0 (Westlund, No Budget Orchestra), Sampling Plus (Sonatina), CC0, Iowa | Mixed, with share-alike and Sampling Plus parts, and the author says a conflict resolves to the site's own licence. |
| Philharmonia sound samples | "Free to use ... must not be sold or made available as is (as samples or as a sampler instrument)" | Shipping or offering them as an instrument is exactly what it forbids. |
| University of Iowa MIS | "Freely available ... may be downloaded and used for any projects, without restrictions" | No licence text and no stated right to redistribute. A clear intent, but unclear terms, and the samples are single notes with no mapping. Ask the author before shipping. |
| FreePats steel-string guitar (FSS) | GPL 3 or later with a special exception | Copyleft; not permissive. |
| FreePats Kawai upright (2017 release) | GPL 3 or later with exception | Same. The CC0 2019 / 2022 Kawai upright is the one in the catalog. |
| FreePats YDP grand piano | CC-BY 3.0 | Fine to use, but an SF2 of 113 MB on disk from OLPC samples; the Kawai and Salamander cover pianos. Could be added. |
| Ixox Flute | CC-BY 4.0 (repository) | The samples come from a free VSTi's SoundFont whose own terms are not stated; unclear provenance. |
| Karoryfer Emilyguitar and other electric / bass banks | CC0 | Not acoustic. Fine to add for other families. |
| Sam's Sonor, SM Drums, DRS Kit, Naked Drums | CC-BY-SA 4.0 (Sam's Sonor), none stated (SM Drums), CC-BY 4.0 (the other two) | Share-alike, no stated licence, and 0.7 to 2.3 GB kits. MuldjordKit does the job at 165 MB. |

## Not gathered yet (candidates worth a look)

- **VSCO 2 Community Edition** (CC0): the orchestral sections (violin, viola, cello, bass, flute,
  oboe, horns, trumpets, trombones). The repository is large and has no single release archive,
  so it needs a repackaging step (per instrument) before a pinned catalog entry. This is the
  best gap-filler for solo-string and brass-section sounds.
- **VCSL** (CC0, 4 GB repository): the same, per instrument: violin, flute, trumpet, horn, marimba,
  vibraphone, glockenspiel and a long list of world percussion. FreePats already repackages some.
- **MuseScore General** (MIT, <https://ftp.osuosl.org/pub/musescore/soundfont/MuseScore_General/>):
  a complete General MIDI set. The SF2 is 208 MB (too big for the multisampler's load-it-all
  SoundFont reader) and the 36 MB SF3 needs an Ogg-in-SoundFont reader the studio does not have.
  FluidR3Mono GM (MIT) has the same shape. A good fallback once either exists.
- **FreePats others**: honky-tonk piano, glass, hang, accordion, recorder, ocarina, bagpipe
  (CC0 or CC-BY pages, 7z): add as needed; the catalog pins each in a few lines.

## Format and loader notes (what was needed to play them)

- **7z archives.** Most newer FreePats banks are `.7z`. The library now unpacks them (pure Rust
  `sevenz-rust2`, LZMA / LZMA2 / Deflate / BZip2): same rules as the other archives (inert file
  types only, no path escapes, no links, member and size caps; the headers' stated sizes are
  checked before decoding and the decoder's memory is capped).
- **SFZ controller start values.** Banks made for a hardware-style player (the Karoryfer ones) hang
  their layout on controllers: `locc107` / `hicc107` choose one-, four- or eight-voice maps and
  `ampeg_sustain_oncc103` sets the envelope, and `sw_last` picks an articulation. The loader now reads
  `set_ccN` from `<control>` (else 0), leaves out regions whose `locc` / `hicc` range excludes that
  value, folds `<opcode>_onccN` into the opcode at that value (several controllers on one opcode add
  up), and keeps a `sw_last` region only when it is the bank's `sw_default` (no default: all kept). Without this the tuba and cello stacked every map at once or
  decayed to nothing after the attack.
- **Memory.** SFZ+FLAC and WAV banks are decoded when loaded; the big ones cost real memory
  (the drum kit about 1.6 GB, 35 s). On the 4-core laptop prefer the small variants, and offer
  the large ones on request.

## Bundle or download

The recommendation is in the pull request. In short: bundle nothing large in the app; the catalog
already gives download-on-demand with pinned hashes. A small starter set of CC0 banks (about 30 MB:
the small upright piano, harp, clarinet, small tenor sax, nylon guitar, ukulele, xylophone) would
make a first launch sound acoustic without a download.
