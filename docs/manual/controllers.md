# Hardware controllers

Plug in a MIDI keyboard, pad controller, fader box or control surface, connect its port in the
**Controllers** tab (or the Input tab), and the studio picks a *controller script* for it by the
port's name. A script says what the controller's knobs, faders, pads and buttons send; the
studio decides what they do:

| Control | What it does |
| --- | --- |
| Knobs | The **focused device** (the one selected in the rack or mixer), a page of its parameters at a time. With nothing focused: the pan of the banked tracks. |
| Faders | The volumes of the current bank of tracks. A ninth fader is the master. |
| Solo / mute / arm / select rows | The banked tracks. Select focuses the track's first device. |
| Pads | Their notes on the drum device: the focused track's if it is a drum machine, else the first drum track. |
| Buttons | Play, stop, record, loop, metronome, undo/redo, markers, rewind/forward a bar; track, device, page and bank navigation. |

Keys, pitch bend, the mod wheel and sustain always play as usual. **MIDI learn wins**: a CC you
learned does what you mapped it to, whatever the script says. A whole knob sweep is one undo step.

## Built-in scripts

Generic MIDI keyboard (knobs on CC 21-28, used for any port no other script recognises), Akai
MPK mini, Arturia MiniLab and KeyLab, Novation Launchkey, Korg nanoKONTROL2, M-Audio Oxygen,
Mackie Control (and MCU modes: X-Touch, Platform M, KeyLab's DAW port), Mackie Control
Extender, Mackie HUI. Each script's notes (shown in the Controllers tab) say which factory
preset or mode it expects.

A port can be given another script, or none (plain MIDI), by hand in the Controllers tab,
`POST /api/io/controllers/assign {port, script}` or the MCP tool `assign_controller`.

## Soft takeover

Knobs and faders that do not move by themselves can sit somewhere other than the value they
now control (after a page change, or when the mouse moved it). By default they **pick up**: turning
does nothing until the knob passes the value, then it follows (the Controllers tab shows which
knobs are following). **Scale** moves the value proportionally towards the end you turn to;
**jump** sets it straight away (the default for motorised faders). Choose per controller with
`POST /api/io/controllers/takeover {port, mode}`.

## Velocity

Each controller can have its own velocity curve: linear, soft (light playing comes out louder),
hard, or fixed at one velocity. Set it in the script (`"velocity"`) or per controller in the
Controllers tab / `POST /api/io/controllers/velocity {port, curve}`.

## Feedback

Controllers with LEDs light their transport and strip buttons; motorised faders follow the
track volumes; Mackie Control and HUI surfaces get fader positions, V-pot rings and scribble
strips (track names, pan or parameter names). Feedback goes to the output port with the input's
name (or "In" swapped for "Out").

## Mackie Control and HUI

Faders (touch-sensitive, 14-bit) work the bank, V-pots pan or, in **Plugin** mode (HUI: press
Pan), turn the focused device's parameters; bank/channel buttons move the bank, up/down the
track, left/right the page, the jog wheel nudges the playhead. An extender works the next eight
tracks and, in Plugin mode, the next page.

## Writing a script

Scripts are JSON. Put your own in `<data>/controllers/*.json` (or save one from the
Controllers tab, `POST /api/io/controllers/scripts {script}`); one with a built-in's `id`
replaces it. Channels are 1-16 as printed on hardware; any channel when left out.

```json
{
  "id": "me.box",
  "name": "My box",
  "vendor": "Me",
  "notes": "Factory preset 1.",
  "match": ["My Box"],
  "exclude": ["DAW"],
  "knobs": { "cc": [70, 71, 72, 73, 74, 75, 76, 77], "mode": "relative_twos" },
  "faders": { "cc": [12, 13, 14, 15], "channel": 1 },
  "pads": { "notes": [36, 37, 38, 39], "channel": 10 },
  "mute": { "cc": [48, 49, 50, 51] },
  "buttons": { "play": { "cc": 115 }, "stop": { "note": 93 } },
  "leds": true,
  "motorized": false,
  "velocity": "soft"
}
```

- `match`: port-name patterns; every word of a pattern must appear in the name (ignoring case).
  The longest matching pattern among all scripts wins. `exclude`: words that rule a port out.
- Knob modes: `absolute` (default), `relative_offset` (64 = no change), `relative_twos`
  (1 = +1, 127 = -1), `relative_signed` (bit 6 is the sign).
- Rows: `knobs`, `faders`, `solo`, `mute`, `arm`, `select`. Buttons: `play`, `stop`,
  `record`, `loop`, `rewind`, `forward`, `metronome`, `undo`, `redo`, `track_prev`,
  `track_next`, `device_prev`, `device_next`, `page_prev`, `page_next`, `bank_prev`,
  `bank_next`, `marker_set`, `marker_prev`, `marker_next`.
- `protocol`: `midi` (default), `mackie` or `hui` (then the rows are not used);
  `strip_offset`: 8 for a Mackie extender.

A script that claims the same message twice, or a number outside 0-127, is refused with the
reason.
