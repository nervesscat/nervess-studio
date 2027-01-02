// docs/manual/shortcuts.md, written from the keymap (keymap.ts). keymapDoc.test.ts fails when the
// page is stale; `UPDATE_DOCS=1 pnpm vitest run src/shortcuts/keymapDoc.test.ts` rewrites it.

import { GLOBAL } from "./registry";
import { KEYMAP, type KeyDef, type KeyTable } from "./keymap";
import { parseCombo } from "./keys";

const HEADER = `# Keyboard shortcuts

<!-- Generated from the keymap (ui/src/shortcuts/keymap.ts); do not edit. Regenerate with
     \`UPDATE_DOCS=1 pnpm vitest run src/shortcuts/keymapDoc.test.ts\` in ui/. -->

Every binding in the studio. The live, searchable version is the keyboard map: **F1** or \`?\`
([The window](window.md#keyboard-map)).

How keys resolve:

- **Ctrl** means Cmd on macOS (the UI shows ⌘ and ⌥ there). Letter and digit keys are matched
  by position, so Alt+1 works on any layout.
- **Global** keys work everywhere. **Panel** keys work while that panel has focus (click it, or
  F5 playlist, F7 piano roll, F9 mixer, F6 rack), and win over a global key with the same combo.
- In text fields only the studio-wide F keys and the keys marked *in fields* fire; everything else types.
- Keys marked *repeat* keep firing while held.
`;

const FOOTER = `## Keys outside the registry

These are handled by the widget itself, so they are not in the keyboard map.

| Where | Keys | Action |
| --- | --- | --- |
| Device rack (focused) | Delete, Backspace | Remove the selected device; on a step, a pad, a zone or a band of an EQ: clear that |
| Drum steps (focused) | Arrows, Space / Enter (Shift: accent), A, Delete / Backspace | Walk the steps, set or clear one, accent, clear |
| Menu bar | Alt+F / E / V / I / K / R / H, ← / → while open | Open File, Edit, View, Insert, Track, Transport or Help; move along the bar |
| Automation lane (focused) | Delete, Backspace; Ctrl+C / Ctrl+X / Ctrl+V; Esc | Remove, copy, cut the selected range, paste at it (else at the pointer); clear the range |
| Automation point (focused) | ↑ / ↓ (Shift: coarser), ← / →, Delete, Backspace | Change the value, move by a snap step, remove the point |
| Computer keyboard as piano (⌨ in the transport bar, on) | A W S E D F T G Y H U J K O L P ;, Z / X, C / V | Play notes from C to the E an octave up, octave down / up, velocity down / up (by position, so any layout; text fields and modified keys pass through) |
| Browser list | ↑ / ↓, ← / →, Enter, Shift+Enter | Move, close/open or go to parent, add, add replacing the instrument ([Browser](browser.md#keys-list-focused)) |
| Browser search | ↓ / Enter / Esc | Into the list / add the best match (marked ↵) / clear |
| Command palette | ↑ / ↓, Enter, Esc | Move, run, close |
| Keyboard map | Esc, F1 | Clear the filter, then close / close |
| Knobs, faders | ↑ / ↓ / ← / → (Shift: fine), Enter (knob: type a value) | See [Transport](transport.md#knobs-faders-and-number-fields) |
| Number fields | ↑ / ↓ (Shift: ×10), Enter or a number (type) | |
| Name fields, dialogs | Enter / Esc | Confirm / cancel |
| Action log filter | Esc | Clear |

Mouse modifiers (Alt bypasses snap, Ctrl-drag copies, wheel modifiers…) are listed on each
panel's page: [Playlist](playlist.md), [Piano roll](piano-roll.md), [Mixer](mixer.md).
`;

/** The heading of each panel scope; a scope missing here is titled by its name. */
const SCOPE_TITLES: Record<string, string> = {
  playlist: "Playlist (focused)",
  pianoroll: "Piano roll (focused)",
  mixer: "Mixer (focused)",
  rack: "Device rack (focused)",
};

const NAMED: Record<string, string> = {
  space: "Space",
  contextmenu: "Menu",
  escape: "Esc",
  arrowleft: "←",
  arrowright: "→",
  arrowup: "↑",
  arrowdown: "↓",
};

/** A combo as the manual writes it: "Ctrl+Shift+↑", platform-neutral. */
export function docCombo(text: string): string {
  const c = parseCombo(text);
  const key = NAMED[c.key] ?? (c.key.length === 1 ? c.key.toUpperCase() : c.key[0].toUpperCase() + c.key.slice(1));
  return [c.ctrl && "Ctrl", c.shift && "Shift", c.alt && "Alt", key].filter(Boolean).join("+");
}

const cell = (s: string) => s.replace(/\|/g, "\\|");

function row(d: KeyDef): string {
  const keys = (typeof d.keys === "string" ? [d.keys] : d.keys).map(docCombo).join(", ");
  const flags = [d.repeat && "*repeat*", d.inInputs && "*in fields*"].filter(Boolean).join(", ");
  const action = [d.label, d.doc, flags && `(${flags})`].filter(Boolean).join(" ");
  return `| ${cell(keys).replace(/\*/g, "\\*")} | ${cell(action)} |`;
}

/** Defs grouped by their group, groups in the order they first appear. */
function groups(tables: readonly KeyTable[]): Map<string, KeyDef[]> {
  const out = new Map<string, KeyDef[]>();
  for (const t of tables) {
    for (const d of t.defs) {
      const g = d.group ?? t.group ?? t.docGroup ?? t.scope;
      if (!out.has(g)) out.set(g, []);
      out.get(g)!.push(d);
    }
  }
  return out;
}

function table(defs: readonly KeyDef[]): string {
  return ["| Keys | Action |", "| --- | --- |", ...defs.map(row)].join("\n");
}

function section(title: string, tables: readonly KeyTable[], alwaysSubheads: boolean): string {
  const g = groups(tables);
  if (g.size === 1 && !alwaysSubheads) return `## ${title}\n\n${table([...g.values()][0])}\n`;
  return `## ${title}\n\n${[...g].map(([name, defs]) => `### ${name}\n\n${table(defs)}\n`).join("\n")}`;
}

/** The whole page. */
export function keymapMarkdown(keymap: readonly KeyTable[] = KEYMAP): string {
  const scopes = [...new Set(keymap.map((t) => t.scope))];
  const parts = [HEADER];
  for (const scope of scopes) {
    const tables = keymap.filter((t) => t.scope === scope);
    const title = scope === GLOBAL ? "Global" : (SCOPE_TITLES[scope] ?? scope);
    parts.push(section(title, tables, scope === GLOBAL));
  }
  parts.push(FOOTER);
  return parts.join("\n");
}
