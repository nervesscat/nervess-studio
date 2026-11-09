import { describe, expect, it } from "vitest";
import type { Project } from "../api/types";
import { MODES, modeOf, records, setMode } from "./modes";

describe("automation modes", () => {
  const project = {
    tracks: [
      { id: 1, automation_mode: "trim" },
      { id: 2 },
    ],
    master: { volume_db: 0, pan: 0, effects: [] },
    master_automation_mode: "off",
  } as unknown as Project;

  it("reads a channel's mode, read when unset", () => {
    expect(modeOf(project, 1)).toBe("trim");
    expect(modeOf(project, 2)).toBe("read");
    expect(modeOf(project, null)).toBe("off");
    expect(modeOf({ ...project, master_automation_mode: undefined } as Project, null)).toBe("read");
  });

  it("lists every mode once and sets one with a command", () => {
    expect(MODES.map((m) => m.mode)).toEqual(["off", "read", "touch", "latch", "write", "trim"]);
    expect(setMode(null, "latch")).toEqual({ type: "set_automation_mode", track: null, mode: "latch" });
    expect(MODES.filter((m) => records(m.mode)).map((m) => m.mode)).toEqual(["touch", "latch", "write"]);
  });
});
