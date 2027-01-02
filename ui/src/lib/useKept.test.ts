import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { readKept, writeKept } from "./useKept";

const kept = new Map<string, string>();
beforeEach(() => {
  kept.clear();
  vi.stubGlobal("sessionStorage", { getItem: (k: string) => kept.get(k) ?? null, setItem: (k: string, v: string) => void kept.set(k, v), removeItem: (k: string) => void kept.delete(k) });
});
afterEach(() => vi.unstubAllGlobals());

it("gives a panel its search and filters back, sets and blanks too", () => {
  expect(readKept("q", "")).toBe("");
  writeKept("q", "bass", "");
  expect(readKept("q", "")).toBe("bass");
  writeKept("kinds", new Set(["edit"]), new Set(["edit", "event"]));
  expect(readKept("kinds", new Set())).toEqual(new Set(["edit"]));
  writeKept<boolean | undefined>("loops", undefined, true);
  expect(readKept<boolean | undefined>("loops", true)).toBeUndefined();
});

it("keeps nothing that is as it was at first, and lives without storage", () => {
  writeKept("q", "bass", "");
  writeKept("q", "", "");
  expect(kept.size).toBe(0);
  vi.stubGlobal("sessionStorage", undefined);
  writeKept("q", "bass", "");
  expect(readKept("q", "")).toBe("");
});
