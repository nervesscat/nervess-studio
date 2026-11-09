import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { MAX_REPORTS, reportDevError, resetDevErrorsForTest } from "./devErrors";

beforeEach(() => {
  resetDevErrorsForTest();
  vi.stubGlobal("fetch", vi.fn(async () => new Response("{}", { status: 202 })));
});

afterEach(() => {
  vi.unstubAllGlobals();
});

function posts(): unknown[] {
  const fetch = globalThis.fetch as unknown as ReturnType<typeof vi.fn>;
  return fetch.mock.calls.map((c) => JSON.parse((c[1] as RequestInit).body as string));
}

describe("reportDevError", () => {
  it("posts the message, stack and page to /api/dev/errors", () => {
    vi.stubGlobal("location", { pathname: "/studio" });
    expect(reportDevError({ message: "boom", stack: "at x" })).toBe(true);
    const [body] = posts() as Array<{ message: string; stack: string; context: { url: string } }>;
    expect(body.message).toBe("boom");
    expect(body.stack).toBe("at x");
    expect(body.context.url).toBe("/studio");
  });

  it("sends the same message once within the dedupe window", () => {
    expect(reportDevError({ message: "same" }, 1_000)).toBe(true);
    expect(reportDevError({ message: "same" }, 2_000)).toBe(false);
    expect(reportDevError({ message: "same" }, 20_000)).toBe(true);
    expect(posts()).toHaveLength(2);
  });

  it("stops at the per-page quota", () => {
    let ok = 0;
    for (let i = 0; i < MAX_REPORTS + 5; i++) {
      if (reportDevError({ message: `m${i}` }, 0)) ok++;
    }
    expect(ok).toBe(MAX_REPORTS);
  });

  it("never throws, even when fetch is missing", () => {
    vi.stubGlobal("fetch", undefined);
    expect(() => reportDevError({ message: "x" })).not.toThrow();
  });
});
