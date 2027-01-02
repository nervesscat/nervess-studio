import { afterEach, expect, it, vi } from "vitest";

afterEach(() => {
  vi.unstubAllGlobals();
  vi.resetModules();
});

it("keeps what is being written to an agent over a reload, and nothing once it is sent", async () => {
  const kept = new Map<string, string>();
  vi.stubGlobal("sessionStorage", { getItem: (k: string) => kept.get(k) ?? null, setItem: (k: string, v: string) => void kept.set(k, v), removeItem: (k: string) => void kept.delete(k) });
  const page = await import("./askDraft");
  page.setAskDraft({ text: "make the bass rounder" });
  page.setAskDraft({ track: 7 });
  expect(page.getAskDraft()).toEqual({ text: "make the bass rounder", track: 7 });

  vi.resetModules();
  const reloaded = await import("./askDraft");
  expect(reloaded.getAskDraft().text).toBe("make the bass rounder");
  reloaded.setAskDraft({ text: "" });
  expect(kept.size).toBe(0);
});
