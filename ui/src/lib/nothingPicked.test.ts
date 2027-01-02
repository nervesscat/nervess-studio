import { expect, it } from "vitest";
import { getToasts } from "../overlays/toasts";
import { nothingPicked } from "./nothingPicked";

it("says what an edit key is missing, with what can be done instead", () => {
  const run = () => {};
  nothingPicked("duplicate", "clip", { label: "Duplicate track Bass", run });
  nothingPicked("paste", "note");
  const [a, b] = getToasts().slice(-2);
  expect([a.text, a.action?.label]).toEqual(["No clip is selected.", "Duplicate track Bass"]);
  expect([b.text, b.action]).toEqual(["No note has been copied yet.", undefined]);
});
