import { describe, expect, it, vi } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import type { DeviceInfoWithPresets, Project } from "../../api/types";
import { Presets } from "./index";

// Server rendering reads a zustand store's initial state, so the panel gets a fixed one.
const state: Record<string, unknown> = { setError: () => {} };
vi.mock("../../store", () => ({
  useStudio: Object.assign((select: (s: unknown) => unknown) => select(state), { getState: () => state }),
}));

const fm: DeviceInfoWithPresets = {
  kind: "synth.fm4", name: "FM4", role: "instrument", category: "FM", description: "", params: [],
  presets: [{ name: "Glass Bell", tags: ["bell"], params: [] }],
};

describe("Presets panel", () => {
  it("lists factory presets with tabs, filters and the selected track's instrument as target", () => {
    const project = {
      name: "Song", tempo_bpm: 120, time_signature: [4, 4], clips: [], markers: [], loop_region: null, next_id: 3,
      master: { volume_db: 0, pan: 0, effects: [] },
      tracks: [{ id: 1, name: "Keys", kind: "instrument", color: "#fff", mute: false, solo: false, armed: false,
        instrument: { id: 2, kind: "synth.fm4", name: "FM4", params: {}, data: {}, bypass: false },
        bus: { volume_db: 0, pan: 0, effects: [] } }],
    } as unknown as Project;
    Object.assign(state, { devices: [fm], project, selectedTrack: 1, selectedDevice: null });
    const html = renderToStaticMarkup(<Presets />);
    for (const label of ["Devices", "Chains", "Templates"]) expect(html).toContain(label);
    expect(html).toContain("Glass Bell");
    expect(html).toContain('class="ps-row applies"');
    expect(html).toContain("Search name, tags");
    expect(html).toContain("Save device");
    expect(html).not.toContain("ps-badge");
  });
});
