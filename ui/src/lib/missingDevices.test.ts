import { expect, it } from "vitest";
import type { Device, Project } from "../api/types";
import { isMissing, missingDevices, missingNotice } from "./missingDevices";

const dev = (id: number, kind: string, name: string) => ({ id, kind, name, bypass: false, params: {} }) as unknown as Device;
const bus = (...effects: Device[]) => ({ effects, volume_db: 0, pan: 0 });
const project = {
  tracks: [
    { id: 1, instrument: dev(10, "clap:acme", "SuperLead"), bus: bus(dev(11, "fx.eq", "EQ")) },
    { id: 2, instrument: dev(12, "synth.poly", "Poly"), bus: bus(dev(13, "vst3:verb", "Big Verb")) },
  ],
  master: bus(dev(14, "vst3:verb", "Big Verb")),
} as unknown as Project;
const known = [{ kind: "synth.poly" }, { kind: "fx.eq" }];

it("finds what a song needs and this studio does not have", () => {
  const missing = missingDevices(project, known);
  expect(missing.map((m) => [m.device.id, m.track])).toEqual([[10, 1], [13, 2], [14, null]]);
  expect(missingNotice(missing)).toBe("This song uses plugins that are not installed here: SuperLead, Big Verb.");
});

it("calls nothing missing before the devices are listed", () => {
  expect(isMissing({ kind: "synth.poly" }, [])).toBe(false);
});
