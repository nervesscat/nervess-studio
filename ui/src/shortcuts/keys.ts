// Key combos: parsing, matching and display. Pure, so it is tested without a DOM.

export interface Combo {
  key: string; // normalised: lower-case letter/digit, or a named key ("space", "f5", "delete")
  ctrl: boolean; // Ctrl, or Cmd on macOS
  shift: boolean;
  alt: boolean;
}

const ALIASES: Record<string, string> = {
  " ": "space",
  spacebar: "space",
  esc: "escape",
  del: "delete",
  return: "enter",
  left: "arrowleft",
  right: "arrowright",
  up: "arrowup",
  down: "arrowdown",
  plus: "+",
  "=": "=",
};

function normKey(k: string): string {
  const l = k.toLowerCase();
  return ALIASES[l] ?? l;
}

/** "Ctrl+Shift+Z", "Space", "F5", "Alt+1" → a combo. "Mod" and "Cmd" mean Ctrl. */
export function parseCombo(text: string): Combo {
  const parts = text.split("+").map((s) => s.trim());
  // "+" alone, or "Ctrl++": the last part is the "+" key itself.
  if (text.trim() === "+") parts.splice(0, parts.length, "+");
  else if (text.endsWith("++")) parts.splice(parts.length - 2, 2, "+");
  const c: Combo = { key: "", ctrl: false, shift: false, alt: false };
  for (const raw of parts) {
    const p = raw.toLowerCase();
    if (p === "ctrl" || p === "mod" || p === "cmd" || p === "meta") c.ctrl = true;
    else if (p === "shift") c.shift = true;
    else if (p === "alt" || p === "option") c.alt = true;
    else c.key = normKey(raw);
  }
  return c;
}

export interface KeyLike {
  key: string;
  code?: string;
  ctrlKey: boolean;
  metaKey: boolean;
  shiftKey: boolean;
  altKey: boolean;
}

/** The key of an event, layout-proof for digits and letters (Alt+1 on macOS gives "¡"). */
export function eventKey(e: KeyLike): string {
  if (e.code) {
    if (/^Digit\d$/.test(e.code)) return e.code.slice(5);
    if (/^Key[A-Z]$/.test(e.code)) return e.code.slice(3).toLowerCase();
  }
  return normKey(e.key);
}

export function matches(c: Combo, e: KeyLike): boolean {
  if ((e.ctrlKey || e.metaKey) !== c.ctrl || e.altKey !== c.alt) return false;
  const k = eventKey(e);
  // Shifted symbols ("?" is Shift+/) match on the symbol; shift is then implied.
  const symbol = k.length === 1 && !/[a-z0-9]/.test(k);
  if (!symbol && e.shiftKey !== c.shift) return false;
  return k === c.key;
}

const MAC = typeof navigator !== "undefined" && /Mac|iPhone|iPad/.test(navigator.platform ?? "");

/** "Ctrl+Shift+Z" for display (⌘ on macOS). */
export function formatCombo(text: string): string {
  const c = parseCombo(text);
  const key =
    c.key === "space"
      ? "Space"
      : c.key.startsWith("arrow")
        ? { arrowleft: "←", arrowright: "→", arrowup: "↑", arrowdown: "↓" }[c.key]!
        : c.key === "contextmenu"
          ? "Menu"
          : c.key.length === 1
          ? c.key.toUpperCase()
          : c.key[0].toUpperCase() + c.key.slice(1);
  return [c.ctrl && (MAC ? "⌘" : "Ctrl"), c.shift && "Shift", c.alt && (MAC ? "⌥" : "Alt"), key]
    .filter(Boolean)
    .join("+");
}

/** Text fields keep their keys (typing a space must not start playback). */
export function isTextTarget(t: EventTarget | null): boolean {
  const el = t as HTMLElement | null;
  if (!el || typeof el.tagName !== "string") return false;
  if (el.isContentEditable) return true;
  const tag = el.tagName;
  if (tag === "TEXTAREA" || tag === "SELECT") return true;
  if (tag !== "INPUT") return false;
  const type = (el as HTMLInputElement).type;
  return !["checkbox", "radio", "range", "button", "submit", "color"].includes(type);
}
