// The Export dialog's form: its options, the ones remembered between exports, and the
// `POST /api/export` body they make.

import type {
  ExportBitDepth,
  ExportFormat,
  ExportMetadata,
  ExportPreset,
  ExportRequest,
  Id,
  Project,
  Track,
} from "../../api/types";

/** Mix, stems, both, or one file per marker section. */
export type What = "mix" | "stems" | "both" | "sections";
export type RangeKind = "song" | "loop" | "selection";
export type NormalizeMode = "none" | "peak" | "lufs";
export type Dither = "none" | "tpdf" | "shaped";

export const SAMPLE_RATES = [44100, 48000, 88200, 96000, 176400, 192000] as const;

/** Loudness targets people deliver to, with the true-peak ceiling each asks for. */
export const LUFS_PRESETS = [
  { name: "Spotify", lufs: -14, true_peak_db: -1 },
  { name: "Apple", lufs: -16, true_peak_db: -1 },
  { name: "Broadcast", lufs: -23, true_peak_db: -1 },
] as const;

/** Text tags as the form edits them (`track_number` as typed). */
export type MetaFields = Required<{ [K in Exclude<keyof ExportMetadata, "track_number">]: string }> & {
  track_number: string;
};

export interface ExportOptions {
  what: What;
  /** Stems to write; null: the server's default (top-level unmuted tracks and the returns). */
  tracks: Id[] | null;
  masterFx: boolean;
  sameGainAsMix: boolean;
  range: RangeKind;
  fromBeats: number;
  toBeats: number;
  format: string;
  bitDepth: ExportBitDepth;
  bitrateKbps: number;
  sampleRate: number;
  dither: Dither;
  normalize: NormalizeMode;
  peakDb: number;
  lufs: number;
  truePeakDb: number;
  limit: boolean;
  tailSeconds: number;
  /** Fold the tail back onto the start, so a loop repeats without a gap. */
  wrapTail: boolean;
  channels: "mono" | "stereo";
  meta: MetaFields;
  path: string;
}

export const EMPTY_META: MetaFields = {
  title: "",
  artist: "",
  album: "",
  album_artist: "",
  date: "",
  genre: "",
  comment: "",
  composer: "",
  copyright: "",
  isrc: "",
  track_number: "",
  cover: "",
};

export const DEFAULT_OPTIONS: ExportOptions = {
  what: "mix",
  tracks: null,
  masterFx: true,
  sameGainAsMix: true,
  range: "song",
  fromBeats: 0,
  toBeats: 16,
  format: "wav",
  bitDepth: "24",
  bitrateKbps: 320,
  sampleRate: 48000,
  dither: "tpdf",
  normalize: "none",
  peakDb: -1,
  lufs: -14,
  truePeakDb: -1,
  limit: true,
  tailSeconds: 2,
  wrapTail: false,
  channels: "stereo",
  meta: EMPTY_META,
  path: "",
};

const KEY = "nervess.export.v1";

/** The song options are remembered for: its file, or its name while it has none. */
export const songOf = (p: Pick<Project, "name" | "file"> | null): string => p?.file?.path ?? `unsaved:${p?.name ?? ""}`;

/**
 * What is remembered: everything but what belongs to one project (title, track ids). Of another
 * song's options its file name, its bars and its codes stay behind too: an export under the same
 * name would take the place of that song's file.
 */
export function loadOptions(song = "", storage: Pick<Storage, "getItem"> | undefined = globalThis.localStorage): ExportOptions {
  try {
    const raw = storage?.getItem(KEY);
    if (!raw) return DEFAULT_OPTIONS;
    const { song: of, ...saved } = JSON.parse(raw) as Partial<ExportOptions> & { song?: string };
    const other =
      of === song
        ? {}
        : {
            path: folderOf(saved.path ?? ""),
            range: saved.range === "selection" ? ("song" as const) : (saved.range ?? DEFAULT_OPTIONS.range),
          };
    return {
      ...DEFAULT_OPTIONS,
      ...saved,
      ...other,
      tracks: null,
      meta: { ...EMPTY_META, ...(saved.meta ?? {}), title: "", ...(of === song ? {} : { isrc: "", track_number: "" }) },
    };
  } catch {
    return DEFAULT_OPTIONS;
  }
}

export function saveOptions(o: ExportOptions, song = "", storage: Pick<Storage, "setItem"> | undefined = globalThis.localStorage) {
  try {
    const { tracks: _t, ...rest } = o;
    storage?.setItem(KEY, JSON.stringify({ ...rest, song, meta: { ...o.meta, title: "" } }));
  } catch {
    // Private window or full storage: the options are just not remembered.
  }
}

/** An ISRC without its hyphens, upper case: `CC-XXX-YY-NNNNN`. */
export const isrcOf = (s: string) => s.replace(/[\s-]/g, "").toUpperCase();
export const ISRC_SHAPE = /^[A-Z]{2}[A-Z0-9]{3}\d{7}$/;
export const isrcOk = (s: string) => s.trim() === "" || ISRC_SHAPE.test(isrcOf(s));

/** The stems the server writes when none are named: top-level unmuted tracks, and every return. */
export function defaultStems(tracks: readonly Track[]): Id[] {
  return tracks.filter((t) => t.kind === "return" || (!t.group && !t.mute)).map((t) => t.id);
}

/** The tracks for the checklist, each group followed by the tracks in it (`depth` 1). */
export function stemRows(tracks: readonly Track[]): { track: Track; depth: number }[] {
  const ids = new Set(tracks.map((t) => t.id));
  const out: { track: Track; depth: number }[] = [];
  const walk = (parent: Id | null, depth: number) => {
    for (const t of tracks) {
      const p = t.group != null && ids.has(t.group) ? t.group : null;
      if (p !== parent) continue;
      out.push({ track: t, depth });
      if (t.kind === "group") walk(t.id, depth + 1);
    }
  };
  walk(null, 0);
  return out;
}

/** The selected clips' span, else the loop, else the first four bars: where a selection starts. */
export function selectionSpan(project: Project | null, clips: readonly Id[]): [number, number] | null {
  if (!project) return null;
  const sel = project.clips.filter((c) => clips.includes(c.id));
  if (sel.length) return [Math.min(...sel.map((c) => c.start)), Math.max(...sel.map((c) => c.start + c.length))];
  return project.loop_region;
}

export const formatById = (formats: readonly ExportFormat[], id: string) => formats.find((f) => f.id === id) ?? null;

/** True when the format writes PCM at a bit depth that is worth dithering to. */
export const showsDither = (fmt: ExportFormat | null, depth: ExportBitDepth) =>
  !!fmt && !fmt.lossy && (depth === "16" || depth === "24");

/** Options made to fit the formats the server offers (a remembered format may be gone). */
export function fitToFormats(o: ExportOptions, formats: readonly ExportFormat[]): ExportOptions {
  if (!formats.length) return o;
  const fmt = formatById(formats, o.format) ?? formats[0];
  let { bitDepth, bitrateKbps } = o;
  if (fmt.bit_depths.length && !fmt.bit_depths.includes(bitDepth)) {
    bitDepth = fmt.bit_depths.includes("24") ? "24" : fmt.bit_depths[0];
  }
  if (fmt.bitrates_kbps.length && !fmt.bitrates_kbps.includes(bitrateKbps)) {
    // The nearest offered bitrate.
    bitrateKbps = fmt.bitrates_kbps.reduce((a, b) => (Math.abs(b - bitrateKbps) < Math.abs(a - bitrateKbps) ? b : a));
  }
  return fmt.id === o.format && bitDepth === o.bitDepth && bitrateKbps === o.bitrateKbps
    ? o
    : { ...o, format: fmt.id, bitDepth, bitrateKbps };
}

/** What stops the export, as a sentence; null when it can go. */
export function problem(o: ExportOptions, project: Project | null, formats: readonly ExportFormat[]): string | null {
  if (!project) return "No project is open.";
  if (!formatById(formats, o.format)) return "The studio offers no format to export to.";
  // Sections are cut at the markers: a range or a track chosen for another render does not count.
  const sections = o.what === "sections";
  if (!sections && o.range === "loop" && !project.loop_region) return "No loop region is set.";
  if (!sections && o.range === "selection" && !(o.toBeats > o.fromBeats)) return "The range must end after it starts.";
  if (!sections && o.range === "selection" && o.fromBeats < 0) return "The range cannot start before the song.";
  if (o.what !== "mix" && !sections && o.tracks && o.tracks.length === 0) return "Pick at least one track to export as a stem.";
  if (!isrcOk(o.meta.isrc)) return "ISRC should look like CC-XXX-YY-NNNNN (12 letters and digits).";
  if (o.meta.track_number.trim() && !/^\d+$/.test(o.meta.track_number.trim())) return "Track number must be a whole number.";
  if (!(o.tailSeconds >= 0)) return "Tail must be 0 s or more.";
  if (sections && project.markers.length === 0) return "The project has no markers to export as sections.";
  return null;
}

/**
 * The form after a preset is picked: its format, level, range, tail and stem options. Tags,
 * the output path and the chosen tracks stay as they are.
 */
export function applyPreset(o: ExportOptions, p: ExportPreset): ExportOptions {
  const po = p.options;
  const range: Pick<ExportOptions, "range" | "fromBeats" | "toBeats"> =
    po.range.kind === "selection"
      ? { range: "selection", fromBeats: po.range.from_beats, toBeats: po.range.to_beats }
      : { range: po.range.kind, fromBeats: o.fromBeats, toBeats: o.toBeats };
  const n = po.normalize;
  const normalize: Pick<ExportOptions, "normalize" | "peakDb" | "lufs" | "truePeakDb" | "limit"> =
    n.mode === "peak"
      ? { normalize: "peak", peakDb: n.db, lufs: o.lufs, truePeakDb: o.truePeakDb, limit: o.limit }
      : n.mode === "lufs"
        ? { normalize: "lufs", peakDb: o.peakDb, lufs: n.lufs, truePeakDb: n.true_peak_db, limit: n.limit }
        : { normalize: "none", peakDb: o.peakDb, lufs: o.lufs, truePeakDb: o.truePeakDb, limit: o.limit };
  return {
    ...o,
    ...range,
    ...normalize,
    what: p.kind === "stems" ? (p.stems?.mix ? "both" : "stems") : "mix",
    masterFx: p.stems?.master_fx ?? o.masterFx,
    sameGainAsMix: p.stems?.same_gain_as_mix ?? o.sameGainAsMix,
    format: po.format,
    bitDepth: po.bit_depth,
    bitrateKbps: po.bitrate_kbps ?? o.bitrateKbps,
    sampleRate: po.sample_rate,
    dither: po.dither,
    tailSeconds: po.tail_seconds,
    wrapTail: po.wrap_tail,
    channels: po.channels,
  };
}

/** The `POST /api/export` body for the form. */
export function buildRequest(o: ExportOptions, formats: readonly ExportFormat[]): ExportRequest {
  const fmt = formatById(formats, o.format);
  const lossy = !!fmt?.lossy;
  const metadata: ExportMetadata = {};
  for (const [k, v] of Object.entries(o.meta) as [keyof MetaFields, string][]) {
    const t = v.trim();
    if (!t) continue;
    if (k === "track_number") metadata.track_number = Number(t);
    else if (k === "isrc") metadata.isrc = isrcOf(t);
    else metadata[k] = t;
  }
  const req: ExportRequest = {
    kind: o.what === "sections" ? "sections" : o.what === "mix" ? "mix" : "stems",
    range:
      o.range === "selection"
        ? { kind: "selection", from_beats: o.fromBeats, to_beats: o.toBeats }
        : { kind: o.range },
    format: o.format,
    bit_depth: o.bitDepth,
    sample_rate: o.sampleRate,
    dither: showsDither(fmt, o.bitDepth) ? o.dither : "none",
    normalize:
      o.normalize === "peak"
        ? { mode: "peak", db: o.peakDb }
        : o.normalize === "lufs"
          ? { mode: "lufs", lufs: o.lufs, true_peak_db: o.truePeakDb, limit: o.limit }
          : { mode: "none" },
    tail_seconds: o.tailSeconds,
    channels: o.channels,
    metadata,
  };
  if (lossy) req.bitrate_kbps = o.bitrateKbps;
  if (o.wrapTail) req.wrap_tail = true;
  const path = o.path.trim();
  if (path) req.path = path;
  if (req.kind === "stems") {
    req.stems = {
      ...(o.tracks ? { tracks: o.tracks } : {}),
      master_fx: o.masterFx,
      mix: o.what === "both",
      same_gain_as_mix: o.sameGainAsMix,
    };
  }
  return req;
}

/** The file a typed path ends in ("song.wav"), or "" for a folder. */
const fileOf = (path: string) => /(?:^|[\\/])([^\\/]+\.[a-z0-9]{2,5})$/i.exec(path.trim())?.[1] ?? "";

/** The folder a typed path names, to start browsing at: "" (the studio's own) for a bare name. */
export function folderOf(path: string): string {
  const p = path.trim();
  const dir = fileOf(p) ? p.slice(0, -fileOf(p).length) : p;
  return /^([\\/]|[a-z]:)/i.test(dir) ? dir.replace(/(.)[\\/]+$/, "$1") : "";
}

/** `path` moved into `folder`: a mix keeps the file name that was typed. */
export function intoFolder(path: string, folder: string, what: ExportOptions["what"]): string {
  const file = what === "mix" ? fileOf(path) : "";
  return file ? `${folder.replace(/[\\/]+$/, "")}/${file}` : folder;
}
