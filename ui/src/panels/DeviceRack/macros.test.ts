import { describe, expect, it } from "vitest";
import type { ParamInfo } from "../../api/types";
import { MACROS, clickPosition, describeChanges, dragAmount, formatAmount, macroAmount, macroTitle, soundWords, summarizeResult } from "./macros";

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
    const info = { id: "brighter" as const, label: "Brighter", description: "More top end.", available: true, steps_left: 1 };
    expect(macroTitle(info, true)).toContain("(1 more step)");
    expect(macroTitle({ ...info, steps_left: 8 }, true)).not.toContain("more step");
    expect(macroTitle({ ...info, position: 0.42 }, true)).toContain("Now at 42% of its range");
  });
});

describe("chain macros", () => {
  it("summarizes a chain-wide result", () => {
    const one = { param: "mix", name: "Mix", unit: "normal" as const, from: 0.3, to: 0.38 };
    expect(summarizeResult({ adjective: "more_space", changes: [], devices: [] })).toContain("Nothing");
    const s = summarizeResult({
      adjective: "more_space",
      changes: [one, { ...one, param: "decay", name: "Decay", unit: "seconds", from: 2, to: 2.6 }],
      devices: [
        { device: 1, changes: [one], at_limit: [] },
        { device: 2, changes: [one], at_limit: ["more_space"] },
      ],
    });
    expect(s).toContain("Mix");
    expect(s).toContain("(2 devices)");
    expect(s).toContain("end of its range");
    const sendOnly = summarizeResult({ adjective: "more_space", changes: [], devices: [], sends: [{ to: "Hall", from_db: -12, to_db: -10 }] });
    expect(sendOnly).toBe("Send to Hall −12 → −10 dB");
  });
});

describe("macro drag", () => {
  it("turns pixels into quarter steps within -3..3", () => {
    expect(dragAmount(0)).toBe(0);
    expect(dragAmount(40)).toBe(1);
    expect(dragAmount(50)).toBe(1.25);
    expect(dragAmount(-20)).toBe(-0.5);
    expect(dragAmount(1000)).toBe(3);
    expect(dragAmount(-1000)).toBe(-3);
    expect(Object.is(dragAmount(-1), 0)).toBe(true);
    expect(formatAmount(1.25)).toBe("+1.25");
    expect(formatAmount(-0.5)).toBe("−0.5");
  });
});

describe("sound words", () => {
  it("names the ends a device sits near, skipping the middle and what it cannot do", () => {
    const a = (id: string, position?: number, available = true) => ({ id, label: id, description: "", position, available }) as never;
    expect(soundWords([a("brighter", 0.8), a("more_space", 0.1), a("warmer", 0.5), a("wider", 0.9, false), a("darker", 0.2)])).toEqual(["bright", "dry"]);
    expect(soundWords([])).toEqual([]);
  });
});

describe("ctrl-click position", () => {
  it("maps a click across a button to 0..1 in 5% steps", () => {
    expect(clickPosition(100, 100, 40)).toBe(0);
    expect(clickPosition(140, 100, 40)).toBe(1);
    expect(clickPosition(128, 100, 40)).toBe(0.7);
    expect(clickPosition(50, 100, 40)).toBe(0);
    expect(clickPosition(500, 100, 40)).toBe(1);
    expect(clickPosition(5, 0, 0)).toBe(0);
  });
});
