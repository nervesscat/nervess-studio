// Colour themes. Each one is a set of token overrides in theme.css under `data-theme`; this
// module lists them and puts the chosen one on <html>. Canvases read the tokens when they draw.

import { resetPalette } from "../panels/Playlist/draw";

export type ThemeId = "graphite" | "midnight" | "ember" | "daylight";

export const THEMES: { id: ThemeId; name: string; description: string }[] = [
  { id: "graphite", name: "Graphite", description: "Neutral dark grey, amber accent" },
  { id: "midnight", name: "Midnight", description: "Blue-black, teal accent" },
  { id: "ember", name: "Ember", description: "Warm dark brown, orange accent" },
  { id: "daylight", name: "Daylight", description: "Light, for bright rooms" },
];

export const isThemeId = (v: unknown): v is ThemeId => THEMES.some((t) => t.id === v);

/** The theme after `id` in the list (wraps). */
export const nextTheme = (id: ThemeId): ThemeId => THEMES[(THEMES.findIndex((t) => t.id === id) + 1) % THEMES.length].id;

/** Puts a theme on the document (Graphite is the bare :root). */
export function applyTheme(id: ThemeId, root: HTMLElement | undefined = globalThis.document?.documentElement) {
  if (!root) return;
  if (id === "graphite") delete root.dataset.theme;
  else root.dataset.theme = id;
  resetPalette();
}
