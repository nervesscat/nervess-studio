import { expect, it } from "vitest";
import type { Project } from "../api/types";
import { nameDevices } from "./deviceNames";

const dev = (kind: string, name: string) => ({ id: 1, kind, name, params: {}, data: {}, bypass: false });
const song = (instrument: unknown, effects: unknown[]) =>
  ({ tracks: [{ id: 1, instrument, bus: { effects: [] } }], master: { effects } }) as unknown as Project;
const infos = [{ kind: "synth.poly", name: "Poly" }, { kind: "fx.eq", name: "Parametric EQ" }];

it("gives a device that was left unnamed its display name, and keeps a given one", () => {
  const p = nameDevices(song(dev("synth.poly", "synth.poly"), [dev("fx.eq", "My EQ"), dev("clap:x", "clap:x")]), infos);
  expect(p.tracks[0].instrument?.name).toBe("Poly");
  expect(p.master.effects.map((d) => d.name)).toEqual(["My EQ", "clap:x"]);
  const whole = song(dev("synth.poly", "Poly"), []);
  expect(nameDevices(whole, infos)).toBe(whole);
});
