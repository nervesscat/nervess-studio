import { describe, expect, it } from "vitest";
import { captureTitle } from "./RecordControls";

describe("capture MIDI button", () => {
  it("says how many notes wait, or why it cannot capture", () => {
    expect(captureTitle(3, false, "Shift+Alt+R")).toContain("(3 notes)");
    expect(captureTitle(1, false, "Shift+Alt+R")).toContain("(1 note)");
    expect(captureTitle(0, false, "Shift+Alt+R")).toContain("play something first");
    expect(captureTitle(5, true, "Shift+Alt+R")).toContain("not while recording");
  });
});
