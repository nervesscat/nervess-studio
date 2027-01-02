// One registry for every keyboard shortcut. The layout registers the global keys; a panel
// registers its own under its scope (the `data-scope` of its area), and they win while focus is
// inside that area. Text fields keep their keys, and a key a panel already handled
// (`preventDefault`) is left alone.

import { keysFor, onBindingsChange } from "../commands/bindings";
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
  const r: Registration = { scope, defs, combos: combosOf(scope, defs) };
  registrations = [...registrations, r];
  listeners.forEach((l) => l());
  return () => {
    registrations = registrations.filter((x) => x !== r);
    listeners.forEach((l) => l());
  };
}

/** The keys each def answers to: the person's own bindings (localStorage) over the defaults. */
function combosOf(scope: string, defs: readonly Shortcut[]): Combo[][] {
  return defs.map((d) => keysFor(scope, d.label, d.keys).map(parseCombo));
}

// A rebinding takes effect at once: every registration re-reads its keys.
onBindingsChange(() => {
  for (const r of registrations) r.combos = combosOf(r.scope, r.defs);
  listeners.forEach((l) => l());
});

/**
 * Every registered shortcut with its scope (the cheat sheet, the palette). `def.keys` are the
 * keys in effect, after the person's rebinding; `defaults` are the ones it was registered with.
 */
export function listShortcuts(): { scope: string; def: Shortcut; defaults: string[] }[] {
  return registrations.flatMap((r) =>
    r.defs.map((def) => ({
      scope: r.scope,
      def: { ...def, keys: keysFor(r.scope, def.label, def.keys) },
      defaults: Array.isArray(def.keys) ? def.keys : [def.keys],
    })),
  );
}

export function onShortcutsChange(l: () => void): () => void {
  listeners.add(l);
  return () => listeners.delete(l);
}

/** A function key alone types nothing: F9 shows the mixer from a search field too, and F5 never reloads the page. */
const isPanelKey = (e: KeyLike) => /^F\d+$/.test(e.key) && !e.shiftKey && !e.ctrlKey && !e.metaKey && !e.altKey;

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
        if (inText && !d.inInputs && !(scope === GLOBAL && isPanelKey(e))) continue;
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

/** The shortcut a key press would run where focus is now (null: none), as the listener decides. */
export function shortcutFor(e: KeyboardEvent): Shortcut | null {
  return resolve(registrations, scopesOf(document.activeElement), e, isTextTarget(e.target));
}

/** Ctrl+A outside a field: the browser would mark the words of every dropdown and hint on the page. */
export const selectsPage = (e: KeyLike & { target: EventTarget | null }): boolean =>
  e.key.toLowerCase() === "a" && (e.ctrlKey || e.metaKey) && !e.altKey && !e.shiftKey && !isTextTarget(e.target);

/** A modal keeps every key to itself, and from the browser too: F5 in it does not reload the page. */
export function holdKeys(e: { nativeEvent: KeyboardEvent; stopPropagation: () => void; preventDefault: () => void }): void {
  e.stopPropagation();
  if (shortcutFor(e.nativeEvent) || selectsPage(e.nativeEvent)) e.preventDefault();
}

/**
 * A studio-wide key pressed in a field: what is typed there is taken first, as a click elsewhere
 * takes it, or F7 would throw a fader's new value away and Ctrl+S would save without it. A field
 * that is still there afterwards (a search) has the keyboard back, unless the key moved it on.
 */
export function takeTyped(el: HTMLElement): void {
  if (el.tagName === "SELECT") return;
  el.blur();
  // A microtask: after the panel has drawn itself without the field, before the key's next listener.
  queueMicrotask(() => {
    if (el.isConnected && document.activeElement === document.body) el.focus({ preventScroll: true });
  });
}

/** Installs the one window listener; returns the uninstall. */
export function installShortcuts(): () => void {
  const onKey = (e: KeyboardEvent) => {
    if (e.defaultPrevented || e.isComposing) return;
    const d = resolve(registrations, scopesOf(document.activeElement), e, isTextTarget(e.target));
    if (!d) {
      if (selectsPage(e)) e.preventDefault();
      return;
    }
    e.preventDefault();
    if (isTextTarget(e.target)) takeTyped(e.target as HTMLElement);
    d.run(e);
  };
  // A field that keeps its keys from the panel around it (a name, a typed value, a dropdown) still
  // lets the studio-wide ones through: F5 there reloaded the page, and Ctrl+S asked to save it. In a
  // dialog they wait for the dialog, as before.
  const onFieldKey = (e: KeyboardEvent) => {
    if (isTextTarget(e.target) && !(e.target as HTMLElement).closest('[role="dialog"]:not(.w-pop)')) onKey(e);
  };
  window.addEventListener("keydown", onFieldKey, true);
  window.addEventListener("keydown", onKey);
  return () => {
    window.removeEventListener("keydown", onFieldKey, true);
    window.removeEventListener("keydown", onKey);
  };
}

/** For tests. */
export function _registrations(): readonly Registration[] {
  return registrations;
}

/** Runs the action registered under `label`, as its key would; false when nothing answers to it. */
export function runShortcut(label: string): boolean {
  const s = listShortcuts().find((x) => x.def.label === label);
  if (!s) return false;
  s.def.run(new KeyboardEvent("keydown"));
  return true;
}
