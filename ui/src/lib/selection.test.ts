import { describe, expect, it } from "vitest";
import type { Device, Project } from "../api/types";
import { deviceForTrack, followDevice, ownerOf } from "./selection";

const device = (id: number): Device => ({ id, kind: "synth.multisampler", name: "", params: {}, data: {}, bypass: false });

const project = {
  tracks: [
    { id: 3, instrument: device(563), bus: { effects: [] } },
    { id: 6, instrument: null, bus: { effects: [] } },
    { id: 7, instrument: device(700), bus: { effects: [device(701)] } },
  ],
  master: { effects: [device(900)] },
} as unknown as Project;

describe("device selection", () => {
  it("finds a device's owner track, the master or nothing", () => {
    expect(ownerOf(project, 563)).toBe(3);
    expect(ownerOf(project, 701)).toBe(7);
    expect(ownerOf(project, 900)).toBeNull();
    expect(ownerOf(project, 1)).toBeUndefined();
  });

  it("follows a device once, so editing the track you selected does not snap back", () => {
    // Track 3's Multisampler is selected; then the person selects Track 6 and gives it an instrument.
    expect(followDevice(project, 563, 3, null)).toEqual({ followed: 563, master: false });
    // The project update that follows (Track 6's set_instrument) must not select Track 3 again.
    expect(followDevice(project, 563, 6, 563)).toEqual({ followed: 563 });
    // A device selected elsewhere still brings its chain into the rack.
    expect(followDevice(project, 700, 6, 563)).toEqual({ followed: 700, master: false, track: 7 });
    // A master device shows the master chain; selecting nothing resets the last followed device.
    expect(followDevice(project, 900, 7, 700)).toEqual({ followed: 900, master: true });
    expect(followDevice(project, null, 7, 900)).toEqual({ followed: null });
    // A device the project does not hold yet is not followed, so it is followed when it arrives.
    expect(followDevice(project, 42, 7, 900)).toEqual({ followed: 900 });
  });

  it("keeps only a device the selected track (or the master, with no track) holds", () => {
    expect(deviceForTrack(project, 563, 6)).toBeNull();
    expect(deviceForTrack(project, 563, 3)).toBe(563);
    expect(deviceForTrack(project, 900, 6)).toBeNull();
    expect(deviceForTrack(project, 900, null)).toBe(900);
    expect(deviceForTrack(project, 42, 6)).toBe(42);
    expect(deviceForTrack(project, null, 6)).toBeNull();
  });
});
