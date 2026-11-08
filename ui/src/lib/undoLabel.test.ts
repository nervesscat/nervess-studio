import { describe, expect, it } from "vitest";
import { undoText } from "./undoLabel";

describe("undoText", () => {
  it("names the step, or says only the verb", () => {
    expect(undoText("Undo", "Set track volume ×3")).toBe("Undo set track volume ×3");
    expect(undoText("Redo", "Compose song")).toBe("Redo compose song");
    expect(undoText("Undo", null)).toBe("Undo");
    expect(undoText("Redo")).toBe("Redo");
  });
});
