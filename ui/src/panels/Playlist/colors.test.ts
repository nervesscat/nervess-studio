import { describe, expect, it } from "vitest";
import type { Track } from "../../api/types";
import { colorByType, familyOf, TYPE_COLORS } from "./colors";

const track = (id: number, name: string, kind: Track["kind"] = "instrument", instrument?: string): Track => ({
  id,
  name,
  kind,
  color: "#ffffff",
  instrument: instrument ? { id: 100 + id, kind: instrument, name: instrument, params: {}, data: {}, bypass: false } : null,
  bus: { volume_db: 0, pan: 0, effects: [] },
  mute: false,
  solo: false,
  armed: false,
});

describe("colour by type", () => {
  it("tells families from kind, instrument and name", () => {
    expect(familyOf(track(1, "Beat", "instrument", "synth.drums"))).toBe("drums");
    expect(familyOf(track(2, "Sub Bass", "instrument", "synth.mono"))).toBe("bass");
    expect(familyOf(track(3, "Strings", "instrument", "synth.strings"))).toBe("pad");
    expect(familyOf(track(4, "Lead", "instrument", "synth.prophet"))).toBe("lead");
    expect(familyOf(track(5, "Vocals", "audio"))).toBe("audio");
    expect(familyOf(track(6, "Reverb", "return"))).toBe("return");
  });
  it("colours every track in one batch, skipping those already right", () => {
    const right = { ...track(2, "Bass"), color: TYPE_COLORS.bass };
    expect(colorByType([track(1, "Kick", "audio"), right])).toEqual([
      { type: "set_track_color", track: 1, color: TYPE_COLORS.drums },
    ]);
  });
});
