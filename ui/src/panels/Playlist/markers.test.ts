import { describe, expect, it } from "vitest";
import type { Marker } from "../../api/types";
import type { View } from "./geometry";
import { hitMarker, neighbourMarker, nextMarkerColor, sectionAt, withMarkerAt } from "./markers";

const v: View = { pxPerBeat: 10, scrollX: 0, scrollY: 0, trackH: 40 };
const mk = (id: number, beat: number, name = "M"): Marker => ({ id, beat, name, color: "" });
const markers = [mk(1, 0, "Intro"), mk(2, 16, "Verse"), mk(3, 17, "X"), mk(4, 32, "Drop")];

describe("markers", () => {
  it("hits a flag by its label, clipped at the next marker", () => {
    expect(hitMarker(markers, 2, v)?.id).toBe(1);
    expect(hitMarker(markers, -3, v)?.id).toBe(1);
    // "Verse" would be 40 px wide but the next marker is 10 px away; the later flag wins there.
    expect(hitMarker(markers, 165, v)?.id).toBe(2);
    expect(hitMarker(markers, 172, v)?.id).toBe(3);
    expect(hitMarker(markers, 250, v)).toBeNull();
  });

  it("finds the section around a beat", () => {
    expect(sectionAt(markers, 5, 64)).toEqual({ marker: markers[0], region: [0, 16] });
    expect(sectionAt(markers, 16, 64)?.region).toEqual([16, 17]);
    expect(sectionAt(markers, 40, 64)?.region).toEqual([32, 64]);
    expect(sectionAt([mk(1, 8)], 4, 64)).toBeNull();
    // The last section of an empty song has no length.
    expect(sectionAt([mk(1, 8)], 9, 0)).toBeNull();
  });

  it("jumps to the next and previous marker", () => {
    expect(neighbourMarker(markers, 0, 1)?.id).toBe(2);
    expect(neighbourMarker(markers, 16, -1)?.id).toBe(1);
    expect(neighbourMarker(markers, 20, -1)?.id).toBe(3);
    expect(neighbourMarker(markers, 32, 1)).toBeNull();
    expect(neighbourMarker(markers, 0, -1)).toBeNull();
  });

  it("cycles colours and previews a move in time order", () => {
    expect(nextMarkerColor("")).not.toBe("");
    expect(nextMarkerColor("#56c2b5")).toBe("");
    expect(nextMarkerColor("#123456")).toBe("");
    expect(withMarkerAt(markers, 1, 20).map((m) => m.id)).toEqual([2, 3, 1, 4]);
  });
});
