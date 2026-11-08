import { describe, expect, it } from "vitest";
import { flags, label, moveCommands, parseEntry, removeCommand, setCommand } from "./tempoLane";

describe("tempo lane", () => {
  it("shows the start and every change in time order", () => {
    const f = flags(120, [4, 4], [{ beat: 16, bpm: 140 }], [{ beat: 16, numerator: 7, denominator: 8 }, { beat: 8, numerator: 3, denominator: 4 }]);
    expect(f.map(label)).toEqual(["120 · 4/4", "3/4", "♩140", "7/8"]);
  });

  it("reads a typed tempo or meter", () => {
    expect(parseEntry("140")).toEqual({ bpm: 140 });
    expect(parseEntry("92,5")).toEqual({ bpm: 92.5 });
    expect(parseEntry(" 7 / 8 ")).toEqual({ sig: [7, 8] });
    for (const bad of ["", "abc", "5", "1000", "7/6", "0/4"]) expect(parseEntry(bad)).toBeNull();
  });

  it("sets the start at beat 0 and adds changes after it", () => {
    expect(setCommand({ bpm: 90 }, 0)).toEqual({ type: "set_tempo", bpm: 90 });
    expect(setCommand({ sig: [6, 8] }, 0)).toEqual({ type: "set_time_signature", numerator: 6, denominator: 8 });
    expect(setCommand({ bpm: 90 }, 8)).toEqual({ type: "add_tempo_change", beat: 8, bpm: 90 });
    expect(setCommand({ sig: [5, 4] }, 8)).toEqual({ type: "add_meter_change", beat: 8, numerator: 5, denominator: 4 });
  });

  it("moves and removes changes, never the start", () => {
    const [start, meter] = flags(120, [4, 4], [], [{ beat: 8, numerator: 3, denominator: 4 }]);
    expect(removeCommand(start)).toBeNull();
    expect(moveCommands(start, 4)).toBeNull();
    expect(moveCommands(meter, 8)).toBeNull();
    expect(moveCommands(meter, 12)).toEqual([
      { type: "remove_meter_change", beat: 8 },
      { type: "add_meter_change", beat: 12, numerator: 3, denominator: 4 },
    ]);
  });
});
