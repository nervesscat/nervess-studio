// The piano roll's Strum… popover: chords strummed up or down with a spread and taper.

import type { Note, Project } from "../src/api/types";
import { addTrackFromUi, expect, expectProject, lanesAt, test } from "./fixtures";

const notesOf = (p: Project): Note[] => {
  const c = p.clips[0]?.content;
  return c && c.type === "midi" ? c.notes : [];
};

test("piano roll: strum a chord up with a 1/64-note spread, undo in one step", async ({ studio: page, request }) => {
  await addTrackFromUi(page, request);
  const { lanes, position } = await lanesAt(page, 0, 0);
  await lanes.dblclick({ position });
  const p0 = await expectProject(request, (p) => p.clips.length === 1, "a clip");
  const r = await request.post("/api/commands", {
    data: { commands: [{ type: "add_notes", clip: p0.clips[0].id, notes: [60, 64, 67].map((pitch) => ({ pitch, start: 0, length: 1, velocity: 1 })) }] },
  });
  expect(r.ok()).toBe(true);
  await expect(page.getByTestId("pianoroll-grid")).toHaveAttribute("data-note-count", "3");

  await page.locator(".pianoroll").getByRole("button", { name: "Strum…" }).click();
  const pop = page.getByRole("dialog", { name: "Strum" });
  await pop.getByRole("combobox", { name: "Strum spread" }).selectOption({ label: "1/64" });
  await pop.getByRole("combobox", { name: "Strum direction" }).selectOption({ label: "Up" });
  await pop.getByRole("combobox", { name: "Strum taper" }).selectOption({ label: "20%" });
  await pop.getByRole("button", { name: "Strum", exact: true }).click();

  const p = await expectProject(request, (p) => notesOf(p).some((n) => n.start > 0), "strummed");
  const at = (pitch: number) => notesOf(p).find((n) => n.pitch === pitch)!;
  // Up: high to low, a 1/64 note (a sixteenth of a beat) apart, ends kept, the last string 20 % softer.
  expect([67, 64, 60].map((x) => at(x).start)).toEqual([0, 0.0625, 0.125]);
  expect([67, 64, 60].map((x) => at(x).start + at(x).length)).toEqual([1, 1, 1]);
  expect(at(60).velocity).toBeCloseTo(0.8);

  await page.keyboard.press("Control+z");
  await expectProject(request, (p) => notesOf(p).every((n) => n.start === 0 && n.length === 1), "one undo");

  // The keys are still the piano roll's. Escape closes the settings and leaves the notes they are for selected; one note is no chord.
  const count = page.locator(".pr-count");
  await page.keyboard.press("Control+a");
  await expect(count).toContainText("3 / 3");
  await page.locator(".pianoroll").getByRole("button", { name: "Strum…" }).click();
  await page.keyboard.press("Escape");
  await expect(pop).toBeHidden();
  await expect(count).toContainText("3 / 3");
  await request.post("/api/commands", { data: { commands: [{ type: "remove_notes", clip: p0.clips[0].id, notes: notesOf(p).slice(1).map((n) => n.id) }] } });
  await page.locator(".pianoroll").getByRole("button", { name: "Strum…" }).click();
  await expect(pop.getByRole("button", { name: "No chords to strum" })).toBeDisabled();
});
