// The browser's tree: devices by role and category, filtered by a search, flattened to rows
// for rendering and keyboard navigation. Pure.

import type { DeviceInfo, DeviceInfoWithPresets } from "../../api/types";

export type RowType = "section" | "category" | "device" | "preset";

export interface Row {
  key: string;
  type: RowType;
  depth: number;
  label: string;
  role: DeviceInfo["role"];
  /** Devices under a section or category; presets under a device. */
  count?: number;
  info?: DeviceInfoWithPresets;
  preset?: string;
  /** Has children and shows them. */
  open?: boolean;
  /** A hosted plugin's format, shown as a badge: "CLAP", "VST3", "LV2". */
  badge?: string;
}

/** Built-in devices by category, then hosted plugins (by vendor) in their own sections. */
const SECTIONS: { role: DeviceInfo["role"]; label: string; plugins: boolean }[] = [
  { role: "instrument", label: "Instruments", plugins: false },
  { role: "effect", label: "Effects", plugins: false },
  { role: "instrument", label: "Plugin instruments", plugins: true },
  { role: "effect", label: "Plugin effects", plugins: true },
];

const FORMAT_LABELS: Record<string, string> = { clap: "CLAP", vst3: "VST3", lv2: "LV2" };

/** "CLAP", "VST3" or "LV2" for a hosted plugin. */
export function formatLabel(info: DeviceInfoWithPresets): string | undefined {
  return info.plugin ? (FORMAT_LABELS[info.plugin.format] ?? info.plugin.format.toUpperCase()) : undefined;
}

const words = (q: string) => q.toLowerCase().split(/\s+/).filter(Boolean);

/** Whether every word of the search is found in the device's own text. */
export function deviceMatches(info: DeviceInfoWithPresets, ws: readonly string[]): boolean {
  const plugin = info.plugin ? ` ${info.plugin.vendor} ${info.plugin.format}` : "";
  const text = `${info.name} ${info.kind} ${info.category} ${info.description}${plugin}`.toLowerCase();
  return ws.every((w) => text.includes(w));
}

/** Presets whose name or tags hold every word (or, with the device's own text, the rest). */
export function presetMatches(info: DeviceInfoWithPresets, ws: readonly string[]): string[] {
  const own = `${info.name} ${info.kind} ${info.category}`.toLowerCase();
  return (info.presets ?? [])
    .filter((p) => {
      const text = `${p.name} ${(p.tags ?? []).join(" ")}`.toLowerCase();
      return ws.some((w) => text.includes(w)) && ws.every((w) => text.includes(w) || own.includes(w));
    })
    .map((p) => p.name);
}

/**
 * The rows to show. Sections and categories start open, devices closed; `flipped` holds the
 * keys the user toggled. A search opens everything that matches and lists matching presets.
 */
export function buildRows(devices: readonly DeviceInfoWithPresets[], query: string, flipped: ReadonlySet<string>): Row[] {
  const ws = words(query);
  const searching = ws.length > 0;
  const rows: Row[] = [];
  for (const sec of SECTIONS) {
    const byCat = new Map<string, { info: DeviceInfoWithPresets; presets: string[]; self: boolean }[]>();
    for (const d of devices) {
      if (d.role !== sec.role || !!d.plugin !== sec.plugins) continue;
      const self = !searching || deviceMatches(d, ws);
      const presets = searching ? presetMatches(d, ws) : [];
      if (!self && presets.length === 0) continue;
      const cat = sec.plugins ? d.plugin?.vendor || "Unknown vendor" : d.category || "Other";
      byCat.set(cat, [...(byCat.get(cat) ?? []), { info: d, presets, self }]);
    }
    const total = [...byCat.values()].reduce((n, l) => n + l.length, 0);
    if ((searching || sec.plugins) && total === 0) continue;
    const secKey = sec.plugins ? `sec:plugin:${sec.role}` : `sec:${sec.role}`;
    const secOpen = searching || !flipped.has(secKey);
    rows.push({ key: secKey, type: "section", depth: 0, label: sec.label, role: sec.role, count: total, open: secOpen });
    if (!secOpen) continue;
    for (const [cat, list] of [...byCat.entries()].sort(([a], [b]) => a.localeCompare(b))) {
      const catKey = sec.plugins ? `cat:plugin:${sec.role}:${cat}` : `cat:${sec.role}:${cat}`;
      const catOpen = searching || !flipped.has(catKey);
      rows.push({ key: catKey, type: "category", depth: 1, label: cat, role: sec.role, count: list.length, open: catOpen });
      if (!catOpen) continue;
      for (const { info, presets } of list.sort((a, b) => a.info.name.localeCompare(b.info.name))) {
        const devKey = `dev:${info.kind}`;
        const all = (info.presets ?? []).map((p) => p.name);
        // A search shows the presets it matched; a device opened by hand shows all of them.
        const shown = flipped.has(devKey) ? all : presets;
        rows.push({
          key: devKey,
          type: "device",
          depth: 2,
          label: info.name,
          role: sec.role,
          info,
          count: all.length,
          open: shown.length > 0,
          badge: formatLabel(info),
        });
        for (const name of shown) {
          rows.push({ key: `pre:${info.kind}:${name}`, type: "preset", depth: 3, label: name, role: sec.role, info, preset: name });
        }
      }
    }
  }
  return rows;
}

/**
 * The row Enter adds from the search field: the one whose name answers the words best, so "plate"
 * adds the Plate reverb and not a device above it that only mentions a plate. After the devices, a
 * preset whose name ends in the words: "piano" is a Digital Piano before a compressor's Piano
 * Smooth. Ties go to the first, so an instrument before an effect.
 */
export function bestMatch(rows: readonly Row[], query: string): Row | null {
  const q = query.trim().toLowerCase();
  const ws = words(query);
  const score = (r: Row) => {
    const name = r.label.toLowerCase();
    if (name === q) return 0;
    const inWords = ws.every((w) => name.split(/[^\p{L}\p{N}]+/u).some((n) => n.startsWith(w)));
    if (r.type === "device" && inWords) return name.startsWith(q) ? 1 : 2;
    if (name.endsWith(` ${q}`)) return 3;
    if (name.startsWith(q)) return 4;
    if (inWords) return 5;
    if (ws.every((w) => name.includes(w))) return 6;
    // By a preset's tags, a device's description; a device only there for its presets comes last.
    if (r.type === "preset") return 7;
    return r.info && deviceMatches(r.info, ws) ? 8 : 9;
  };
  let best: Row | null = null;
  for (const r of rows) {
    if (r.type !== "device" && r.type !== "preset") continue;
    if (!best || score(r) < score(best)) best = r;
  }
  return best;
}

/** The row `delta` steps from `key` (clamped), for arrow keys; the first row when `key` is gone. */
export function stepRow(rows: readonly Row[], key: string | null, delta: number): Row | null {
  if (rows.length === 0) return null;
  const i = key === null ? -1 : rows.findIndex((r) => r.key === key);
  if (i < 0) return rows[0];
  return rows[Math.max(0, Math.min(rows.length - 1, i + delta))];
}

/** The row that contains `row` (its category, section or device), for Left. */
export function parentRow(rows: readonly Row[], row: Row): Row | null {
  const i = rows.findIndex((r) => r.key === row.key);
  for (let j = i - 1; j >= 0; j--) if (rows[j].depth < row.depth) return rows[j];
  return null;
}
