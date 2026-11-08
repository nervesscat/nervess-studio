import { describe, expect, it, vi } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import type { Track } from "../../api/types";
import { TrackHeader } from "./TrackHeader";

// Server rendering reads a zustand store's initial state, so the header gets a fixed one.
const state: Record<string, unknown> = { run: vi.fn(), select: vi.fn(), freezeTrack: vi.fn(), project: null };
vi.mock("../../store", () => ({
  useStudio: Object.assign((select: (s: unknown) => unknown) => select(state), { getState: () => state }),
}));

const track: Track = {
  id: 3,
  name: "Lead",
  kind: "instrument",
  color: "#ffffff",
  instrument: null,
  bus: { volume_db: 0, pan: 0, effects: [] } as unknown as Track["bus"],
  mute: false,
  solo: false,
  armed: false,
};

const header = (t: Track) =>
  renderToStaticMarkup(
    <TrackHeader track={t} index={0} height={56} selected={false} implicitMute={false} onGrab={() => {}} dropTarget={false} />,
  );

describe("TrackHeader", () => {
  it("shows a frozen track dimmed, with a snowflake that unfreezes it", () => {
    const html = header({ ...track, frozen: "frozen/song-lead-3-r4.wav" });
    expect(html).toContain("is-frozen");
    expect(html).toContain('data-testid="frozen-badge"');
    expect(html).toContain("❄");
    expect(html).toContain('aria-label="Unfreeze Lead"');
  });
  it("shows no badge on a track that is not frozen", () => {
    const html = header(track);
    expect(html).not.toContain("is-frozen");
    expect(html).not.toContain("frozen-badge");
  });
});
