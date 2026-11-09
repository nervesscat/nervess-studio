import { describe, expect, it } from "vitest";
import type { Clip, Note, Project } from "../../api/types";
import { ghostSources, ghostsFrom, parseGhostSource, tint } from "./ghosts";

const note = (id: number, pitch: number, start: number, length: number): Note => ({ id, pitch, start, length, velocity: 0.5 });
const clip = { id: 1, track: 1, start: 4, length: 4, content: { type: "midi", notes: [] } } as unknown as Clip;
const own = { id: 2, track: 1, start: 2, length: 4, content: { type: "midi", notes: [note(9, 50, 3, 1), note(8, 50, 0, 1)] } };
const bass = { id: 3, track: 2, start: 4, length: 2, content: { type: "midi", notes: [note(7, 40, 0, 4), note(6, 41, 2.5, 1)] } };
const audio = { id: 4, track: 3, start: 0, length: 8, content: { type: "audio" } };
const project = {
  tracks: [
    { id: 1, name: "Lead", color: "#ff0000" },
    { id: 2, name: "Bass", color: "#00ff00" },
    { id: 3, name: "Vox", color: "#0000ff" },
  ],
  clips: [clip, own, bass, audio],
} as unknown as Project;

describe("ghost notes", () => {
  it("come from the clip's track, all tracks or one, in this clip's time and colour", () => {
    expect(ghostsFrom(project, clip, "track")).toEqual([{ ...note(9, 50, 1, 1), color: "#ff0000" }]);
    // The bass note is cut to its clip's end; the one past it is left out.
    expect(ghostsFrom(project, clip, 2)).toEqual([{ ...note(7, 40, 0, 2), color: "#00ff00" }]);
    expect(ghostsFrom(project, clip, "all").map((n) => n.id).sort()).toEqual([7, 9]);
  });

  it("offers the tracks with MIDI clips, and falls back when one is gone", () => {
    expect(ghostSources(project, clip).map((s) => s.label)).toEqual(["This track", "All tracks", "Bass"]);
    expect(parseGhostSource("2", project)).toBe(2);
    expect(parseGhostSource("99", project)).toBe("track");
    expect(parseGhostSource("all", project)).toBe("all");
  });

  it("tints track colours", () => {
    expect(tint("#ff8000", 0.5)).toBe("rgba(255,128,0,0.5)");
    expect(tint("red", 0.2)).toBe("rgba(255,255,255,0.2)");
  });
});
