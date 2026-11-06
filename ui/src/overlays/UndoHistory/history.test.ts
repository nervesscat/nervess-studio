import { describe, expect, it } from "vitest";
import type { ActionEntry } from "../../api/types";
import { fromHistory, historyRows, undoStack } from "./history";

let seq = 0;
function entry(action: ActionEntry["action"], extra: Partial<ActionEntry> = {}): ActionEntry {
  seq += 1;
  return {
    seq,
    at_ms: seq * 10,
    actor: { kind: "human", name: "human" },
    source: "ui",
    action,
    project: "Song",
    tempo_bpm: 120,
    ...extra,
  };
}
const cmd = (name: string, extra: Partial<ActionEntry> = {}) =>
  entry("command", { command: { type: "set_project_name", name } as ActionEntry["command"], ...extra });
const ev = (what: string) => entry("event", { what });
const names = (steps: { entries: ActionEntry[] }[]) =>
  steps.map((s) => s.entries.map((e) => (e.command as unknown as { name: string }).name).join("+"));

describe("undoStack", () => {
  it("pushes commands, moves undone steps to the redo stack and back", () => {
    const s = undoStack([ev("project_loaded"), cmd("a"), cmd("b"), cmd("c"), entry("undo"), entry("undo"), entry("redo")]);
    expect(names(s.done)).toEqual(["a", "b"]);
    expect(names(s.undone)).toEqual(["c"]);
    expect(s.position).toBe(2);
    expect(s.fromLoad).toBe(true);
  });

  it("a new command clears the redo stack; undo past the bottom does nothing", () => {
    const s = undoStack([ev("session_start"), cmd("a"), entry("undo"), entry("undo"), entry("redo"), entry("undo"), cmd("b")]);
    expect(names(s.done)).toEqual(["b"]);
    expect(s.undone).toEqual([]);
  });

  it("replays in seq order whatever order the entries come in", () => {
    const es = [ev("project_loaded"), cmd("a"), cmd("b"), entry("undo")];
    expect(names(undoStack([...es].reverse()).done)).toEqual(["a"]);
  });

  it("loading a project starts the history afresh; rejections and other events change nothing", () => {
    const s = undoStack([
      cmd("old"),
      ev("project_loaded"),
      cmd("a"),
      entry("rejected", { command: { type: "set_project_name", name: "x" } as ActionEntry["command"], at_ms: 999 }),
      ev("play"),
      cmd("b"),
    ]);
    expect(names(s.done)).toEqual(["a", "b"]);
    expect(s.fromLoad).toBe(true);
    expect(undoStack([cmd("a")]).fromLoad).toBe(false);
    expect(undoStack([ev("project_loaded"), cmd("a"), ev("logging_resumed"), cmd("b")]).fromLoad).toBe(false);
  });

  it("a batch (same actor, source and millisecond) is one step; an undo between splits it", () => {
    const t = 50_000;
    const s = undoStack([
      ev("project_loaded"),
      cmd("a", { at_ms: t }),
      cmd("b", { at_ms: t }),
      cmd("c", { at_ms: t, actor: { kind: "agent", name: "bot" }, source: "mcp" }),
      cmd("d", { at_ms: t + 1 }),
      entry("undo", { at_ms: t + 1 }),
      cmd("e", { at_ms: t + 1 }),
    ]);
    expect(names(s.done)).toEqual(["a+b", "c", "e"]);
  });

  it("follows `joins` when the log records it, whatever the times", () => {
    const s = undoStack([
      ev("project_loaded"),
      cmd("a", { at_ms: 1, joins: false }),
      cmd("b", { at_ms: 2, joins: true }),
      cmd("c", { at_ms: 2, joins: false }),
      cmd("d", { at_ms: 2, joins: false }),
    ]);
    expect(names(s.done)).toEqual(["a+b", "c", "d"]);
  });
});

describe("historyRows", () => {
  it("lists redo steps on top, the current step, older steps, then the base", () => {
    const s = undoStack([ev("project_loaded"), cmd("a"), cmd("b"), cmd("c"), entry("undo"), entry("undo")]);
    const rows = historyRows(s);
    expect(rows.map((r) => [r.position, r.state])).toEqual([
      [3, "undone"],
      [2, "undone"],
      [1, "current"],
      [0, "base"],
    ]);
    expect(names([rows[0].step!, rows[1].step!])).toEqual(["c", "b"]);
    expect(historyRows(undoStack([])).map((r) => r.state)).toEqual(["current"]);
  });
});

describe("fromHistory", () => {
  it("splits the session's steps at its position, keeping labels and counts", () => {
    const step = (label: string, n: number) => ({
      label,
      actor: { kind: "human" as const, name: "human" },
      source: "ui" as const,
      at_ms: 5,
      commands: Array.from({ length: n }, () => ({ type: "set_project_name", name: label }) as ActionEntry["command"] & object),
      count: n,
      named: label === "Named",
    });
    const s = fromHistory({ position: 2, steps: [step("a", 1), step("Named", 3), step("c", 1), step("d", 1)], truncated: false, revision: 9 });
    expect(names(s.done)).toEqual(["a", "Named+Named+Named"]);
    expect(names(s.undone)).toEqual(["d", "c"]);
    expect(s.done[1]).toMatchObject({ label: "Named", named: true, count: 3 });
    expect(s.fromLoad).toBe(true);
    const rows = historyRows(s);
    expect(rows.map((r) => [r.position, r.state])).toEqual([
      [4, "undone"],
      [3, "undone"],
      [2, "current"],
      [1, "done"],
      [0, "base"],
    ]);
    expect(fromHistory({ position: 0, steps: [], truncated: true, revision: 0 }).fromLoad).toBe(false);
  });
});
