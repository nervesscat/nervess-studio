import { describe, expect, it } from "vitest";
import { dockSide } from "./dock";

describe("side pane docking", () => {
  it("puts the browser left and the log right, or the other way round", () => {
    expect(dockSide("browser", false)).toEqual({ side: "left", grow: 1 });
    expect(dockSide("log", false)).toEqual({ side: "right", grow: -1 });
    expect(dockSide("browser", true)).toEqual({ side: "right", grow: -1 });
    expect(dockSide("log", true)).toEqual({ side: "left", grow: 1 });
  });
});
