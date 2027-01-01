// The keyboard map behind the help overlay: rows from the shortcut registry, grouped in a fixed
// order, filtered by action or key, with the focused scope marked. Pure (no DOM).

import { formatCombo, GLOBAL, parseCombo, type Shortcut } from "../shortcuts";
import type { KeyTable } from "../shortcuts/keymap";

/** How each registry scope reads in the map. */
export const SCOPE_LABELS: Record<string, string> = {
  global: "Global",
  playlist: "Playlist",
  pianoroll: "Piano roll",
  mixer: "Mixer",
  meters: "Meters",
  rack: "Device rack",
  presets: "Presets",
  input: "Input",
  midimon: "MIDI monitor",
  routing: "Routing",
  browser: "Browser",
  log: "Action log",
  agent: "Agent",
  transport: "Transport bar",
};

export function scopeLabel(scope: string): string {
  return SCOPE_LABELS[scope] ?? scope.charAt(0).toUpperCase() + scope.slice(1);
}

/** Groups in reading order: the studio-wide ones, then the panels left to right, top to bottom. */
export const GROUP_ORDER = [
  "Transport",
  "Edit",
  "File",
  "View",
  "Layout",
  "Playlist",
  "Piano roll",
  "Audio clip editor",
  "Mixer",
  "Device rack",
  "Presets",
  "Routing",
  "Browser",
  "Action log",
];

type Entry = { scope: string; def: Pick<Shortcut, "keys" | "label" | "group"> };

/**
 * The registered shortcuts, then those of panels that are not on screen: the piano roll registers
 * its keys only with a clip open, the mixer and the rack only in their tab, and someone looking up
 * a key has to find it all the same. `keysOfDef` gives the keys in effect (after a rebinding).
 */
export function withHiddenPanels(
  registered: readonly Entry[],
  tables: readonly KeyTable[],
  keysOfDef: (scope: string, label: string, defaults: string[]) => string[],
): Entry[] {
  const have = new Set(registered.map((s) => `${s.scope}:${s.def.label}`));
  const hidden = tables.flatMap((t) =>
    t.defs
      .filter((d) => !have.has(`${t.scope}:${d.label}`))
      .map((d) => ({
        scope: t.scope,
        def: { label: d.label, keys: keysOfDef(t.scope, d.label, typeof d.keys === "string" ? [d.keys] : [...d.keys]), group: d.group ?? t.group ?? t.docGroup },
      })),
  );
  return [...registered, ...hidden];
}

export interface KeymapKey {
  /** As registered ("Ctrl+Shift+Z"). */
  text: string;
  /** For display (⌘ on macOS). */
  display: string;
  /** A binding of the focused panel takes this key while it has focus. */
  shadowed: boolean;
}

export interface KeymapRow {
  scope: string;
  label: string;
  keys: KeymapKey[];
  /** The binding applies where focus is now (a focused panel's own key). */
  active: boolean;
  /** Every key of this global binding is taken by the focused panel. */
  shadowed: boolean;
}

export interface KeymapGroup {
  name: string;
  /** The scopes of its rows, in first-seen order. */
  scopes: string[];
  rows: KeymapRow[];
  /** Some row applies to the focused panel. */
  active: boolean;
}

const comboId = (text: string) => {
  const c = parseCombo(text);
  return `${c.ctrl ? "c" : ""}${c.shift ? "s" : ""}${c.alt ? "a" : ""}:${c.key}`;
};

/** A query that names a key combo ("ctrl+z", "f7", "shift+?") rather than words. */
export function comboQuery(q: string): string | null {
  const t = q.trim().toLowerCase().replace(/\s*\+\s*/g, "+");
  if (!t || /\s/.test(t)) return null;
  if (/^f([1-9]|1[0-2])$/.test(t)) return comboId(t);
  if ((t.includes("+") && !t.endsWith("+")) || t.endsWith("++")) return comboId(t);
  return null;
}

/** Whether a row matches the search: a combo by exact key, one character by key, else by words. */
export function rowMatches(row: Pick<KeymapRow, "label" | "scope" | "keys">, group: string, query: string): boolean {
  const q = query.trim().toLowerCase();
  if (!q) return true;
  const combo = comboQuery(q);
  if (combo) return row.keys.some((k) => comboId(k.text) === combo);
  if (q.length === 1) return row.keys.some((k) => parseCombo(k.text).key === q) || row.label.toLowerCase().split(/\W+/).includes(q);
  const hay = [row.label, group, scopeLabel(row.scope), ...row.keys.flatMap((k) => [k.text, k.display])].join(" ").toLowerCase();
  return q.split(/\s+/).every((w) => hay.includes(w));
}

/**
 * The map: registry entries grouped (a def's `group`, else its scope's label) in GROUP_ORDER,
 * then any others by name. Within a group rows keep registration order; the same action
 * registered twice in one scope shows once. `activeScopes` are the focused scopes, innermost
 * first (from `scopesOf`).
 */
export function buildKeymap(
  entries: readonly { scope: string; def: Pick<Shortcut, "keys" | "label" | "group"> }[],
  query = "",
  activeScopes: readonly string[] = [],
): KeymapGroup[] {
  const active = new Set(activeScopes.filter((s) => s !== GLOBAL));
  // Keys the focused panels take: global bindings on them do not fire there.
  const taken = new Set<string>();
  for (const { scope, def } of entries) {
    if (active.has(scope)) for (const k of keysOf(def)) taken.add(comboId(k));
  }

  const groups = new Map<string, KeymapGroup>();
  for (const { scope, def } of entries) {
    const name = def.group ?? scopeLabel(scope);
    let g = groups.get(name);
    if (!g) groups.set(name, (g = { name, scopes: [], rows: [], active: false }));
    const isActive = active.has(scope);
    const keys = keysOf(def).map((text) => ({
      text,
      display: formatCombo(text),
      shadowed: scope === GLOBAL && taken.has(comboId(text)),
    }));
    const same = g.rows.find((r) => r.scope === scope && r.label === def.label);
    if (same) {
      for (const k of keys) if (!same.keys.some((x) => x.text === k.text)) same.keys.push(k);
      continue;
    }
    g.rows.push({ scope, label: def.label, keys, active: isActive, shadowed: keys.length > 0 && keys.every((k) => k.shadowed) });
  }

  const rank = (n: string) => {
    const i = GROUP_ORDER.indexOf(n);
    return i < 0 ? GROUP_ORDER.length : i;
  };
  return [...groups.values()]
    .map((g) => {
      const rows = g.rows.filter((r) => rowMatches(r, g.name, query));
      const scopes = [...new Set(rows.map((r) => r.scope))];
      return { ...g, rows, scopes, active: rows.some((r) => r.active) };
    })
    .filter((g) => g.rows.length > 0)
    .sort((a, b) => rank(a.name) - rank(b.name) || a.name.localeCompare(b.name));
}

function keysOf(def: Pick<Shortcut, "keys">): string[] {
  return Array.isArray(def.keys) ? def.keys : [def.keys];
}
