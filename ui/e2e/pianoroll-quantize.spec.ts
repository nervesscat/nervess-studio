// The piano roll's Quantise and Humanise dialogs: off-grid notes quantised at 100 % from the
// dialog (Alt+Q) land on the grid in one undo step; Humanise (Alt+H) moves them and one undo
// puts them back.

import type { Note, Project } from "../src/api/types";
import { addTrackFromUi, expect, expectProject, lanesAt, test } from "./fixtures";

const notesOf = (p: Project): Note[] => {
  const c = p.clips[0]?.content;
  return c && c.type === "midi" ? c.notes : [];
};
const byPitch = (p: Project) => [...notesOf(p)].sort((a, b) => a.pitch - b.pitch);
const near = (a: number, b: number) => Math.abs(a - b) < 1e-6;
const same = (a: Note[], b: Note[]) =>
  a.length === b.length && a.every((n, i) => near(n.start, b[i].start) && near(n.length, b[i].length) && near(n.velocity, b[i].velocity));

test("piano roll: quantise and humanise dialogs, each one undo step", async ({ studio: page, request }) => {
  await addTrackFromUi(page, request);
  const { lanes, position } = await lanesAt(page, 0, 0);
  await lanes.dblclick({ position });
  const clip = (await expectProject(request, (p) => p.clips.length === 1, "a clip")).clips[0];

  // Three notes off the sixteenth grid.
  const off = [
    { pitch: 60, start: 0.1, length: 0.5, velocity: 0.8 },
    { pitch: 62, start: 1.07, length: 0.5, velocity: 0.7 },
    { pitch: 64, start: 2.2, length: 0.5, velocity: 0.6 },
  ];
  const r = await request.post("/api/commands", { data: { commands: [{ type: "add_notes", clip: clip.id, notes: off }] } });
  expect(r.ok()).toBe(true);
  const original = byPitch(await expectProject(request, (p) => notesOf(p).length === 3, "three notes"));
  const grid = page.getByTestId("pianoroll-grid");
  await expect(grid).toHaveAttribute("data-note-count", "3");

  // Alt+Q opens the dialog on every note (nothing selected); Apply at 100 %. (A click on the
  // ruler puts the keyboard focus in the piano roll.)
  await grid.click({ position: { x: 300, y: 10 } });
  await page.keyboard.press("Alt+q");
  const quantise = page.getByRole("dialog", { name: "Quantise" });
  await expect(quantise).toBeVisible();
  await expect(quantise).toContainText("3 notes change");
  await quantise.getByRole("button", { name: "Apply" }).click();
  await expect(quantise).toHaveCount(0);
  let p = await expectProject(
    request,
    (p) => {
      const n = byPitch(p);
      return near(n[0].start, 0) && near(n[1].start, 1) && near(n[2].start, 2.25);
    },
    "the starts are on the grid",
  );
  expect(byPitch(p).map((n) => n.length)).toEqual([0.5, 0.5, 0.5]);

  // One undo restores every note.
  await page.keyboard.press("Control+z");
  await expectProject(request, (p) => same(byPitch(p), original), "one undo restores the off-grid notes");

  // Humanise (Alt+H): the notes change; one undo restores them.
  await expect(grid).toHaveAttribute("data-note-count", "3");
  await page.keyboard.press("Alt+h");
  const humanise = page.getByRole("dialog", { name: "Humanise" });
  await expect(humanise).toBeVisible();
  await humanise.getByRole("button", { name: "Apply" }).click();
  await expect(humanise).toHaveCount(0);
  p = await expectProject(request, (p) => !same(byPitch(p), original), "humanise changed the notes");
  expect(notesOf(p)).toHaveLength(3);
  await page.keyboard.press("Control+z");
  await expectProject(request, (p) => same(byPitch(p), original), "one undo restores the notes");
});
