import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { GLOBAL, registerShortcuts } from "../shortcuts/registry";
import { dragKey } from "./cancelDrag";

const key = (key: string, mods: Partial<KeyboardEvent> = {}) =>
  ({ key, ctrlKey: false, metaKey: false, shiftKey: false, altKey: false, repeat: false, target: null, ...mods }) as KeyboardEvent;

let off = () => {};
beforeEach(() => {
  vi.stubGlobal("document", { activeElement: null });
  off = registerShortcuts(GLOBAL, [
    { keys: "Ctrl+Z", label: "Undo", run: () => {} },
    { keys: "Ctrl+Y", label: "Redo", run: () => {} },
    { keys: "M", label: "Mute", run: () => {} },
  ]);
});
afterEach(() => {
  off();
  vi.unstubAllGlobals();
});

it("takes the drag back with Escape and with Undo, and lets other keys do their job", () => {
  expect(dragKey(key("Escape"))).toBe("cancel");
  expect(dragKey(key("z", { ctrlKey: true }))).toBe("cancel");
  expect(dragKey(key("y", { ctrlKey: true }))).toBe("hold");
  expect(dragKey(key("m"))).toBeNull();
  expect(dragKey(key("z"))).toBeNull();
});
