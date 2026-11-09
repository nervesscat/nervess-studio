import { describe, expect, it } from "vitest";
import type { Device, Project } from "../../api/types";
import { keyChoices, keyCommand } from "./sidechain";

const comp: Device = { id: 10, kind: "fx.compressor", name: "Comp", params: {}, data: {}, bypass: false };
const bus = (effects: Device[] = []) => ({ volume_db: 0, pan: 0, effects });
const project = {
  tracks: [
    { id: 1, name: "Kick", kind: "instrument", bus: bus() },
    { id: 2, name: "Bass", kind: "instrument", bus: bus([comp]) },
    { id: 3, name: "Hall", kind: "return", bus: bus() },
  ],
  master: bus(),
} as unknown as Project;

describe("sidechain picker", () => {
  it("offers the effect's own input and every other track", () => {
    expect(keyChoices(project, 10).map((c) => c.id)).toEqual([null, 1, 3]);
  });
  it("keys from a track, back to the own input, and skips a no-op", () => {
    expect(keyCommand(comp, 1)).toEqual({ type: "set_sidechain", device: 10, source: 1 });
    expect(keyCommand({ ...comp, sidechain: 1 }, null)).toEqual({ type: "set_sidechain", device: 10, source: null });
    expect(keyCommand(comp, null)).toBeNull();
  });
});
