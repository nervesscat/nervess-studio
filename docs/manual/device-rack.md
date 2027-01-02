# Device rack

The instrument and effect chain of one track, or of the master bus, as a row of device cards.
F6 (or Alt+3) shows it. Selecting a track anywhere shows its chain; clicking an instrument or
insert in the playlist or mixer opens that device here.

## Header

- The track menu chooses whose chain is shown: any track, or **Master** (effects only).
- A colour chip shows the track colour.

## The chain

- Instrument tracks start with the instrument card, or a **+ Instrument** slot when there is
  none. Audio tracks and the master have effects only.
- Effects follow in signal order. **+ Effect** (a searchable list) appends one.
- Drag an effect card by its header onto the left or right half of another card to reorder;
  or use the ‹ › move buttons.
- A chain longer than the rack shows its devices by name over the cards: click one to go there. The
  wheel runs along the chain too.
- Delete / Backspace (rack focused) removes the selected device.

## A device card

Header, left to right:

| Control | What it does |
| --- | --- |
| Power | Bypass / enable the device. |
| Fold | Collapse / expand the card. |
| Name | Hover for the device's description. |
| ⇄ (instruments) | Replace the instrument with another kind. |
| ‹ preset menu › | Step to the previous / next preset, or pick one: the ones you saved are on top. The menu shows the preset the current settings match, if any. |
| Randomise | Random settings (output levels are kept). |
| Copy / Paste settings | Paste works on a device of the same kind. |
| Move left / right | Reorder effects. |
| Face / knobs | Switch between the device's editor face and plain knob rows (remembered per device kind in this browser). |
| Reset | All parameters to their defaults. |
| Remove | Remove the device. |

Body: every parameter the device describes, grouped as the device groups them. Continuous
parameters are knobs, on/off parameters toggles, choices menus. Knob gestures are on the
[transport page](transport.md#knobs-faders-and-number-fields). Applying a preset, randomising,
pasting and resetting each change many parameters as one undo step. A device with more than 24
parameters has a box to filter them by name.

### Faces

Some instruments get an editor face instead of knob rows, built from their own parameters:

- **Panel**: a hardware-style front panel (one section per parameter group, sliders, switch
  buttons, an envelope drawn over each ADSR section), coloured after the instrument it is
  styled on. Used by Poly, Strings (Juno look), Mono (Moog look), Prophet, and the chip synths
  (Chip, Game Boy, SID).
- **FM**: an operator algorithm diagram plus per-operator sections, for devices with operator
  groups and an *Algorithm* choice (such as FM4).
- **Zones**: the Sampler's and Multisampler's map of samples, keys across and velocity up. Drop
  samples on a key (Alt: the sample fills the free keys around it), click a zone for its
  settings, and drag its edges to change the keys and velocities it plays.

A panel or a set of knob groups too long for the rack goes on more lines when the rack is tall
enough: drag the rack's upper edge, or use the Sound workspace.

Envelope curves can be dragged directly: drag a handle (Shift: fine), or focus it and use the
arrows; double-click a handle to reset it.

A plugin that is not installed here says so on its card, and is marked ⚠ in the playlist and the
mixer: an instrument is then silent, an effect passes the sound through. Its settings stay in the
song, under **Stored settings**. Devices that keep text values (such as a sample path) show them as
text fields.

For each built-in device's parameters and presets, see [Instruments and effects](devices/README.md).

## Sound macros

Each card has a strip of eight macros under its header: Bright, Dark, Warm, Punch, Wide, Space,
Dirt and Soft. They move the device's own parameters along a musical mapping, as one undoable
step. Click applies one step, Shift-click half a step, and Alt-click goes the other way. Dragging a macro up or
down chooses how much and previews what would move, then applies on release. A thin bar under
each button shows where the device sits along that word. A greyed-out macro means nothing on
the device responds to it.

The rack's title has the same macros for the whole chain, plus a box where you type a phrase
such as "a bit warmer and wider". See [Sound macros](macros.md).
