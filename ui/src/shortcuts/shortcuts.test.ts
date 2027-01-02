import { afterEach, describe, expect, it, vi } from "vitest";
import { formatCombo, matches, parseCombo, isTextTarget } from "./keys";
import { _registrations, registerShortcuts, resolve, takeTyped } from "./registry";

const ev = (key: string, mods: Partial<{ ctrl: boolean; shift: boolean; alt: boolean; code: string; repeat: boolean }> = {}) => ({
  key,
  code: mods.code,
  ctrlKey: !!mods.ctrl,
  metaKey: false,
  shiftKey: !!mods.shift,
  altKey: !!mods.alt,
  repeat: !!mods.repeat,
});

describe("combos", () => {
  it("parses modifiers and named keys", () => {
    expect(parseCombo("Ctrl+Shift+Z")).toEqual({ key: "z", ctrl: true, shift: true, alt: false });
    expect(parseCombo("Space").key).toBe("space");
    expect(parseCombo("Ctrl++").key).toBe("+");
  });
  it("matches exactly on modifiers", () => {
    expect(matches(parseCombo("Ctrl+Z"), ev("z", { ctrl: true }))).toBe(true);
    expect(matches(parseCombo("Ctrl+Z"), ev("Z", { ctrl: true, shift: true }))).toBe(false);
    expect(matches(parseCombo("Ctrl+Shift+Z"), ev("Z", { ctrl: true, shift: true }))).toBe(true);
    expect(matches(parseCombo("Space"), ev(" "))).toBe(true);
    expect(matches(parseCombo("F5"), ev("F5"))).toBe(true);
  });
  it("uses the physical key for Alt+digit and accepts shifted symbols", () => {
    expect(matches(parseCombo("Alt+1"), ev("¡", { alt: true, code: "Digit1" }))).toBe(true);
    expect(matches(parseCombo("?"), ev("?", { shift: true }))).toBe(true);
  });
  it("knows text fields", () => {
    expect(isTextTarget({ tagName: "INPUT", type: "text" } as unknown as EventTarget)).toBe(true);
    expect(isTextTarget({ tagName: "INPUT", type: "checkbox" } as unknown as EventTarget)).toBe(false);
    expect(isTextTarget({ tagName: "DIV" } as unknown as EventTarget)).toBe(false);
  });
});

describe("registry", () => {
  it("runs a studio-wide function key from a text field, for it types nothing, but not a panel's own", () => {
    const offs = [registerShortcuts("global", [{ keys: ["F9", "Alt+2"], label: "mixer", run: () => {} }]), registerShortcuts("playlist", [{ keys: "F2", label: "rename", run: () => {} }])];
    const regs = _registrations();
    expect(resolve(regs, ["playlist"], ev("F9"), true)?.label).toBe("mixer");
    expect(resolve(regs, [], ev("2", { alt: true }), true)).toBeNull();
    expect(resolve(regs, ["playlist"], ev("F2"), true)).toBeNull();
    for (const off of offs) off();
  });

  it("prefers the focused scope, then global, and skips text fields and repeats", () => {
    const hits: string[] = [];
    const offA = registerShortcuts("global", [
      { keys: "Delete", label: "g-del", run: () => hits.push("g") },
      { keys: "Ctrl+S", label: "save", inInputs: true, run: () => {} },
    ]);
    const offB = registerShortcuts("pianoroll", [{ keys: "Delete", label: "pr-del", run: () => {} }]);
    const regs = _registrations();
    expect(resolve(regs, ["pianoroll"], ev("Delete"), false)?.label).toBe("pr-del");
    expect(resolve(regs, ["playlist"], ev("Delete"), false)?.label).toBe("g-del");
    expect(resolve(regs, [], ev("Delete"), true)).toBeNull();
    expect(resolve(regs, [], ev("s", { ctrl: true }), true)?.label).toBe("save");
    expect(resolve(regs, [], ev("Delete", { repeat: true }), false)).toBeNull();
    offA();
    offB();
    expect(_registrations()).toHaveLength(0);
  });
});

describe("the plus key", () => {
  it("parses, matches and formats a bare + (the playlist's zoom in)", () => {
    expect(parseCombo("+")).toEqual({ key: "+", ctrl: false, shift: false, alt: false });
    expect(parseCombo("Ctrl++").key).toBe("+");
    expect(matches(parseCombo("+"), { key: "+", ctrlKey: false, metaKey: false, altKey: false, shiftKey: true })).toBe(true);
    expect(formatCombo("+")).toBe("+");
  });
});

describe("a studio-wide key pressed in a field", () => {
  const field = (stays: boolean) => {
    const calls: string[] = [];
    const body = {};
    const doc = { body, activeElement: null as unknown };
    const el = {
      tagName: "INPUT",
      isConnected: true,
      blur: () => {
        calls.push("taken");
        doc.activeElement = body;
        el.isConnected = stays;
      },
      focus: () => calls.push("back"),
    };
    doc.activeElement = el;
    vi.stubGlobal("document", doc);
    return { el: el as unknown as HTMLElement, calls, doc };
  };
  afterEach(() => vi.unstubAllGlobals());

  it("takes what was typed first, and gives a search field the keyboard back", async () => {
    const search = field(true);
    takeTyped(search.el);
    await Promise.resolve();
    expect(search.calls).toEqual(["taken", "back"]);
  });
  it("leaves the keyboard where the key put it, and a field that is gone alone", async () => {
    const moved = field(true);
    takeTyped(moved.el);
    moved.doc.activeElement = {};
    await Promise.resolve();
    expect(moved.calls).toEqual(["taken"]);
    const name = field(false);
    takeTyped(name.el);
    await Promise.resolve();
    expect(name.calls).toEqual(["taken"]);
  });
});
