import { describe, expect, it } from "vitest";
import type { Project } from "../api/types";
import { macroEntries } from "./macroEntries";

const project = {
  master: { volume_db: 0, pan: 0, effects: [] },
  tracks: [
    {
      id: 1,
      name: "Bass",
      bus: { volume_db: 0, pan: 0, effects: [{ id: 3, kind: "fx.plate", name: "Plate", params: {}, bypass: false }] },
      instrument: { id: 2, kind: "synth.mono", name: "Mono", params: {}, bypass: false },
    },
  ],
} as unknown as Pick<Project, "tracks" | "master">;

describe("macro palette entries", () => {
  it("offers the selected device's and track's macros", () => {
    const e = macroEntries(project, 3, 1);
    expect(e).toHaveLength(16);
    expect(e[0].label).toBe("Brighter (Plate)");
    expect(e[0].act).toEqual({ do: "adjective", target: { device: 3 }, adjective: "brighter", amount: 1 });
    expect(e.find((x) => x.label === "Track Bass: more space")?.act).toMatchObject({ target: { track: 1 } });
  });

  it("offers nothing without a selection", () => {
    expect(macroEntries(project, null, null)).toEqual([]);
    expect(macroEntries(null, 3, 1)).toEqual([]);
  });
});
