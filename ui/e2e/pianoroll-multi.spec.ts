// Several notes at once in the piano roll: a Ctrl-drag copies the selection (the originals
// stay), and dragging one selected note's velocity bar moves every selected note's velocity
// by the same amount; each is one undo step.

import type { Note, Project } from "../src/api/types";
import { addTrackFromUi, expect, expectProject, gridAt, lanesAt, test } from "./fixtures";

const notesOf = (p: Project): Note[] => {
  const c = p.clips[0]?.content;
  return c && c.type === "midi" ? c.notes : [];
};

test("piano roll: Ctrl-drag copies the selection; a velocity drag moves all selected", async ({ studio: page, request }) => {
  await addTrackFromUi(page, request);
  const { lanes, position } = await lanesAt(page, 0, 0);
  await lanes.dblclick({ position });
  await expectProject(request, (p) => p.clips.length === 1, "a clip");
  const grid = page.getByTestId("pianoroll-grid");
  for (const [pitch, beat] of [
    [60, 0],
    [64, 0],
  ]) {
    const at = await gridAt(page, pitch, beat);
    await grid.click({ position: at.position });
  }
  await expectProject(request, (p) => notesOf(p).length === 2, "a dyad");
  await grid.focus();
  await page.keyboard.press("Control+a");
  await expect(grid).toHaveAttribute("data-selected-count", "2");

  // Ctrl-drag the C two beats later: both notes copied there, the originals stay.
  const box = (await grid.boundingBox())!;
  const from = await gridAt(page, 60, 0);
  const to = await gridAt(page, 60, 2);
  await page.keyboard.down("Control");
  await page.mouse.move(box.x + from.position.x + 2, box.y + from.position.y);
  await page.mouse.down();
  for (let i = 1; i <= 6; i++) await page.mouse.move(box.x + from.position.x + 2 + ((to.position.x - from.position.x) * i) / 6, box.y + from.position.y);
  await page.mouse.up();
  await page.keyboard.up("Control");
  let p = await expectProject(request, (p) => notesOf(p).length === 4, "copied");
  const at = (beat: number) => notesOf(p).filter((n) => n.start === beat).map((n) => n.pitch).sort();
  expect(at(0)).toEqual([60, 64]);
  expect(at(2)).toEqual([60, 64]);
  await expect(grid).toHaveAttribute("data-note-count", "4");
  await expect(grid).toHaveAttribute("data-selected-count", "2");

  // The copies are selected: drag one's velocity bar (beat 2) down; both copies get quieter.
  const before = notesOf(p).filter((n) => n.start === 2).map((n) => n.velocity);
  const x = box.x + to.position.x;
  await page.mouse.move(x, box.y + box.height - 40);
  await page.mouse.down();
  for (let i = 1; i <= 5; i++) await page.mouse.move(x, box.y + box.height - 40 + i * 6);
  await page.mouse.up();
  p = await expectProject(request, (p) => notesOf(p).filter((n) => n.start === 2).every((n) => n.velocity < before[0] - 0.1), "both copies quieter");
  for (const n of notesOf(p).filter((n) => n.start === 0)) expect(n.velocity).toBeCloseTo(before[0], 2);

  // One undo restores the velocities; another removes the copies.
  await page.keyboard.press("Control+z");
  await expectProject(request, (p) => notesOf(p).filter((n) => n.start === 2).every((n) => Math.abs(n.velocity - before[0]) < 1e-3), "velocity undone");
  await page.keyboard.press("Control+z");
  await expectProject(request, (p) => notesOf(p).length === 2, "copy undone");
});
