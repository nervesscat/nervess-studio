import { describe, expect, it } from "vitest";
import { noteStatus, onTokenNeeded, resetTokenNeeded, tokenNeeded, tokenUrl } from "./auth";

describe("auth token", () => {
  it("puts the token in the page's query and keeps the rest", () => {
    expect(tokenUrl(" s3cret ", "http://host:7340/?view=mixer#x")).toBe("http://host:7340/?view=mixer&token=s3cret#x");
    expect(tokenUrl("a b&c", "http://host:7340/?token=old")).toBe("http://host:7340/?token=a+b%26c");
  });

  it("a 401 asks for the token once", () => {
    resetTokenNeeded();
    const seen: boolean[] = [];
    const off = onTokenNeeded((n) => seen.push(n));
    noteStatus(200);
    expect(tokenNeeded()).toBe(false);
    noteStatus(401);
    noteStatus(401);
    expect(tokenNeeded()).toBe(true);
    expect(seen).toEqual([true]);
    off();
    resetTokenNeeded();
  });
});
