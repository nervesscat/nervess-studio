// The piano roll's arpeggiator: a chord becomes a run in a pattern, in one undo step.

import { addTrackFromUi, expect, expectProject, lanesAt, test } from "./fixtures";
import type { Note, Project } from "../src/api/types";

const notesOf = (p: Project): Note[] => {
  const c = p.clips[0]?.content;
  return c && c.type === "midi" ? c.notes : [];
};

test("piano roll: arpeggiate a chord up-down over two octaves, undo in one step", async ({ studio: page, request }) => {
  await addTrackFromUi(page, request);
  const { lanes, position } = await lanesAt(page, 0, 0);
  await lanes.dblclick({ position });
  const p0 = await expectProject(request, (p) => p.clips.length === 1, "a clip");
  const clip = p0.clips[0].id;
  // A C major chord two beats long.
  const r = await request.post("/api/commands", {
    data: { commands: [{ type: "add_notes", clip, notes: [60, 64, 67].map((pitch) => ({ pitch, start: 0, length: 2, velocity: 0.8 })) }] },
  });
  expect(r.ok()).toBe(true);
  await expect(page.getByTestId("pianoroll-grid")).toHaveAttribute("data-note-count", "3");

  const roll = page.locator(".pianoroll");
  await roll.getByRole("button", { name: "Arp…" }).click();
  const pop = page.getByRole("dialog", { name: "Arpeggiate" });
  await pop.getByRole("combobox", { name: "Arp pattern" }).selectOption({ label: "Up-down" });
  await pop.getByRole("combobox", { name: "Arp rate" }).selectOption({ label: "1/8" });
  await pop.getByRole("combobox", { name: "Arp octaves" }).selectOption({ label: "2" });
  await pop.getByRole("button", { name: /^Arpeggiate \(4 notes\)$/ }).click();

  const p = await expectProject(request, (p) => notesOf(p).length === 4, "a run of four eighths");
  const run = [...notesOf(p)].sort((a, b) => a.start - b.start);
  expect(run.map((n) => n.pitch)).toEqual([60, 64, 67, 72]);
  expect(run.map((n) => n.start)).toEqual([0, 0.5, 1, 1.5]);

  await page.keyboard.press("Control+z");
  const back = await expectProject(request, (p) => notesOf(p).length === 3, "one undo brings the chord back");
  expect(notesOf(back).every((n) => n.start === 0 && n.length === 2)).toBe(true);
});
