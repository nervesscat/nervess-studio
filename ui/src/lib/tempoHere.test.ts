import { describe, expect, it } from "vitest";
import { meterCommand, tempoAt, tempoCommand } from "./tempoHere";

const song = {
  tempo_bpm: 112,
  time_signature: [4, 4] as [number, number],
  tempo_changes: [
    { beat: 16, bpm: 90 },
    { beat: 32, bpm: 140 },
  ],
  meter_changes: [{ beat: 16, numerator: 7, denominator: 8 }],
};

describe("the tempo at the playhead", () => {
  it("is the song's own until the first change, then each change's", () => {
    expect(tempoAt(song, 15.9)).toEqual({ bpm: 112, bpmFrom: 0, sig: [4, 4], sigFrom: 0 });
    expect(tempoAt(song, 16)).toEqual({ bpm: 90, bpmFrom: 16, sig: [7, 8], sigFrom: 16 });
    expect(tempoAt(song, 99)).toEqual({ bpm: 140, bpmFrom: 32, sig: [7, 8], sigFrom: 16 });
  });

  it("is set where it starts", () => {
    expect(tempoCommand(100, 0)).toEqual({ type: "set_tempo", bpm: 100 });
    expect(tempoCommand(100, 16)).toEqual({ type: "add_tempo_change", beat: 16, bpm: 100 });
    expect(meterCommand([3, 4], 16)).toEqual({ type: "add_meter_change", beat: 16, numerator: 3, denominator: 4 });
  });
});
