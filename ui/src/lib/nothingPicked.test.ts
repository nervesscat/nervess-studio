import { expect, it } from "vitest";
import { getToasts } from "../overlays/toasts";
import { holdsNoNotes, nothingPicked } from "./nothingPicked";

it("says what an edit key is missing, with what can be done instead", () => {
  const run = () => {};
  nothingPicked("duplicate", "clip", { label: "Duplicate track Bass", run });
  nothingPicked("paste", "note");
  const [a, b] = getToasts().slice(-2);
  expect([a.text, a.action?.label]).toEqual(["No clip is selected.", "Duplicate track Bass"]);
  expect([b.text, b.action]).toEqual(["No note has been copied yet.", undefined]);
});

it("says why a track's lane makes no clip, and nothing where it does", () => {
  expect(holdsNoNotes({ name: "Vocals", kind: "audio" })).toBe("“Vocals” is an audio track: drag a sample onto it, or record.");
  expect(holdsNoNotes({ name: "Hall", kind: "return" })).toContain("sends");
  expect(holdsNoNotes({ name: "Drums", kind: "group" })).toContain("tracks in it");
  expect(holdsNoNotes({ name: "Keys", kind: "instrument" })).toBeNull();
});
