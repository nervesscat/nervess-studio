# Sound macros

Eight words change a sound without you needing to know which knobs to turn: **Brighter**,
**Darker**, **Warmer**, **Punchier**, **Wider**, **More space**, **Dirtier** and **Softer**.
Each built-in instrument and effect has its own mapping from each word to its parameters,
with musical limits. On a synth, "brighter" opens the filter and adds a little envelope
amount. On an FM synth it raises the modulators of the current algorithm. On a reverb,
"more space" raises the mix, decay and size. On a drum machine, "wider" spreads the pads'
pans. Hosted plugins and newer devices without a mapping get a generic one, read from their
parameter names and units.

Every macro is **one undoable step** and is logged in the action log like any other edit.

## In the device rack

- **On a device card**: the strip under the header. Click for one step, Shift-click for a
  nudge (half a step), Alt-click to go the other way, drag up or down to choose how much,
  Ctrl-click (Cmd-click) across the button to set where along the word the device should sit
  (left edge 0%, right edge 100%; the thin bar shows where it is now). A word that nothing on the device
  responds to is greyed out (a mono synth has no "Wider"). The status line says what moved:
  `Brighter: Cutoff 2.00 kHz → 3.20 kHz, Resonance 20% → 25%`.
- **On the whole chain**: the macros in the rack's title act on every enabled device of the
  track (or the master) at once.
- **In words**: type into the box in the title, e.g. `a bit warmer and wider` or
  `less dirty`, and press Enter.

### Degree words

| Word | Amount |
| --- | --- |
| a tiny bit | ¼ step |
| a bit, a little, slightly, a touch | ½ step |
| *(none)* | 1 step |
| much, very, a lot, way | 2 steps |
| less | the other way |

Join several with *and* or commas. Synonyms work too: *airy* / *crisp* (brighter),
*dull* / *muffled* (darker), *fatter* / *fuller* (warmer), *snappy* / *tight* (punchier),
*roomier* / *wetter* (more space), *gritty* / *crunchy* (dirtier),
*gentle* / *smooth* / *mellow* (softer). Some words go the other way of one that has no
opposite of its own: *drier* / *closer* (less space), *narrower* / *mono* (less wide),
*cleaner* (less dirty), *thinner* / *leaner* (less warm).

## Sends

On a whole track, **More space** (and *drier*) also moves the track's sends to return tracks
that hold a reverb or delay: 2 dB per step, between −40 and 0 dB, in the same undo step. A
track with no reverb of its own but a send to a reverb bus therefore still gets more space.

## Limits

Each move stops at the edge of a musical range: a filter won't open past about 16 kHz, a
reverb's mix stops near 60%, unison stops at four voices. A value you have already set past
that range is left alone. When every move has reached its limit, the status line says
*at the end of its range*. When nothing on the track responds to a word, add a device that
does: a reverb (`fx.plate`) for more space, `fx.ensemble` for width, `fx.drive` for dirt,
`fx.tape` for warmth.

## For agents

`apply_adjective` takes the same words and phrases on a device or a whole track (with
`children: true` on a group, its tracks too), `to` for an absolute position, and `listen` to
measure the change; `list_adjectives` shows what each word would move, `describe_sound` where a
track sits in words, and `macro_taste` which words the human keeps. The `tweak_sound` prompt
walks through it. See the
[MCP tool reference](mcp/README.md). Over HTTP: `GET /api/adjectives` and
`POST /api/adjective` (see `crates/studio-server/PROTOCOL.md`).
