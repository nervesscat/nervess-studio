import { afterEach, describe, expect, it, vi } from "vitest";
import { postEvent } from "./client";
import { noteEvent, noteEventThrottled } from "../components/taste";

afterEach(() => {
  vi.unstubAllGlobals();
  vi.useRealTimers();
});

describe("postEvent", () => {
  it("posts what and detail to /api/event", () => {
    const fetch = vi.fn(async () => new Response("{}", { status: 200 }));
    vi.stubGlobal("fetch", fetch);
    postEvent("preset_browse", { kind: "synth.ms20", preset: "Acid" });
    expect(fetch).toHaveBeenCalledTimes(1);
    const [url, init] = fetch.mock.calls[0] as unknown as [string, RequestInit];
    expect(url).toBe("/api/event");
    expect(init.method).toBe("POST");
    expect(JSON.parse(init.body as string)).toEqual({ what: "preset_browse", detail: { kind: "synth.ms20", preset: "Acid" } });
  });

  it("defaults the detail to null", () => {
    const fetch = vi.fn(async () => new Response("{}", { status: 200 }));
    vi.stubGlobal("fetch", fetch);
    postEvent("feedback");
    const [, init] = fetch.mock.calls[0] as unknown as [string, RequestInit];
    expect(JSON.parse(init.body as string)).toEqual({ what: "feedback", detail: null });
  });

  it("never throws when the request fails or fetch is missing", async () => {
    vi.stubGlobal("fetch", vi.fn(async () => Promise.reject(new TypeError("offline"))));
    expect(() => postEvent("play")).not.toThrow();
    vi.stubGlobal("fetch", vi.fn(() => {
      throw new Error("no network stack");
    }));
    expect(() => postEvent("play")).not.toThrow();
    vi.stubGlobal("fetch", undefined);
    expect(() => postEvent("play")).not.toThrow();
    await new Promise((r) => setTimeout(r, 0));
  });
});

describe("noteEvent", () => {
  it("goes through postEvent", () => {
    const fetch = vi.fn(async () => new Response("{}", { status: 200 }));
    vi.stubGlobal("fetch", fetch);
    noteEvent("solo_listen", { track: 3 });
    const [url, init] = fetch.mock.calls[0] as unknown as [string, RequestInit];
    expect(url).toBe("/api/event");
    expect(JSON.parse(init.body as string)).toEqual({ what: "solo_listen", detail: { track: 3 } });
  });

  it("throttles per key", () => {
    vi.useFakeTimers();
    const fetch = vi.fn(async () => new Response("{}", { status: 200 }));
    vi.stubGlobal("fetch", fetch);
    noteEventThrottled("audition:60", 100, "audition", { pitch: 60 });
    noteEventThrottled("audition:60", 100, "audition", { pitch: 60 });
    noteEventThrottled("audition:61", 100, "audition", { pitch: 61 });
    vi.advanceTimersByTime(150);
    noteEventThrottled("audition:60", 100, "audition", { pitch: 60 });
    expect(fetch).toHaveBeenCalledTimes(3);
  });
});
