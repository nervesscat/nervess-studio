import type { MediaFile } from "../../api/types";

/** "1.2 MB" from bytes. */
export function size(bytes: number | null): string {
  if (bytes === null) return "";
  if (bytes < 1024) return `${bytes} B`;
  const units = ["KB", "MB", "GB"];
  let v = bytes / 1024;
  let u = 0;
  while (v >= 1024 && u < units.length - 1) {
    v /= 1024;
    u++;
  }
  return `${v < 10 ? v.toFixed(1) : Math.round(v)} ${units[u]}`;
}

/** Missing files first, then by source. */
export function sortPool(files: MediaFile[]): MediaFile[] {
  return [...files].sort((a, b) => Number(a.exists) - Number(b.exists) || a.source.localeCompare(b.source));
}

/** A path as its file name and the folder it is in. */
export function splitPath(path: string): { name: string; folder: string } {
  const cut = Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\"));
  return { name: path.slice(cut + 1), folder: path.slice(0, Math.max(0, cut)) };
}

/** Folders typed one per line (or separated by ";"), blanks dropped. */
export function parseFolders(text: string): string[] {
  return text
    .split(/[\n;]/)
    .map((s) => s.trim())
    .filter(Boolean);
}
