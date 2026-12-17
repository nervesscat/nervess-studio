// A SoundFont or SFZ dropped on a multisampler face: it becomes the device's library (what the
// `load_multisample` tool loads), not a sample on a key. The studio does the loading.

import { soundfontsApi } from "../../../api/soundfonts";
import { readSamplePayload } from "../../Browser/samples";
import { pathsFromText } from "./drop";

export type LibraryKind = "sf2" | "sfz";

/** The library format a file name says it is, or null for anything else. */
export function libraryKind(name: string): LibraryKind | null {
  const m = /\.(sf2|sfz)$/i.exec(name.trim());
  return m ? (m[1].toLowerCase() as LibraryKind) : null;
}

/**
 * A library file in a drop: a desktop file (its bytes, with every other file of the drop: an .sfz
 * comes with the WAVs it names), or a path given as text.
 */
export type LibraryDrop = { kind: "file"; file: File; files: File[] } | { kind: "path"; path: string };

/**
 * The library file a drop carries, or null when it carries none (a WAV, a sample from the
 * browser, or nothing the face takes). A drop with desktop files and no library among them is null.
 */
export function libraryDrop(dt: DataTransfer): LibraryDrop | null {
  if (readSamplePayload(dt)) return null;
  const file = [...dt.files].find((f) => libraryKind(f.name));
  if (file) return { kind: "file", file, files: [...dt.files] };
  if (dt.files.length) return null;
  const path = pathsFromText(dt.getData("text/uri-list") || dt.getData("text/plain")).find((p) => libraryKind(p));
  return path ? { kind: "path", path } : null;
}

/** The file's name for messages. */
export const libraryName = (lib: LibraryDrop): string => (lib.kind === "file" ? lib.file.name : (lib.path.split(/[\\/]/).pop() ?? lib.path));

/**
 * Loads a library drop as the device's library (one undo step; an SF2 is copied into the soundbank
 * library and its presets registered). A problem goes to `onError`: missing samples, a link that
 * failed, or a file that did not parse.
 */
export function loadLibraryDrop(device: number, lib: LibraryDrop, onError: (msg: string) => void): void {
  const name = libraryName(lib);
  const fail = (msg: string) => onError(msg.startsWith(`${name}:`) ? msg : `${name}: ${msg}`);
  const load = lib.kind === "file" ? soundfontsApi.loadFiles(device, lib.file, lib.files) : soundfontsApi.load(device, lib.path);
  load.then(
    (r) => {
      if (r.missing_samples?.length) fail(`${r.missing_samples.length} sample(s) not found, they play silence: ${r.missing_samples.slice(0, 5).join(", ")}`);
      if (r.link_error) onError(`${name} is loaded, but not linked in the soundbank library: ${r.link_error}`);
    },
    (e: unknown) => fail(e instanceof Error ? e.message : String(e)),
  );
}
