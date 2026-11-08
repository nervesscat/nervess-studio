import { describe, expect, it } from "vitest";
import type { Project } from "../../api/types";
import { folderPath, padFor, selectedSampler } from "./actions";

describe("sample browser actions", () => {
  it("joins a place and a folder", () => {
    expect(folderPath({ path: "/data/library" }, "Drums/909 House")).toBe("/data/library/Drums/909 House");
    expect(folderPath({ path: "/data/library/" }, "")).toBe("/data/library");
    expect(folderPath({ path: "C:\\Samples" }, "Kits/A")).toBe("C:\\Samples\\Kits\\A");
  });

  it("finds the pad for a hit and the selected sampler", () => {
    expect(padFor("01 Kick")).toBe(1);
    expect(padFor("909 House Open Hat")).toBe(11);
    expect(padFor("Snare")).toBe(3);
    expect(padFor("Laser")).toBe(5);
    const project = {
      tracks: [{ id: 1, instrument: { id: 7, kind: "synth.drumsampler", data: {} } }, { id: 2, instrument: { id: 8, kind: "synth.fm4", data: {} } }],
    } as unknown as Project;
    expect(selectedSampler(project, 7)?.id).toBe(7);
    expect(selectedSampler(project, 8)).toBeNull();
    expect(selectedSampler(project, null)).toBeNull();
  });
});
