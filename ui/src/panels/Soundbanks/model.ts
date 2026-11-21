import type { Soundbank, SoundbankProgress, SoundbankState } from "../../api/types";

/** "2.4 MB", "1.2 GB": decimal units, one decimal above 10 kB. */
export function fmtBytes(n: number): string {
  if (!n) return "—";
  const units = ["B", "kB", "MB", "GB"];
  let v = n;
  let i = 0;
  while (v >= 1000 && i < units.length - 1) {
    v /= 1000;
    i++;
  }
  return `${i === 0 || v >= 100 ? Math.round(v) : v.toFixed(1)} ${units[i]}`;
}

export type Scope = "all" | "mine" | "available";

/** Whether a bank is in the user's own set (on disk or linked) rather than only offered. */
export const isMine = (b: Soundbank) => b.state !== "available";

export function filterBanks(banks: Soundbank[], text: string, family: string, scope: Scope): Soundbank[] {
  const words = text.toLowerCase().split(/\s+/).filter(Boolean);
  return banks.filter((b) => {
    if (scope === "mine" && !isMine(b)) return false;
    if (scope === "available" && isMine(b)) return false;
    if (family && b.family !== family) return false;
    const hay = `${b.name} ${b.family} ${b.licence.id} ${b.licence.name} ${b.notes} ${b.tags.join(" ")}`.toLowerCase();
    return words.every((w) => hay.includes(w));
  });
}

export function familiesOf(banks: Soundbank[]): string[] {
  return [...new Set(banks.map((b) => b.family))].sort();
}

export const STATE_LABEL: Record<SoundbankState, string> = {
  available: "Not downloaded",
  downloaded: "Downloaded",
  linked: "Linked",
  missing: "File missing",
};

/** How a licence reads in the list: a free one (redistributable) or "link only". */
export function licenceTone(b: Soundbank): "free" | "attribution" | "restricted" {
  if (!b.licence.redistributable) return "restricted";
  return b.attribution && b.licence.id !== "CC0-1.0" ? "attribution" : "free";
}

/** Percent done (0-100) of a download, null while the size is unknown or when it is not running. */
export function percent(p: SoundbankProgress | undefined): number | null {
  if (!p || p.state !== "running" || !p.total) return null;
  return Math.min(100, Math.round((p.bytes / p.total) * 100));
}

export function progressText(p: SoundbankProgress | undefined): string {
  if (!p) return "";
  if (p.state === "failed") return `Failed: ${p.error}`;
  if (p.state === "done") return "Done";
  const pc = percent(p);
  return pc === null ? p.stage : `${p.stage} ${pc}%`;
}
