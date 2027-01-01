// The sounds the user saved, kept for every device's own preset list (rack, mixer inserts,
// palette). The Presets panel has its own copy with favourites and filters.

import { create } from "zustand";
import { api } from "../api/client";
import type { ListedUserPreset } from "../api/types";

export const useUserPresets = create<{ list: readonly ListedUserPreset[] }>(() => ({ list: [] }));

/** Reads them again: at the start, after a reconnect, and when a preset list is about to open. */
export async function loadUserPresets(): Promise<void> {
  try {
    const { presets } = await api.presets.list();
    const was = useUserPresets.getState().list;
    if (JSON.stringify(was) !== JSON.stringify(presets ?? [])) useUserPresets.setState({ list: presets ?? [] });
  } catch {
    // Away: what was read last stays.
  }
}

export const userPresetsOf = (kind: string): ListedUserPreset[] => useUserPresets.getState().list.filter((p) => p.kind === kind);
