// Tooltips that name the key in effect: "Undo (Ctrl+Z)" follows the person's rebinding, and
// says nothing once the action is unbound, instead of a key written into the title text.

import { useEffect, useState } from "react";
import { formatCombo } from "./keys";
import { GLOBAL, listShortcuts, onShortcutsChange } from "./registry";

/** The key a shortcut answers to now (its first one, formatted), or null if none / unbound. */
export function keyHint(label: string, scope = GLOBAL): string | null {
  const hit = listShortcuts().find((s) => s.def.label === label && s.scope === scope);
  const keys = hit ? (Array.isArray(hit.def.keys) ? hit.def.keys : [hit.def.keys]) : [];
  return keys[0] ? formatCombo(keys[0]) : null;
}

/** "Undo (Ctrl+Z)": `text` with the key of the shortcut labelled `label`, when it has one. */
export function tip(text: string, label: string, scope = GLOBAL): string {
  const k = keyHint(label, scope);
  return k ? `${text} (${k})` : text;
}

/** Re-renders when a shortcut registers or is rebound, so tips built with `tip` stay true. */
export function useShortcutTips(): void {
  const [, bump] = useState(0);
  useEffect(() => onShortcutsChange(() => bump((n) => n + 1)), []);
}
