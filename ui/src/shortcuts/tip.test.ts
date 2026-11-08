import { afterEach, describe, expect, it } from "vitest";
import { resetBinding, setBinding } from "../commands/bindings";
import { registerShortcuts } from "./registry";
import { keyHint, tip } from "./tip";

describe("shortcut tips", () => {
  let off: (() => void) | null = null;
  afterEach(() => {
    off?.();
    resetBinding("global", "Undo");
  });

  it("name the key in effect, and follow a rebinding", () => {
    off = registerShortcuts("global", [{ keys: "Ctrl+Z", label: "Undo", run: () => {} }]);
    expect(tip("Undo", "Undo")).toMatch(/^Undo \((Ctrl|⌘)\+Z\)$/);
    setBinding("global", "Undo", ["Alt+U"]);
    expect(keyHint("Undo")).toMatch(/U$/);
    setBinding("global", "Undo", []);
    expect(tip("Undo", "Undo")).toBe("Undo");
  });

  it("say nothing for an action nobody registered", () => {
    expect(tip("Zoom", "Zoom", "playlist")).toBe("Zoom");
  });
});
