import type { DiscoveryProgress, DiscoverySource, LicenceClass, Soundbank, SoundbankFormat, SoundbankProgress, SoundbankState } from "../../api/types";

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

/** `available`: the shipped catalog; `found`: candidates the scraper discovered and the user has not taken yet. */
export type Scope = "all" | "mine" | "available" | "found";

/** Whether a bank is in the user's own set (on disk or linked) rather than only offered. */
export const isMine = (b: Soundbank) => b.state !== "available";

/** A candidate the scraper found that is not on disk. */
export const isFound = (b: Soundbank) => !!b.discovery && b.state === "available";

export function filterBanks(banks: Soundbank[], text: string, family: string, scope: Scope): Soundbank[] {
  const words = text.toLowerCase().split(/\s+/).filter(Boolean);
  return banks.filter((b) => {
    if (scope === "mine" && !isMine(b)) return false;
    if (scope === "available" && (isMine(b) || isFound(b))) return false;
    if (scope === "found" && !isFound(b)) return false;
    if (family && b.family !== family) return false;
    const hay = `${b.name} ${b.family} ${b.licence.id} ${b.licence.name} ${b.notes} ${b.tags.join(" ")} ${b.discovery?.source ?? ""}`.toLowerCase();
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

/** How a licence reads in the list: a free one (redistributable), one nobody could tell (`unclear`) or "link only". */
export function licenceTone(b: Soundbank): "free" | "attribution" | "restricted" | "unclear" {
  if (b.discovery?.class === "unclear") return "unclear";
  if (!b.licence.redistributable) return "restricted";
  return b.attribution && b.licence.id !== "CC0-1.0" ? "attribution" : "free";
}

export const CLASS_LABEL: Record<LicenceClass, string> = {
  open: "Open licence",
  restricted: "Restricted",
  unclear: "Unclear",
};

/** What a discovered bank offers the user: download it, or go to the source. */
export function discoveredAction(b: Soundbank): "get" | "source" | null {
  if (!b.discovery) return null;
  return b.downloadable ? "get" : "source";
}

/** A web link only (the scraper's links come from other people's pages): `https:`/`http:` or nothing. */
export function safeHref(u: string | null | undefined): string | null {
  if (!u) return null;
  try {
    const p = new URL(u);
    return p.protocol === "https:" || p.protocol === "http:" ? p.href : null;
  } catch {
    return null;
  }
}

export interface SourceGroup {
  source: string;
  name: string;
  site: string | null;
  banks: Soundbank[];
}

/** The banks grouped by the source that found them, sources in the order given (then unknown ones). */
export function groupBySource(banks: Soundbank[], sources: DiscoverySource[]): SourceGroup[] {
  const groups = new Map<string, SourceGroup>();
  for (const s of sources) groups.set(s.id, { source: s.id, name: s.name, site: s.site, banks: [] });
  for (const b of banks) {
    const id = b.discovery?.source ?? "other";
    if (!groups.has(id)) groups.set(id, { source: id, name: id, site: null, banks: [] });
    groups.get(id)!.banks.push(b);
  }
  return [...groups.values()].filter((g) => g.banks.length > 0);
}

/** The line shown while discovery runs, or the last run's outcome. */
export function discoveryText(p: DiscoveryProgress | null | undefined): string {
  if (!p) return "";
  if (p.state === "running") return p.source ? `Searching ${p.source} (${p.done + 1}/${p.total})…` : "Starting…";
  if (p.state === "failed") return `Discovery failed: ${p.error}`;
  const added = p.reports.reduce((n, r) => n + r.added, 0);
  const found = p.reports.reduce((n, r) => n + r.found, 0);
  const bad = p.reports.filter((r) => r.status !== "ok").length;
  return `Found ${found} (${added} new)${bad ? `, ${bad} source${bad > 1 ? "s" : ""} had trouble` : ""}`;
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

/** A bank's format as it is called: SF2, SFZ or WAV. */
export const formatName = (format: SoundbankFormat): string => (format === "wav_folder" ? "WAV" : format.toUpperCase());

/** A bank's name without the format some end in ("Kalimba, SFZ"): the format has its own place. */
export const plainName = (name: string): string => name.replace(/,\s*(SFZ|SF2|WAV)(\+FLAC)?$/i, "");
