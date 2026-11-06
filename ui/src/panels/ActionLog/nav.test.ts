import { describe, expect, it } from "vitest";
import type { ActionEntry } from "../../api/types";
import { moveCursor, relTime, undoIndex, undosBefore as before } from "./nav";

const undosBefore = (log: ActionEntry[], of: ActionEntry[]) => before(undoIndex(log), of);

let seq = 0;
const entry = (action: ActionEntry["action"], at_ms = ++seq * 10): ActionEntry => ({
  seq: ++seq,
  at_ms,
  actor: { kind: "human", name: "human" },
  source: "ui",
  action,
  command: action === "command" ? ({ type: "set_tempo", bpm: 120 } as unknown as ActionEntry["command"]) : undefined,
  project: "p",
  tempo_bpm: 120,
});

describe("moveCursor", () => {
  it("steps, clamps and jumps", () => {
    expect(moveCursor("ArrowDown", -1, 3)).toBe(0);
    expect(moveCursor("ArrowDown", 2, 3)).toBe(2);
    expect(moveCursor("ArrowUp", 0, 3)).toBe(0);
    expect(moveCursor("End", 0, 3)).toBe(2);
    expect(moveCursor("PageDown", 0, 30)).toBe(10);
    expect(moveCursor("a", 0, 3)).toBeNull();
    expect(moveCursor("ArrowDown", 0, 0)).toBeNull();
  });
});

describe("undosBefore", () => {
  it("counts the steps applied since the entry, itself included", () => {
    const a = entry("command");
    const b = entry("command");
    const c = entry("command");
    const log = [a, b, c];
    expect(undosBefore(log, [c])).toBe(1);
    expect(undosBefore(log, [a])).toBe(3);
    // Folded rows go back to before their earliest entry.
    expect(undosBefore(log, [c, b])).toBe(2);
  });
  it("is 0 for undone steps and non-commands", () => {
    const a = entry("command");
    const b = entry("command");
    const u = entry("undo");
    const log = [a, b, u];
    expect(undosBefore(log, [b])).toBe(0);
    expect(undosBefore(log, [u])).toBe(0);
    expect(undosBefore(log, [a])).toBe(1);
  });
});

describe("relTime", () => {
  it("rounds to the largest unit", () => {
    expect(relTime(1000, 2000)).toBe("now");
    expect(relTime(0, 42_000)).toBe("42s");
    expect(relTime(0, 5 * 60_000 + 3000)).toBe("5m");
    expect(relTime(0, 3 * 3_600_000)).toBe("3h");
    expect(relTime(0, 72 * 3_600_000)).toBe("3d");
  });
});
