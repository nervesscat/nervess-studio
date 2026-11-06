// The desktop app's native menus (src-tauri) send `nervess:menu` events naming a global
// shortcut by its label ("Mixer", "Save as…"), so a menu item does exactly what its key does.

import type { Shortcut } from "./shortcuts";

export const MENU_EVENT = "nervess:menu";

/** Listens for menu events and runs the matching shortcut; returns the uninstall. */
export function installDesktopMenu(shortcuts: () => Shortcut[], target: EventTarget = window): () => void {
  const onMenu = (e: Event) => {
    const label = (e as CustomEvent<unknown>).detail;
    const s = shortcuts().find((d) => d.label === label);
    if (!s) return;
    const key = typeof KeyboardEvent === "undefined" ? new Event("keydown") : new KeyboardEvent("keydown");
    s.run(key as KeyboardEvent);
  };
  target.addEventListener(MENU_EVENT, onMenu);
  return () => target.removeEventListener(MENU_EVENT, onMenu);
}
