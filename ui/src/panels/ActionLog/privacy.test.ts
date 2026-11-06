import { describe as suite, expect, it } from "vitest";
import { forgetQuestion, forgetRange } from "./privacy";

suite("forget ranges", () => {
  const now = new Date(2026, 10, 6, 14, 30, 0).getTime();

  it("covers the recent past up to a pinned now", () => {
    expect(forgetRange("15m", now)).toEqual({ since_ms: now - 15 * 60_000, until_ms: now });
    expect(forgetRange("1h", now)).toEqual({ since_ms: now - 3_600_000, until_ms: now });
    expect(forgetRange("all", now)).toEqual({ since_ms: 0, until_ms: now });
  });

  it("starts today at local midnight", () => {
    expect(forgetRange("today", now)).toEqual({ since_ms: new Date(2026, 10, 6).getTime(), until_ms: now });
  });

  it("spans marked entries in either order, and needs at least one", () => {
    expect(forgetRange("marked", now, [500, 100, 300])).toEqual({ since_ms: 100, until_ms: 500 });
    expect(forgetRange("marked", now, [42])).toEqual({ since_ms: 42, until_ms: 42 });
    expect(forgetRange("marked", now, [])).toBeNull();
  });
});

suite("forget question", () => {
  it("counts what would go, commands first", () => {
    const q = forgetQuestion({ preview: true, entries: 13, by_action: { event: 3, command: 9, undo: 1 }, first_seq: 4, last_seq: 16 });
    expect(q).toBe("Forget 13 actions (9 commands, 3 events, 1 undo)? This cannot be undone.");
  });

  it("says so when the span is empty", () => {
    expect(forgetQuestion({ preview: true, entries: 0, by_action: {}, first_seq: null, last_seq: null })).toBe("Nothing in this range to forget.");
  });
});
