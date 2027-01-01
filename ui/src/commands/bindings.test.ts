import { beforeEach, describe, expect, it } from "vitest";
import { registerShortcuts, resolve, _registrations, listShortcuts } from "../shortcuts/registry";
import {
  _useStore,
  assignKeys,
  canonical,
  comboFromEvent,
  conflicts,
  getOverrides,
  keysFor,
  load,
  resetAllBindings,
  resetBinding,
  setBinding,
  STORAGE_KEY,
  type KeyStore,
} from "./bindings";

function memStore(init: Record<string, string> = {}): KeyStore & { data: Map<string, string> } {
  const data = new Map(Object.entries(init));
  return { data, getItem: (k) => data.get(k) ?? null, setItem: (k, v) => void data.set(k, v), removeItem: (k) => void data.delete(k) };
}

const ev = (key: string, mods: Partial<{ ctrl: boolean; shift: boolean; alt: boolean; code: string }> = {}) => ({
  key,
  code: mods.code,
  ctrlKey: !!mods.ctrl,
  metaKey: false,
  shiftKey: !!mods.shift,
  altKey: !!mods.alt,
});

describe("bindings", () => {
  let s: ReturnType<typeof memStore>;
  beforeEach(() => {
    s = memStore();
    _useStore(s);
  });

  it("uses the defaults until rebound, and persists a rebinding", () => {
    expect(keysFor("global", "Undo", "Ctrl+Z")).toEqual(["Ctrl+Z"]);
    setBinding("global", "Undo", ["ctrl+u"]);
    expect(keysFor("global", "Undo", "Ctrl+Z")).toEqual(["Ctrl+U"]);
    expect(JSON.parse(s.data.get(STORAGE_KEY)!)).toEqual({ "global:Undo": ["Ctrl+U"] });
    // A reload reads it back.
    _useStore(memStore(Object.fromEntries(s.data)));
    expect(keysFor("global", "Undo", "Ctrl+Z")).toEqual(["Ctrl+U"]);
  });

  it("resets one binding or all, and clears the storage when nothing is custom", () => {
    setBinding("global", "Undo", ["Ctrl+U"]);
    setBinding("global", "Redo", []);
    expect(keysFor("global", "Redo", ["Ctrl+Y"])).toEqual([]);
    resetBinding("global", "Redo");
    expect(keysFor("global", "Redo", ["Ctrl+Y"])).toEqual(["Ctrl+Y"]);
    resetAllBindings();
    expect(getOverrides()).toEqual({});
    expect(s.data.has(STORAGE_KEY)).toBe(false);
  });

  it("ignores malformed storage", () => {
    expect(load(memStore({ [STORAGE_KEY]: "{not json" }))).toEqual({});
    expect(load(memStore({ [STORAGE_KEY]: '{"a":"Ctrl+Z","b":[1],"c":["Ctrl+X"]}' }))).toEqual({ c: ["Ctrl+X"] });
    expect(load(memStore({ [STORAGE_KEY]: "[]" }))).toEqual({});
  });

  it("spells combos one way", () => {
    expect(canonical("shift+ctrl+z")).toBe("Ctrl+Shift+Z");
    expect(canonical("ctrl++")).toBe("Ctrl++");
    expect(canonical("f5")).toBe("F5");
    expect(canonical("ctrl+arrowleft")).toBe("Ctrl+ArrowLeft");
    expect(canonical("space")).toBe("Space");
  });

  it("captures a key press as a combo", () => {
    expect(comboFromEvent(ev("Control", { ctrl: true }))).toBeNull();
    expect(comboFromEvent(ev("Z", { ctrl: true, shift: true, code: "KeyZ" }))).toBe("Ctrl+Shift+Z");
    expect(comboFromEvent(ev("¡", { alt: true, code: "Digit1" }))).toBe("Alt+1");
    expect(comboFromEvent(ev("?", { shift: true, code: "Slash" }))).toBe("?");
    expect(comboFromEvent(ev(" ", { code: "Space" }))).toBe("Space");
    expect(comboFromEvent(ev("+", { ctrl: true, shift: true, code: "Equal" }))).toBe("Ctrl++");
    expect(comboFromEvent(ev("F7"))).toBe("F7");
  });

  it("finds other actions on the same key in the same scope", () => {
    const entries = [
      { scope: "global", def: { label: "Undo", keys: "Ctrl+Z" } },
      { scope: "global", def: { label: "Redo", keys: ["Ctrl+Shift+Z", "Ctrl+Y"] } },
      { scope: "playlist", def: { label: "Zoom", keys: "Ctrl+Y" } },
    ];
    expect(conflicts(entries, "global", "Undo", "ctrl+y")).toEqual(["Redo"]);
    expect(conflicts(entries, "global", "Redo", "Ctrl+Y")).toEqual([]);
  });

  it("keeps a key given to an action that has a new name", () => {
    _useStore(memStore({ [STORAGE_KEY]: JSON.stringify({ "global:Layout: mix": ["Ctrl+9"] }) }));
    expect(keysFor("global", "Workspace: Mix", "Ctrl+Alt+3")).toEqual(["Ctrl+9"]);
  });

  it("a key given to one action leaves the other that had it, and comes back with its reset", () => {
    const entries = () =>
      [
        { scope: "global", label: "Undo", keys: ["Ctrl+Z"] },
        { scope: "global", label: "Redo", keys: ["Ctrl+Shift+Z", "Ctrl+Y"] },
        { scope: "playlist", label: "Zoom", keys: ["Ctrl+Y"] },
      ].map(({ scope, label, keys }) => ({ scope, def: { label, keys: keysFor(scope, label, keys) } }));
    expect(assignKeys(entries(), "global", "Undo", ["Ctrl+Y"])).toEqual(["Redo"]);
    expect(keysFor("global", "Undo", "Ctrl+Z")).toEqual(["Ctrl+Y"]);
    expect(keysFor("global", "Redo", ["Ctrl+Shift+Z", "Ctrl+Y"])).toEqual(["Ctrl+Shift+Z"]);
    // Another panel's key is its own.
    expect(keysFor("playlist", "Zoom", "Ctrl+Y")).toEqual(["Ctrl+Y"]);
    expect(assignKeys(entries(), "global", "Redo", null, ["Ctrl+Shift+Z", "Ctrl+Y"])).toEqual(["Undo"]);
    expect(keysFor("global", "Redo", ["Ctrl+Shift+Z", "Ctrl+Y"])).toEqual(["Ctrl+Shift+Z", "Ctrl+Y"]);
    expect(keysFor("global", "Undo", "Ctrl+Z")).toEqual([]);
  });

  it("the registry follows a rebinding at once", () => {
    let ran = "";
    const off = registerShortcuts("global", [{ keys: "Ctrl+Z", label: "Undo", run: () => (ran = "undo") }]);
    try {
      setBinding("global", "Undo", ["Ctrl+U"]);
      expect(resolve(_registrations(), [], ev("z", { ctrl: true }), false)).toBeNull();
      resolve(_registrations(), [], ev("u", { ctrl: true }), false)?.run(new Event("keydown") as KeyboardEvent);
      expect(ran).toBe("undo");
      const listed = listShortcuts().find((x) => x.def.label === "Undo")!;
      expect(listed.def.keys).toEqual(["Ctrl+U"]);
      expect(listed.defaults).toEqual(["Ctrl+Z"]);
      resetBinding("global", "Undo");
      expect(resolve(_registrations(), [], ev("z", { ctrl: true }), false)).not.toBeNull();
    } finally {
      off();
    }
  });
});
