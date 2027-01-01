// User key bindings: the keys a person gave an action in place of its defaults, kept in
// localStorage so they survive a reload. An action is named by its scope and label
// ("global:Undo"); the registry asks `keysFor` for the keys it should match. Pure apart from
// the storage, which is injectable for tests.

import { parseCombo } from "../shortcuts/keys";

export const STORAGE_KEY = "nervess.keybindings.v1";

/** scope:label → the keys used instead of the defaults (empty: the action has no key). */
export type Overrides = Record<string, string[]>;

export interface KeyStore {
  getItem(k: string): string | null;
  setItem(k: string, v: string): void;
  removeItem(k: string): void;
}

const memory = new Map<string, string>();
const fallback: KeyStore = {
  getItem: (k) => memory.get(k) ?? null,
  setItem: (k, v) => void memory.set(k, v),
  removeItem: (k) => void memory.delete(k),
};

function defaultStore(): KeyStore {
  try {
    if (typeof localStorage !== "undefined") return localStorage;
  } catch {
    // Storage blocked (private mode, sandboxed frame): bindings last for this session only.
  }
  return fallback;
}

let store: KeyStore = defaultStore();
let overrides: Overrides = load(store);
const listeners = new Set<() => void>();

/** Actions that had another name when a person may have given them a key. */
const RENAMED: Record<string, string> = {
  "global:Layout: arrange": "global:Workspace: Arrange",
  "global:Layout: edit": "global:Workspace: Edit",
  "global:Layout: mix": "global:Workspace: Mix",
  "global:Layout: sound design": "global:Workspace: Sound design",
  "playlist:Rename clip": "playlist:Rename the selected clip or track",
  "global:Routing matrix": "global:Routing",
};

/** Reads overrides, dropping anything malformed. */
export function load(s: KeyStore): Overrides {
  try {
    const raw = s.getItem(STORAGE_KEY);
    if (!raw) return {};
    const parsed: unknown = JSON.parse(raw);
    if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) return {};
    const out: Overrides = {};
    for (const [id, keys] of Object.entries(parsed as Record<string, unknown>)) {
      if (Array.isArray(keys) && keys.every((k) => typeof k === "string" && parseCombo(k).key)) out[RENAMED[id] ?? id] = keys as string[];
    }
    return out;
  } catch {
    return {};
  }
}

function save() {
  try {
    if (Object.keys(overrides).length === 0) store.removeItem(STORAGE_KEY);
    else store.setItem(STORAGE_KEY, JSON.stringify(overrides));
  } catch {
    // Quota or blocked storage: keep the in-memory bindings.
  }
  listeners.forEach((l) => l());
}

export const bindingId = (scope: string, label: string) => `${scope}:${label}`;

const asList = (keys: string | string[]) => (Array.isArray(keys) ? keys : [keys]);

/** The keys an action answers to: the person's, else its defaults. */
export function keysFor(scope: string, label: string, defaults: string | string[]): string[] {
  return overrides[bindingId(scope, label)] ?? asList(defaults);
}

export function isOverridden(scope: string, label: string): boolean {
  return bindingId(scope, label) in overrides;
}

export function getOverrides(): Readonly<Overrides> {
  return overrides;
}

/** Gives an action these keys instead of its defaults (`[]` unbinds it). */
export function setBinding(scope: string, label: string, keys: string[]) {
  overrides = { ...overrides, [bindingId(scope, label)]: [...new Set(keys.map(canonical))] };
  save();
}

/** Back to the action's default keys. */
export function resetBinding(scope: string, label: string) {
  const id = bindingId(scope, label);
  if (!(id in overrides)) return;
  const { [id]: _, ...rest } = overrides;
  overrides = rest;
  save();
}

export function resetAllBindings() {
  if (Object.keys(overrides).length === 0) return;
  overrides = {};
  save();
}

export function onBindingsChange(l: () => void): () => void {
  listeners.add(l);
  return () => listeners.delete(l);
}

/** "ctrl+shift+z" → "Ctrl+Shift+Z": one spelling, so duplicates and conflicts compare equal. */
export function canonical(text: string): string {
  const c = parseCombo(text);
  if (!c.key) return text.trim();
  const key = c.key.length === 1 ? (c.key === "+" ? "+" : c.key.toUpperCase()) : NAMED[c.key] ?? c.key[0].toUpperCase() + c.key.slice(1);
  return [c.ctrl && "Ctrl", c.shift && "Shift", c.alt && "Alt", key].filter(Boolean).join("+");
}

const NAMED: Record<string, string> = {
  space: "Space",
  arrowleft: "ArrowLeft",
  arrowright: "ArrowRight",
  arrowup: "ArrowUp",
  arrowdown: "ArrowDown",
  pageup: "PageUp",
  pagedown: "PageDown",
};

/** Keys that only modify: pressing one alone while capturing waits for the real key. */
const MODIFIERS = new Set(["control", "shift", "alt", "meta", "os", "altgraph", "capslock", "fn"]);

/**
 * The combo a key press spells, for capturing a new binding, or null for a lone modifier.
 * Letters and digits use the physical key; a shifted symbol keeps its symbol ("?").
 */
export function comboFromEvent(e: { key: string; code?: string; ctrlKey: boolean; metaKey: boolean; shiftKey: boolean; altKey: boolean }): string | null {
  if (MODIFIERS.has(e.key.toLowerCase())) return null;
  let key = e.key;
  if (e.code && /^Digit\d$/.test(e.code)) key = e.code.slice(5);
  else if (e.code && /^Key[A-Z]$/.test(e.code)) key = e.code.slice(3);
  else if (key === " ") key = "Space";
  const symbol = key.length === 1 && !/[a-z0-9]/i.test(key);
  const parts = [(e.ctrlKey || e.metaKey) && "Ctrl", e.shiftKey && !symbol && "Shift", e.altKey && "Alt", key === "+" ? "+" : key];
  return canonical(parts.filter(Boolean).join("+"));
}

/** Other actions in the same scope that already answer to `combo`. */
export function conflicts(
  entries: readonly { scope: string; def: { label: string; keys: string | string[] } }[],
  scope: string,
  label: string,
  combo: string,
): string[] {
  const want = canonical(combo);
  const out = new Set<string>();
  for (const { scope: s, def } of entries) {
    if (s !== scope || def.label === label) continue;
    if (asList(def.keys).some((k) => canonical(k) === want)) out.add(def.label);
  }
  return [...out];
}

type Entry = { scope: string; def: { label: string; keys: string | string[] } };

/**
 * Gives an action these keys (null: its defaults again) and takes them from whatever else in its
 * scope had them, so that a key runs one thing. Returns the actions that lost a key, as told.
 * `entries`: every shortcut with its keys in effect.
 */
export function assignKeys(entries: readonly Entry[], scope: string, label: string, keys: string[] | null, defaults: string[] = []): string[] {
  const want = (keys ?? defaults).map(canonical);
  const lost = [...new Set(want.flatMap((k) => conflicts(entries, scope, label, k)))];
  for (const other of lost) {
    const left = entries.filter((e) => e.scope === scope && e.def.label === other).flatMap((e) => asList(e.def.keys));
    setBinding(scope, other, left.filter((k) => !want.includes(canonical(k))));
  }
  if (keys) setBinding(scope, label, keys);
  else resetBinding(scope, label);
  return lost;
}

/** For tests: swap the storage and reload from it. */
export function _useStore(s: KeyStore) {
  store = s;
  overrides = load(s);
  listeners.forEach((l) => l());
}
