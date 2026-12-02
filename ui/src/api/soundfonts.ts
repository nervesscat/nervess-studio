// A SoundFont's presets for the device rack's `sf2_preset` dropdown (`GET /api/soundfonts/presets`,
// studio-server `routes/soundfonts.rs`).

import { json } from "./client";

export interface SoundfontPreset {
  index: number;
  name: string;
  bank: number;
  program: number;
}

export interface SoundfontPresets {
  presets: SoundfontPreset[];
  /** The index the loader picks for the stored preset; null when it names no preset in the file. */
  selected: number | null;
}

export const soundfontsApi = {
  /** `path` is the multisampler's `sf2` value (a path or `soundbank:<id>/<file>`); `preset` its `sf2_preset`. */
  presets: (path: string, preset: string) =>
    fetch(`/api/soundfonts/presets?path=${encodeURIComponent(path)}&preset=${encodeURIComponent(preset)}`).then((r) =>
      json<SoundfontPresets>(r),
    ),
};
