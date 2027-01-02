// Pure helpers for the preset browser: favourite keys, factory and user presets as one list,
// search and filters, templates by genre, and which device a preset would apply to.

import type {
  ChainPreset,
  Device,
  DeviceInfoWithPresets,
  FavKey,
  Id,
  ListedUserPreset,
  Project,
  Template,
} from "../../api/types";

export const deviceKey = (kind: string, name: string): FavKey => `device:${kind}:${name}`;
export const chainKey = (name: string): FavKey => `chain:${name}`;
export const templateKey = (name: string): FavKey => `template:${name}`;

/** A device preset as the browser lists it: a factory one (from the device) or the user's. */
export interface PresetEntry {
  key: FavKey;
  kind: string;
  /** The device's display name ("FM4"), or the kind when the device is unknown. */
  device: string;
  name: string;
  tags: string[];
  /** The user's category; empty for factory presets and unsorted user ones. */
  category: string;
  source: "factory" | "user";
  favourite: boolean;
}

/** Factory presets of every device, then the user's, each sorted by device then name. */
export function presetEntries(
  devices: readonly DeviceInfoWithPresets[],
  user: readonly ListedUserPreset[],
  favourites: ReadonlySet<string>,
): PresetEntry[] {
  const deviceName = new Map(devices.map((d) => [d.kind, d.name]));
  const out: PresetEntry[] = [];
  for (const d of devices) {
    for (const p of d.presets ?? []) {
      const key = deviceKey(d.kind, p.name);
      out.push({ key, kind: d.kind, device: d.name, name: p.name, tags: p.tags ?? [], category: "", source: "factory", favourite: favourites.has(key) });
    }
  }
  for (const p of user) {
    const key = deviceKey(p.kind, p.name);
    out.push({
      key,
      kind: p.kind,
      device: deviceName.get(p.kind) ?? p.kind,
      name: p.name,
      tags: p.tags ?? [],
      category: p.category ?? "",
      source: "user",
      favourite: p.favourite || favourites.has(key),
    });
  }
  return out.sort((a, b) => a.device.localeCompare(b.device) || a.name.localeCompare(b.name) || (a.source === "user" ? 1 : -1));
}

export interface PresetFilter {
  /** Words that must each appear in the name, a tag or (for presets) the device's name. */
  query: string;
  /** A device kind, or "" for any. */
  kind: string;
  /** A category, or "" for any. */
  category: string;
  favouritesOnly: boolean;
}

export const NO_FILTER: PresetFilter = { query: "", kind: "", category: "", favouritesOnly: false };

const words = (q: string) => q.toLowerCase().split(/\s+/).filter(Boolean);

/** True when every word of `query` is in one of `fields` (case-insensitive). */
export function matchesQuery(query: string, fields: readonly string[]): boolean {
  const ws = words(query);
  if (!ws.length) return true;
  const hay = fields.map((f) => f.toLowerCase());
  return ws.every((w) => hay.some((h) => h.includes(w)));
}

export function filterPresets(entries: readonly PresetEntry[], f: PresetFilter): PresetEntry[] {
  return entries.filter(
    (e) =>
      (!f.kind || e.kind === f.kind) &&
      (!f.category || e.category === f.category) &&
      (!f.favouritesOnly || e.favourite) &&
      matchesQuery(f.query, [e.name, e.device, ...e.tags]),
  );
}

/** A chain or template with whether it is a favourite. */
export type Faved<T> = T & { favourite: boolean };

export function filterChains(chains: readonly ChainPreset[], favourites: ReadonlySet<string>, f: PresetFilter): Faved<ChainPreset>[] {
  return chains
    .map((c) => ({ ...c, favourite: favourites.has(chainKey(c.name)) }))
    .filter(
      (c) =>
        (!f.category || c.category === f.category) &&
        (!f.favouritesOnly || c.favourite) &&
        matchesQuery(f.query, [c.name, ...(c.tags ?? []), ...(c.instrument ? [c.instrument.name] : [])]),
    )
    .sort((a, b) => a.name.localeCompare(b.name));
}

/** The genre heading user templates without one go under. */
export const NO_GENRE = "My templates";

/** Templates matching `f` (category = genre), by genre (sorted; unsorted last), names sorted. */
export function templatesByGenre(templates: readonly Template[], favourites: ReadonlySet<string>, f: PresetFilter): [string, Faved<Template>[]][] {
  const groups = new Map<string, Faved<Template>[]>();
  for (const t of templates) {
    const genre = t.genre || NO_GENRE;
    const entry = { ...t, favourite: favourites.has(templateKey(t.name)) };
    if (f.category && genre !== f.category) continue;
    if (f.favouritesOnly && !entry.favourite) continue;
    if (!matchesQuery(f.query, [t.name, genre, t.description ?? "", ...(t.tags ?? [])])) continue;
    groups.set(genre, [...(groups.get(genre) ?? []), entry]);
  }
  return [...groups.entries()]
    .sort(([a], [b]) => (a === NO_GENRE ? 1 : b === NO_GENRE ? -1 : a.localeCompare(b)))
    .map(([g, ts]) => [g, ts.sort((a, b) => a.name.localeCompare(b.name))]);
}

/** Distinct non-empty values, sorted. */
export function distinct(values: Iterable<string>): string[] {
  return [...new Set([...values].filter(Boolean))].sort((a, b) => a.localeCompare(b));
}

/** "bass, warm  ,Dark" → ["bass", "warm", "dark"] (the server cleans them the same way). */
export function parseTags(text: string): string[] {
  return distinct(text.split(",").map((t) => t.trim().toLowerCase()));
}

/**
 * The device presets apply to: the selected device wherever it is, else the selected track's
 * instrument. Null when neither exists.
 */
export function targetDevice(project: Project | null, selectedTrack: Id | null, selectedDevice: Id | null): Device | null {
  if (!project) return null;
  if (selectedDevice !== null) {
    for (const t of project.tracks) {
      if (t.instrument?.id === selectedDevice) return t.instrument;
      const fx = t.bus.effects.find((d) => d.id === selectedDevice);
      if (fx) return fx;
    }
    const m = project.master.effects.find((d) => d.id === selectedDevice);
    if (m) return m;
  }
  return project.tracks.find((t) => t.id === selectedTrack)?.instrument ?? null;
}

/** The track a device is on, by name, or "Master". */
export function targetPlace(project: Project | null, device: Id): string {
  return project?.tracks.find((t) => t.instrument?.id === device || t.bus.effects.some((d) => d.id === device))?.name ?? "Master";
}

/** "FM4 + 3 fx", for a chain's summary. */
export function chainSummary(c: ChainPreset): string {
  const fx = c.effects?.length ?? 0;
  const inst = c.instrument?.name ?? "no instrument";
  return fx ? `${inst} + ${fx} fx` : inst;
}

/**
 * Whether Revert may undo an audition: only while the project is still at the revision the
 * audition's apply made, so a plain undo takes back the preset and nothing else.
 */
export function canRevertAudition(auditioned: number | undefined, now: number | undefined): boolean {
  return auditioned !== undefined && now !== undefined && auditioned === now;
}
