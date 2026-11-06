// The MIDI monitor's logic: message categories and filters, the decoded and hex columns, and
// merging polled pages into the shown list. Pure (no DOM).

import type { MidiKind, MidiMonitorPage, MonitoredMidi } from "../../api/types";
import { noteName } from "../../lib/keyboardPiano";

/** The filter groups, in toolbar order. */
export const CATEGORIES = ["notes", "cc", "bend", "pressure", "program", "other"] as const;
export type Category = (typeof CATEGORIES)[number];

export const CATEGORY_LABELS: Record<Category, string> = {
  notes: "Notes",
  cc: "CC",
  bend: "Bend",
  pressure: "Pressure",
  program: "Program",
  other: "Clock/SysEx/other",
};

export function categoryOf(kind: MidiKind): Category {
  switch (kind) {
    case "note_on":
    case "note_off":
      return "notes";
    case "control_change":
      return "cc";
    case "pitch_bend":
      return "bend";
    case "poly_pressure":
    case "channel_pressure":
      return "pressure";
    case "program_change":
      return "program";
    default:
      return "other";
  }
}

export interface MonitorFilter {
  /** Categories shown. */
  categories: ReadonlySet<Category>;
  /** One port's id, or null for every port. */
  port: string | null;
}

export const ALL_CATEGORIES: ReadonlySet<Category> = new Set(CATEGORIES);

export function matches(m: MonitoredMidi, f: MonitorFilter): boolean {
  return f.categories.has(categoryOf(m.kind)) && (f.port === null || m.port === f.port);
}

export const filterMessages = (list: readonly MonitoredMidi[], f: MonitorFilter) => list.filter((m) => matches(m, f));

/** Short names for the kind column. */
const KIND_LABELS: Record<MidiKind, string> = {
  note_on: "Note on",
  note_off: "Note off",
  poly_pressure: "Poly AT",
  control_change: "CC",
  program_change: "Program",
  channel_pressure: "Chan AT",
  pitch_bend: "Bend",
  sysex: "SysEx",
  time_code: "MTC",
  song_position: "Song pos",
  song_select: "Song sel",
  tune_request: "Tune req",
  clock: "Clock",
  start: "Start",
  continue: "Continue",
  stop: "Stop",
  active_sensing: "Act. sense",
  reset: "Reset",
  unknown: "?",
};

export const kindLabel = (kind: MidiKind) => KIND_LABELS[kind] ?? kind;

/** The channel column: "1".."16", or "" for system messages. */
export const channelOf = (m: MonitoredMidi): string => ("channel" in m ? String(m.channel) : "");

/** The decoded data column. */
export function describeData(m: MonitoredMidi): string {
  switch (m.kind) {
    case "note_on":
      return `${noteName(m.note)} (${m.note}) vel ${m.velocity}${m.velocity === 0 ? " = off" : ""}`;
    case "note_off":
      return `${noteName(m.note)} (${m.note}) vel ${m.velocity}`;
    case "poly_pressure":
      return `${noteName(m.note)} (${m.note}) = ${m.value}`;
    case "control_change":
      return `CC ${m.cc} = ${m.value}`;
    case "program_change":
      return `${m.program + 1} (${m.program})`;
    case "channel_pressure":
      return String(m.value);
    case "pitch_bend":
      return m.value > 0 ? `+${m.value}` : String(m.value);
    case "sysex":
      return `${m.length} bytes`;
    case "time_code":
    case "song_select":
      return String(m.value);
    case "song_position":
      return `${m.value} (${(m.value / 4).toFixed(2)} beats)`;
    default:
      return "";
  }
}

/** The bytes as hex ("90 3C 64"), with an ellipsis when the studio kept only the start. */
export function hexOf(m: Pick<MonitoredMidi, "bytes" | "length">): string {
  const hex = m.bytes.map((b) => b.toString(16).toUpperCase().padStart(2, "0")).join(" ");
  return m.length > m.bytes.length ? `${hex} … (${m.length} bytes)` : hex;
}

/** The time column: seconds since the studio started, to the millisecond. */
export const timeOf = (m: MonitoredMidi) => (m.at_ms / 1000).toFixed(3);

/** How many messages the panel keeps. */
export const KEEP = 2000;

export interface MonitorView {
  messages: MonitoredMidi[];
  /** The `since` to poll with. */
  since: number;
  /** Messages the studio dropped before the panel could fetch them (since the last clear). */
  dropped: number;
}

export const EMPTY_VIEW: MonitorView = { messages: [], since: 0, dropped: 0 };

/**
 * Adds one polled page to the view, oldest first, keeping the last `keep`. A page whose `next`
 * is behind the view's `since` comes from a restarted studio: the view starts over with it.
 */
export function mergePage(view: MonitorView, page: MidiMonitorPage, keep = KEEP): MonitorView {
  if (page.next < view.since) return { messages: page.messages.slice(-keep), since: page.next, dropped: page.dropped };
  if (page.messages.length === 0 && page.dropped === 0) return view.since === page.next ? view : { ...view, since: page.next };
  const fresh = page.messages.filter((m) => m.seq > view.since);
  const all = fresh.length ? [...view.messages, ...fresh] : view.messages;
  return { messages: all.length > keep ? all.slice(-keep) : all, since: page.next, dropped: view.dropped + page.dropped };
}

/** Clears what is shown; the next poll carries on after what was already seen. */
export const cleared = (view: MonitorView): MonitorView => ({ messages: [], since: view.since, dropped: 0 });
