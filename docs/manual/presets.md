# Presets

The preset browser: device presets (each device's factory presets and the ones you saved),
whole-track chains and project templates, with search, filters and favourites. Alt+4 shows it
in the editor area (the **Presets** tab); pressing Alt+4 again while it is shown hides the area.

## The bar

| Control | What it does |
| --- | --- |
| **Devices** / **Chains** / **Templates** | Which kind of preset is listed. Switching clears the category filter and the selection. |
| Search (*Search name, tags*) | Every word must appear in the name or a tag (for device presets also the device name; for chains the instrument; for templates the genre and description). Esc clears it. |
| Device menu (Devices only) | **All devices**, **Selected: …** (the kind of the device presets would apply to), or any device kind. |
| Category menu | **All categories** / a category. On Templates it is the genre (**All genres**); templates without one are under **My templates**. |
| **★** | Favourites only. |
| Count | How many rows match. |

If the studio cannot list your saved presets, chains or templates, a line under the bar says so;
factory presets still show.

## The list

- Click a row to select it; double-click to apply it (on Templates: start a new project from it).
- **☆ / ★** on each row marks or unmarks a favourite. Factory presets, chains and templates can
  all be favourites.
- A **user** badge marks presets and templates you saved. Their rows have **✎** (rename) and
  **✕** (delete, after a confirmation; it cannot be undone). Every chain is yours, so every chain
  row has both. Factory presets and built-in templates cannot be renamed or deleted.
- Device rows show the preset, its device, your category and its tags; chain rows the
  instrument and how many effects (`FM4 + 3 fx`); templates are grouped under their genre, with
  the description (hover for all of it).

## The footer

**Devices.** The target reads **→ *name* *device*** : the device selected anywhere (an
instrument or insert in the playlist, mixer or [rack](device-rack.md)), else the selected
track's instrument; otherwise *Select a device or track*. A preset applies only to a device of
its own kind (the button's tooltip says which to select).

| Button | What it does |
| --- | --- |
| **Apply** | Loads the selected preset into the target. |
| **Audition** | Applies it, plays middle C on the target's track for a moment, and renders two bars (from the loop start, else the playhead) to show the result's peak and RMS. A strip then reads *Auditioning **name*** with the levels: **Keep** closes it; **Revert** undoes the preset, but only while nothing else changed since (otherwise it says so: use Undo). |
| **Save device…** | Saves the target's current settings as a preset: name, category, tags (comma separated), and whether to replace a preset of the same name. |

**Chains.** The target is the selected track (**→ *track***). **Apply** puts the chain on it:
its effects replace the track's effects and, on an instrument track, its instrument replaces
the instrument. **Save track chain…** saves the track's instrument and effects (not its volume,
pan or clips).

**Templates.** **New from template** replaces the open project with a new one from the
template, after a confirmation (the studio autosaves the open project first if it has unsaved
changes; see [Files](files.md)). **Save project as template…** saves the open project's tracks,
devices, mix and tempo, with a genre, description and tags; tick *Keep the clips* to keep the
clips too.

Save and rename dialogs: Enter submits, Esc or **Cancel** closes. The panel registers no keys
of its own beyond these; Alt+4 is global (see [Keyboard shortcuts](shortcuts.md)).

## Imported SoundFont presets

Loading a SoundFont into a Multisampler copies it into the studio's soundbank library and adds
each of its presets here as a user preset, named after the file and the preset, for example
`Pokemon DPP – Ocarina` from `Pokemon_DPP.sf2`. They appear with the other user presets (the
**user** badge) and apply like any device preset: the Multisampler gets that SoundFont and preset
in one undo step. Loading the same file again reuses its copy and presets; removing the bank from the soundbank
library removes its imported presets too. See
[Soundbanks](../developer/soundbanks.md#imported-soundfonts).

## Commands, undo and the log

- Applying a device preset or a chain is one undo step, and lands in the [action log](action-log.md)
  with a `preset_load` or `chain_load` event. An audition is also logged as `preset_audition`.
- Starting from a template loads a new project (logged as `template_new`); it is not an undo
  step and clears the undo history.
- Saving, renaming, deleting and favouriting change files in the data dir, not the project, so
  they are not undoable. The presets you load (their `preset_load` events) feed the taste
  profile agents read.

The device rack's preset menu (‹ menu ›) steps through the same device's factory presets in
place; see [Device rack](device-rack.md).

## What an agent sees

Agents use the same presets through MCP:

- Factory presets: [`list_presets`](mcp/list_presets.md), [`apply_preset`](mcp/apply_preset.md).
- Your presets: [`list_user_presets`](mcp/list_user_presets.md), [`save_preset`](mcp/save_preset.md),
  [`apply_user_preset`](mcp/apply_user_preset.md), [`rename_preset`](mcp/rename_preset.md),
  [`delete_preset`](mcp/delete_preset.md), [`favourite_preset`](mcp/favourite_preset.md).
- Chains: [`list_chain_presets`](mcp/list_chain_presets.md), [`save_chain_preset`](mcp/save_chain_preset.md),
  [`apply_chain_preset`](mcp/apply_chain_preset.md).
- Templates: [`list_templates`](mcp/list_templates.md), [`save_template`](mcp/save_template.md),
  [`new_from_template`](mcp/new_from_template.md).

An agent's apply is one undo step like yours, so it shows in the [Agent panel](agent-panel.md)
for you to accept or reject.
