import { describe, expect, it, vi } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import type { Clip } from "../../api/types";
import { lanesHeight, LANE_H, TakeLaneNames, TakeLanes } from "./TakeLanes";

const state: Record<string, unknown> = { run: async () => [] };
vi.mock("../../store", () => ({
  useStudio: Object.assign((select: (s: unknown) => unknown) => select(state), { getState: () => state }),
}));

const midi = (pitch: number) => ({ type: "midi" as const, notes: [{ id: pitch, pitch, start: 1, length: 1, velocity: 100 }] });
const clip: Clip = {
  id: 7,
  track: 1,
  name: "Riff",
  start: 0,
  length: 8,
  content: midi(60),
  takes: [
    { id: 1, name: "Take 1", content: midi(60) },
    { id: 2, name: "Take 2", content: midi(62) },
    { id: 9, name: "Comp", content: midi(60), comp: [{ take: 1, start: 0, end: 2 }, { take: 2, start: 2, end: 8 }] },
  ],
  active_take: 9,
};
const view = { pxPerBeat: 10, scrollX: 0, scrollY: 0, trackH: 40 };

describe("take lanes", () => {
  it("draws one lane per take (not the comp) with its part of the comp lit", () => {
    expect(lanesHeight([clip])).toBe(2 * LANE_H + 2);
    const html = renderToStaticMarkup(
      <TakeLanes clips={[clip]} top={40} width={400} view={view} color="#f80" stepFor={() => 1} onComp={() => {}} />,
    );
    expect(html.match(/class="pl-take-lane"/g)).toHaveLength(2);
    expect(html).toContain('class="pl-take-on" style="left:0;width:20px"');
    expect(html).toContain('class="pl-take-on" style="left:20px;width:60px"');
    expect(html.match(/pl-take-note/g)).toHaveLength(2);
  });

  it("names the lanes in the track list", () => {
    const html = renderToStaticMarkup(<TakeLaneNames clips={[{ ...clip, active_take: 2 }]} onClose={() => {}} />);
    expect(html).toContain(">Take 1<");
    expect(html).toContain('class="pl-take-name is-playing" title="Play this take over the whole clip. Double-click: rename. Right-click: menu">Take 2<');
    expect(html).not.toContain(">Comp<");
  });
});
