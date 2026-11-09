// The Help menu's links into the user manual (docs/manual/), hosted on GitHub so they open in a
// browser tab. Pure: the menu bar opens the address the way it opens the documentation.

import type { PaletteEntry } from "../../commands/paletteEntries";

/** Where the manual pages are served from. */
export const MANUAL_BASE = "https://github.com/nervesscat/nervess-studio/blob/main/docs/manual/";

export interface HelpLink {
  id: string;
  label: string;
  /** A file under docs/manual/. */
  page: string;
}

/** The manual pages the Help menu links to, in menu order. */
export const HELP_LINKS: readonly HelpLink[] = [
  { id: "getting-started", label: "Getting started", page: "getting-started.md" },
  { id: "manual", label: "User manual", page: "README.md" },
  { id: "shortcuts", label: "Keyboard shortcuts (manual)", page: "shortcuts.md" },
  { id: "troubleshooting", label: "Troubleshooting", page: "troubleshooting.md" },
];

/** The GitHub address of a manual page. */
export function manualUrl(page: string): string {
  return MANUAL_BASE + page;
}

/** "Help: Getting started" and the other manual pages, for the command palette. */
export function helpEntries(): PaletteEntry[] {
  return HELP_LINKS.map((l) => ({ id: `help:${l.id}`, label: `Help: ${l.label}`, group: "Help", act: { do: "open", url: manualUrl(l.page) } }));
}
