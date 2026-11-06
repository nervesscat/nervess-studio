import { describe, expect, it } from "vitest";
import type { ParamInfo } from "../../api/types";
import { MACROS, describeChanges, macroAmount, macroTitle } from "./macros";

describe("macro strip", () => {
  it("lists the eight adjectives", () => {
    expect(MACROS.map((m) => m.id)).toEqual(["brighter", "darker", "warmer", "punchier", "wider", "more_space", "dirtier", "softer"]);
  });

  it("shift nudges and alt reverses", () => {
    expect(macroAmount({ shiftKey: false, altKey: false })).toBe(1);
    expect(macroAmount({ shiftKey: true, altKey: false })).toBe(0.5);
    expect(macroAmount({ shiftKey: true, altKey: true })).toBe(-0.5);
  });

  it("says what changed, with choice labels", () => {
    const params = [{ id: "mode", name: "Mode", min: 0, max: 2, default: 0, unit: "choice", choices: ["Stereo", "Ping-Pong", "Mono"], group: "" }] as ParamInfo[];
    const s = describeChanges(
      [
        { param: "mode", name: "Mode", unit: "choice", from: 2, to: 0 },
        { param: "width", name: "Width", unit: "normal", from: 0.5, to: 0.7 },
      ],
      params,
    );
    expect(s).toContain("Mono → Stereo");
    expect(s).toContain("Width");
    expect(describeChanges([])).toBe("nothing to move");
    expect(macroTitle(undefined, false)).toContain("Nothing");
  });
});
