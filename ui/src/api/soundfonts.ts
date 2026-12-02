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

/** What `POST /api/soundfonts/library` answers: the `load_multisample` reply and the soundbank link. */
export interface LibraryLoad {
  device: number;
  format: "sf2" | "sfz" | "folder";
  path: string;
  zones: number;
  /** "new" when the file was linked now, "existing" when it was linked already, null on a link error. */
  linked: "new" | "existing" | null;
  soundbank?: { id: string };
  /** Why the file could not be linked; the library is loaded all the same. */
  link_error?: string;
}

export const soundfontsApi = {
  /** `path` is the multisampler's `sf2` value (a path or `soundbank:<id>/<file>`); `preset` its `sf2_preset`. */
  presets: (path: string, preset: string) =>
    fetch(`/api/soundfonts/presets?path=${encodeURIComponent(path)}&preset=${encodeURIComponent(preset)}`).then((r) =>
      json<SoundfontPresets>(r),
    ),
  /** Loads a `.sf2` or `.sfz` file on the studio's disk as the multisampler's library, and links it in the soundbank library. */
  load: (device: number, path: string) =>
    fetch("/api/soundfonts/library", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ device, path }),
    }).then((r) => json<LibraryLoad>(r)),
  /** A dropped desktop file: the studio stores it, then loads it like `load`. */
  loadFile: (device: number, file: File) =>
    fetch(`/api/soundfonts/library?device=${device}&name=${encodeURIComponent(file.name)}`, {
      method: "POST",
      headers: { "content-type": "application/octet-stream" },
      body: file,
    }).then((r) => json<LibraryLoad>(r)),
};
