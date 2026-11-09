import { describe, expect, it } from "vitest";
import type { Track } from "../../api/types";
import { ICONS, trackIcon } from "./icons";

const t = (name: string, kind: Track["kind"] = "instrument", extra: Partial<Track> = {}) => ({ name, kind, instrument: null, ...extra }) as Track;

describe("track icons", () => {
  it("guesses from the name, kind and instrument", () => {
    expect(trackIcon(t("Kick 1"))).toBe("kick");
    expect(trackIcon(t("Sub Bass"))).toBe("bass");
    expect(trackIcon(t("Lead Vox", "audio"))).toBe("vocal");
    expect(trackIcon(t("Verb", "return"))).toBe("fx");
    expect(trackIcon(t("Drums", "group"))).toBe("bus");
    expect(trackIcon(t("Take 3", "audio"))).toBe("audio");
    expect(trackIcon(t("Track 2"))).toBe("synth");
  });

  it("keeps a chosen icon, and ignores one it does not know", () => {
    expect(trackIcon(t("Kick", "instrument", { icon: "guitar" }))).toBe("guitar");
    expect(trackIcon(t("Kick", "instrument", { icon: "nope" }))).toBe("kick");
    expect(Object.values(ICONS).every((i) => i.d.length > 0 && i.label)).toBe(true);
  });
});
