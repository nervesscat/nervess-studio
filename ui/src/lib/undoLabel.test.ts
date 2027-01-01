import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { describe, expect, it } from "vitest";
import { DONE, undoText } from "./undoLabel";

describe("undoText", () => {
  it("names what the step did, or says only the verb", () => {
    expect(undoText("Undo", "Set track volume ×3")).toBe("Undo volume change ×3");
    expect(undoText("Undo", "Set params")).toBe("Undo control changes");
    expect(undoText("Redo", "Add track + 2 more")).toBe("Redo new track and 2 more");
    expect(undoText("Redo", "Compose song")).toBe("Redo compose song");
    expect(undoText("Undo", null)).toBe("Undo");
    expect(undoText("Redo")).toBe("Redo");
  });

  it("has words for every command of the studio", () => {
    const rust = readFileSync(resolve(import.meta.dirname, "../../../crates/studio-core/src/command.rs"), "utf8");
    const body = rust.slice(rust.indexOf("pub enum Command"));
    const names = [...body.slice(0, body.indexOf("\n}\n")).matchAll(/\n {4}([A-Z]\w+)\s*[{(,]/g)].map((m) => m[1].replace(/(?!^)([A-Z])/g, " $1").toLowerCase());
    expect(names.length).toBeGreaterThan(100);
    expect(names.filter((n) => !DONE[n])).toEqual([]);
  });
});
