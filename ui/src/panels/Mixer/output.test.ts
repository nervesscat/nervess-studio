import { describe, expect, it } from "vitest";
import type { Project, Track } from "../../api/types";
import { outputChoices } from "./output";

const track = (id: number, kind: Track["kind"], group?: number): Track => ({
  id,
  name: `T${id}`,
  kind,
  color: "#888",
  instrument: null,
  bus: { volume_db: 0, pan: 0, effects: [] },
  mute: false,
  solo: false,
  armed: false,
  group,
});

describe("outputChoices", () => {
  const p = { tracks: [track(1, "group"), track(2, "group", 1), track(3, "instrument", 2), track(4, "return")] } as unknown as Project;
  const ids = (t: number) => outputChoices(p, t).map((c) => c.id);

  it("offers the master and every group a track may go into", () => {
    expect(ids(3)).toEqual([null, 1, 2]);
  });
  it("never offers a group itself or a group inside it", () => {
    expect(ids(1)).toEqual([null]);
    expect(ids(2)).toEqual([null, 1]);
  });
  it("sends returns to the master only", () => {
    expect(ids(4)).toEqual([null]);
  });
});
