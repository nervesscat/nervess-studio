import { describe, expect, it } from "vitest";
import type { Soundbank } from "../../api/types";
import { familiesOf, filterBanks, fmtBytes, licenceTone, percent, progressText } from "./model";

const bank = (o: Partial<Soundbank>): Soundbank => ({
  id: "x",
  name: "Xylophone",
  family: "Mallets",
  format: "sfz",
  file: "x.sfz",
  state: "available",
  downloadable: true,
  size_bytes: 2_450_859,
  licence: { id: "CC0-1.0", name: "CC0", url: "https://example.org", redistributable: true },
  attribution: "",
  source_url: "https://example.org/x.tar.gz",
  linked_path: null,
  homepage: "",
  notes: "small",
  tags: ["percussion"],
  ...o,
});

describe("soundbank list", () => {
  it("formats sizes", () => {
    expect(fmtBytes(0)).toBe("—");
    expect(fmtBytes(512)).toBe("512 B");
    expect(fmtBytes(2_450_859)).toBe("2.5 MB");
    expect(fmtBytes(741_757_374)).toBe("742 MB");
    expect(fmtBytes(1_266_465_136)).toBe("1.3 GB");
  });

  it("filters by words, family and scope", () => {
    const banks = [bank({}), bank({ id: "p", name: "Grand Piano", family: "Piano", state: "downloaded", licence: { id: "CC-BY-3.0", name: "CC BY", url: "", redistributable: true } })];
    expect(filterBanks(banks, "xylo", "", "all").map((b) => b.id)).toEqual(["x"]);
    expect(filterBanks(banks, "cc-by piano", "", "all").map((b) => b.id)).toEqual(["p"]);
    expect(filterBanks(banks, "", "Mallets", "all").map((b) => b.id)).toEqual(["x"]);
    expect(filterBanks(banks, "", "", "mine").map((b) => b.id)).toEqual(["p"]);
    expect(filterBanks(banks, "", "", "available").map((b) => b.id)).toEqual(["x"]);
    expect(familiesOf(banks)).toEqual(["Mallets", "Piano"]);
  });

  it("tells a free bank, one that asks for a credit and a link-only one", () => {
    expect(licenceTone(bank({}))).toBe("free");
    expect(licenceTone(bank({ attribution: "By A", licence: { id: "CC-BY-3.0", name: "", url: "", redistributable: true } }))).toBe("attribution");
    expect(licenceTone(bank({ licence: { id: "unknown", name: "", url: "", redistributable: false } }))).toBe("restricted");
  });

  it("reads download progress", () => {
    expect(percent({ state: "running", stage: "downloading", bytes: 50, total: 200 })).toBe(25);
    expect(percent({ state: "running", stage: "unpacking", bytes: 0, total: null })).toBeNull();
    expect(percent({ state: "done" })).toBeNull();
    expect(progressText({ state: "running", stage: "downloading", bytes: 50, total: 200 })).toBe("downloading 25%");
    expect(progressText({ state: "failed", error: "no" })).toBe("Failed: no");
    expect(progressText(undefined)).toBe("");
  });
});
