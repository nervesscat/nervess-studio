import { describe, expect, it } from "vitest";
import type { SoundfontPresets } from "../../api/soundfonts";
import { UNKNOWN_PRESET, presetOptions, storedValueFor } from "./Sf2PresetField";

const listing: SoundfontPresets = {
  presets: [
    { index: 0, name: "Piano", bank: 0, program: 0 },
    { index: 1, name: "Strings", bank: 0, program: 48 },
  ],
  selected: 0,
};

describe("sf2_preset dropdown", () => {
  it("labels the first preset as the default and selects the listed index", () => {
    const { options, selected } = presetOptions(listing, "");
    expect(options).toEqual([
      { value: "0", label: "Piano (first)" },
      { value: "1", label: "Strings" },
    ]);
    expect(selected).toBe("0");
    expect(presetOptions({ ...listing, selected: 1 }, "0:48").selected).toBe("1");
  });

  it("keeps a stored value the file does not name as an extra, selected option", () => {
    const missing = { ...listing, selected: null };
    const { options, selected } = presetOptions(missing, "0:99");
    expect(options.at(-1)).toEqual({ value: UNKNOWN_PRESET, label: "0:99 (not in this file)" });
    expect(selected).toBe(UNKNOWN_PRESET);
    expect(presetOptions(missing, "").options).toHaveLength(2);
  });

  it("stores the first preset as empty and any other as bank:program", () => {
    expect(storedValueFor(listing, 0)).toBe("");
    expect(storedValueFor(listing, 1)).toBe("0:48");
    expect(storedValueFor(listing, 7)).toBe("");
  });
});
