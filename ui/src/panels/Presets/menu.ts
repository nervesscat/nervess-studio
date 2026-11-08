// The Presets panel's right-click menu for a row (a device preset, a chain or a template):
// its main action, audition, favourite, and rename / delete for the person's own. Pure.

import { SEPARATOR, tidyEntries, type MenuEntry } from "../../overlays/ContextMenu/menu";

export interface PresetRowMenu {
  /** What double-click does: "Apply to Poly 1", "Apply chain to Bass", "New project from…". */
  primary: { label: string; disabled?: boolean; run: () => void };
  audition?: { disabled?: boolean; run: () => void };
  favourite: boolean;
  toggleFavourite: () => void;
  /** The person's own (user presets, chains, user templates) can be renamed and deleted. */
  rename?: () => void;
  remove?: () => void;
}

export function presetRowMenu(m: PresetRowMenu): MenuEntry[] {
  return tidyEntries([
    { label: m.primary.label, disabled: m.primary.disabled, run: m.primary.run },
    m.audition && { label: "Audition", disabled: m.audition.disabled, run: m.audition.run },
    SEPARATOR,
    { label: "Favourite", checked: m.favourite, run: m.toggleFavourite },
    SEPARATOR,
    m.rename && { label: "Rename…", run: m.rename },
    m.remove && { label: "Delete…", danger: true, run: m.remove },
  ]);
}
