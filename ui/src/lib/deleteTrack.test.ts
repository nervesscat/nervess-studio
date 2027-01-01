import { expect, it } from "vitest";
import { deleteTrackAsk } from "./deleteTrack";

it("says what goes with a track, and that a group's tracks stay", () => {
  expect(deleteTrackAsk({ name: "Bass", kind: "instrument" })).toEqual({ text: "Delete track “Bass”?", hint: "Its clips go too." });
  expect(deleteTrackAsk({ name: "Drums", kind: "group" }).hint).toBe("Its tracks stay.");
  expect(deleteTrackAsk({ name: "Hall", kind: "return" }).hint).toMatch(/sends/);
});
