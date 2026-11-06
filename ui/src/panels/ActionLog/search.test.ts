import { describe, expect, it } from "vitest";
import type { ActionEntry } from "../../api/types";
import { rows, type Filter } from "./describe";
import { haystack, matchesQuery, shownEntries, toJson } from "./search";

const entry = (seq: number, e: Partial<ActionEntry>): ActionEntry => ({
  seq,
  at_ms: seq,
  actor: { kind: "human", name: "human" },
  source: "ui",
  action: "command",
  project: "p",
  tempo_bpm: 120,
  ...e,
});
const ctx = { project: null, devices: [] };
const all: Filter = { actor: "all", kinds: new Set(["edit", "history", "event", "rejected"]), text: "" };

describe("action log text search", () => {
  it("matches the line, command type and event name, case-insensitively, every word", () => {
    const hay = haystack(entry(1, { command: { type: "set_tempo", bpm: 90 } }), "Tempo → 90 BPM");
    expect(matchesQuery(hay, "TEMPO")).toBe(true);
    expect(matchesQuery(hay, "set_tempo")).toBe(true);
    expect(matchesQuery(hay, "set tempo")).toBe(true);
    expect(matchesQuery(hay, "tempo 120")).toBe(false);
    expect(matchesQuery(haystack(entry(2, { action: "event", what: "audition" }), "Auditioned"), "audition")).toBe(true);
  });

  it("filters rows by command type even when the line does not name it", () => {
    const log = [entry(1, { command: { type: "set_tempo", bpm: 90 } }), entry(2, { action: "event", what: "play", detail: {} })];
    expect(rows(log, ctx, { ...all, text: "set_tempo" }).map((r) => r.entry.seq)).toEqual([1]);
    expect(rows(log, ctx, { ...all, text: "PLAY" }).map((r) => r.entry.seq)).toEqual([2]);
  });
});

describe("action log export", () => {
  it("exports every shown entry, folded repeats included, oldest first, as JSON", () => {
    const tempo = (seq: number, bpm: number) => entry(seq, { command: { type: "set_tempo", bpm } });
    const log = [tempo(1, 90), tempo(2, 100), entry(3, { action: "event", what: "play", detail: {} }), tempo(4, 110)];
    const filter: Filter = { ...all, kinds: new Set(["edit"]) };
    const shown = rows(log, ctx, filter);
    // The hidden event does not split the tempo changes: they fold into one shown row.
    expect(shown.map((r) => r.count)).toEqual([3]);
    const out = shownEntries(shown);
    expect(out.map((e) => e.seq)).toEqual([1, 2, 4]);
    const doc = JSON.parse(toJson(out, filter, 42));
    expect(doc).toMatchObject({ exported_at_ms: 42, count: 3, filter: { actor: "all", kinds: ["edit"], text: "" } });
    expect(doc.entries.map((e: ActionEntry) => e.seq)).toEqual([1, 2, 4]);
  });
});
