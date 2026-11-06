// One registry for every keyboard shortcut. The layout registers the global keys; a panel
// registers its own under its scope (the `data-scope` of its area), and they win while focus is
// inside that area. Text fields keep their keys, and a key a panel already handled
// (`preventDefault`) is left alone.

import { isTextTarget, matches, parseCombo, type Combo, type KeyLike } from "./keys";

export const GLOBAL = "global";

export interface Shortcut {
  /** One combo or several ("Ctrl+Shift+Z", "Ctrl+Y"). */
  keys: string | string[];
  /** For the cheat sheet. */
  label: string;
  run: (e: KeyboardEvent) => void;
  /** Also while typing in a text field (Escape, Ctrl+S). */
  inInputs?: boolean;
  /** Fire on auto-repeat too (nudges); off by default (play/stop). */
  repeat?: boolean;
  /** Listed in the cheat sheet under this group; defaults to the scope. */
  group?: string;
}

interface Registration {
  scope: string;
  defs: Shortcut[];
  combos: Combo[][];
}

let registrations: Registration[] = [];
const listeners = new Set<() => void>();

/** Registers shortcuts under `scope`; returns the unregister. Later registrations win ties. */
export function registerShortcuts(scope: string, defs: Shortcut[]): () => void {
  const r: Registration = {
    scope,
    defs,
    combos: defs.map((d) => (Array.isArray(d.keys) ? d.keys : [d.keys]).map(parseCombo)),
  };
  registrations = [...registrations, r];
  listeners.forEach((l) => l());
  return () => {
    registrations = registrations.filter((x) => x !== r);
    listeners.forEach((l) => l());
  };
}

/** Every registered shortcut with its scope (the cheat sheet). */
export function listShortcuts(): { scope: string; def: Shortcut }[] {
  return registrations.flatMap((r) => r.defs.map((def) => ({ scope: r.scope, def })));
}

export function onShortcutsChange(l: () => void): () => void {
  listeners.add(l);
  return () => listeners.delete(l);
}

/**
 * The shortcut a key press means: the innermost focused scope first, then outer ones, then
 * global. `scopes` is innermost first.
 */
export function resolve(
  regs: readonly Registration[],
  scopes: readonly string[],
  e: KeyLike & { repeat?: boolean },
  inText: boolean,
): Shortcut | null {
  for (const scope of [...scopes, GLOBAL]) {
    for (let i = regs.length - 1; i >= 0; i--) {
      const r = regs[i];
      if (r.scope !== scope) continue;
      for (let j = 0; j < r.defs.length; j++) {
        const d = r.defs[j];
        if (inText && !d.inInputs) continue;
        if (e.repeat && !d.repeat) continue;
        if (r.combos[j].some((c) => matches(c, e))) return d;
      }
    }
  }
  return null;
}

/** The scopes around an element, innermost first. */
export function scopesOf(el: Element | null): string[] {
  const out: string[] = [];
  for (let n: Element | null = el; n; n = n.parentElement) {
    const s = n.getAttribute("data-scope");
    if (s) out.push(s);
  }
  return out;
}

/** Installs the one window listener; returns the uninstall. */
export function installShortcuts(): () => void {
  const onKey = (e: KeyboardEvent) => {
    if (e.defaultPrevented || e.isComposing) return;
    const d = resolve(registrations, scopesOf(document.activeElement), e, isTextTarget(e.target));
    if (!d) return;
    e.preventDefault();
    d.run(e);
  };
  window.addEventListener("keydown", onKey);
  return () => window.removeEventListener("keydown", onKey);
}

/** For tests. */
export function _registrations(): readonly Registration[] {
  return registrations;
}
