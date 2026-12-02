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
  /** An .sfz's samples that are not on disk (they play silence); empty for a complete library. */
  missing_samples?: string[];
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
  /**
   * Dropped desktop files: each is stored in one folder for the drop (so an .sfz finds the WAVs
   * beside it), then the `library` file among them is loaded like `load`.
   */
  loadFiles: async (device: number, library: File, files: File[]): Promise<LibraryLoad> => {
    // The folder is named by the library file's content: the same file always lands on the same path.
    const digest = new Uint8Array(await crypto.subtle.digest("SHA-256", await library.arrayBuffer()));
    const set = `drop-${[...digest.slice(0, 8)].map((b) => b.toString(16).padStart(2, "0")).join("")}`;
    let path = "";
    for (const f of files) {
      const stored = await fetch(`/api/soundfonts/upload?set=${set}&name=${encodeURIComponent(f.name)}`, {
        method: "POST",
        headers: { "content-type": "application/octet-stream" },
        body: f,
      }).then((r) => json<{ path: string }>(r));
      if (f === library) path = stored.path;
    }
    return soundfontsApi.load(device, path);
  },
};
