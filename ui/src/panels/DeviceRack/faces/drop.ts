// Samples dropped on a device face: a sample from the browser, a path as text (a file manager
// or another app), or audio files from the desktop (stored in the studio first, then used by
// the path it gives them).

import { api } from "../../../api/client";
import { SAMPLE_TYPE, readSamplePayload } from "../../Browser/samples";

/** True while something a face can take is dragged over (types are readable during dragover). */
export const isSourceDrag = (dt: DataTransfer): boolean =>
  dt.types.includes(SAMPLE_TYPE) || dt.types.includes("Files") || dt.types.includes("text/uri-list") || dt.types.includes("text/plain");

/** Paths in a `text/uri-list` or plain text drop: one per line, `file://` URLs decoded. */
export function pathsFromText(text: string): string[] {
  return text
    .split(/\r?\n/)
    .map((l) => l.trim())
    .filter((l) => l && !l.startsWith("#"))
    .map((l) => {
      if (!l.startsWith("file://")) return l;
      try {
        // file:///C:/x on Windows keeps the drive without the leading slash.
        const p = decodeURIComponent(new URL(l).pathname);
        return /^\/[A-Za-z]:\//.test(p) ? p.slice(1) : p;
      } catch {
        return l;
      }
    })
    .filter((l) => /^(\/|[A-Za-z]:[\\/]|~|factory:)/.test(l));
}

export interface DropRead {
  paths: string[];
  files: File[];
}

/** Reads a drop now (its data is gone once the handler returns). */
export function readDrop(dt: DataTransfer): DropRead {
  const sample = readSamplePayload(dt);
  if (sample) return { paths: [sample.path], files: [] };
  const files = [...dt.files];
  if (files.length) return { paths: [], files };
  return { paths: pathsFromText(dt.getData("text/uri-list") || dt.getData("text/plain")), files: [] };
}

/** The paths of a drop, desktop files stored in the studio first. Errors go to `onError`. */
export async function resolveDrop(d: DropRead, onError: (msg: string) => void): Promise<string[]> {
  const out = [...d.paths];
  for (const f of d.files) {
    try {
      out.push((await api.importAudio(f, { name: f.name })).path);
    } catch (e) {
      onError(`${f.name}: ${e instanceof Error ? e.message : e}`);
    }
  }
  return out;
}
