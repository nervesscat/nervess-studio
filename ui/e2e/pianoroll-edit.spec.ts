// Piano roll editing by mouse and keyboard: move a note, resize it by its end, set its velocity
// in the lane, transpose and nudge with the arrows, duplicate, select all and delete, and undo.

import type { Note, Project } from "../src/api/types";
import { addTrackFromUi, expect, expectProject, gridAt, lanesAt, test } from "./fixtures";

const notesOf = (p: Project): Note[] => {
  const c = p.clips[0]?.content;
  return c && c.type === "midi" ? c.notes : [];
};
const near = (a: number, b: number) => Math.abs(a - b) < 1e-6;

test("piano roll: move, resize, velocity, arrows, duplicate, delete and undo", async ({ studio: page, request }) => {
  await addTrackFromUi(page, request);
  const { lanes, position } = await lanesAt(page, 0, 0);
  await lanes.dblclick({ position });
  await expectProject(request, (p) => p.clips.length === 1, "a clip");

  // Draw a C4 at beat 0.
  {
    const { grid, position } = await gridAt(page, 60, 0);
    await grid.click({ position });
  }
  let p = await expectProject(request, (p) => notesOf(p).length === 1, "a note is drawn");
  const drawn = notesOf(p)[0];
  expect(drawn).toMatchObject({ pitch: 60, start: 0 });

  // Drag its body two beats later and up to E4: one note, moved (not copied).
  {
    const from = await gridAt(page, 60, 0);
    const to = await gridAt(page, 64, 2);
    const box = (await from.grid.boundingBox())!;
    await page.mouse.move(box.x + from.position.x + 1, box.y + from.position.y);
    await page.mouse.down();
    for (let i = 1; i <= 5; i++) {
      const t = i / 5;
      await page.mouse.move(box.x + from.position.x + 1 + (to.position.x - from.position.x) * t, box.y + from.position.y + (to.position.y - from.position.y) * t);
    }
    await page.mouse.up();
  }
  p = await expectProject(request, (p) => notesOf(p).length === 1 && notesOf(p)[0].pitch === 64 && near(notesOf(p)[0].start, 2), "the note moved to E4 at beat 2");
  const moved = notesOf(p)[0];
  expect(moved.id).toBe(drawn.id);
  expect(near(moved.length, drawn.length)).toBe(true);

  // Drag its right end one beat further: longer, same start.
  {
    const end = await gridAt(page, 64, moved.start + moved.length);
    const target = await gridAt(page, 64, moved.start + moved.length + 1);
    const box = (await end.grid.boundingBox())!;
    const x0 = box.x + end.position.x - 3 - 2;
    await page.mouse.move(x0, box.y + end.position.y);
    await page.mouse.down();
    for (let i = 1; i <= 5; i++) await page.mouse.move(x0 + ((target.position.x - end.position.x) * i) / 5, box.y + end.position.y);
    await page.mouse.up();
  }
  p = await expectProject(request, (p) => notesOf(p)[0].length > moved.length + 0.5, "the note is longer");
  expect(near(notesOf(p)[0].start, 2)).toBe(true);
  const resized = notesOf(p)[0];

  // Its velocity bar dragged to the bottom of the lane: quieter.
  {
    const grid = page.getByTestId("pianoroll-grid");
    const box = (await grid.boundingBox())!;
    const { position } = await gridAt(page, 64, 2);
    const x = box.x + position.x;
    await page.mouse.move(x, box.y + box.height - 40);
    await page.mouse.down();
    for (let i = 1; i <= 5; i++) await page.mouse.move(x, box.y + box.height - 40 + i * 6);
    await page.mouse.up();
  }
  p = await expectProject(request, (p) => notesOf(p)[0].velocity < resized.velocity - 0.1, "the note is quieter");
  const quiet = notesOf(p)[0];
  expect(quiet.velocity).toBeGreaterThan(0);
  expect(quiet.pitch).toBe(64);

  // Arrows: up a semitone, Shift+up an octave, right nudges later by the grid.
  const grid = page.getByTestId("pianoroll-grid");
  await grid.focus();
  // Each key acts on the UI's copy of the note, which follows the studio's answer: wait for the
  // inspector to show the change before the next key.
  const field = (name: string) => page.locator(".pr-inspector .pr-field", { hasText: name });
  await page.keyboard.press("ArrowUp");
  p = await expectProject(request, (p) => notesOf(p)[0].pitch === 65, "transposed up");
  await expect(field("Pitch")).toContainText("F4");
  await page.keyboard.press("Shift+ArrowUp");
  p = await expectProject(request, (p) => notesOf(p)[0].pitch === 77, "an octave up");
  await expect(field("Pitch")).toContainText("F5");
  const startBefore = (await field("Start").textContent()) ?? "";
  await page.keyboard.press("ArrowRight");
  p = await expectProject(request, (p) => notesOf(p)[0].start > 2, "nudged later");
  await expect(field("Start")).not.toHaveText(startBefore);

  // Ctrl+D duplicates after the selection; Ctrl+A and Delete empty the clip.
  await page.keyboard.press("Control+d");
  p = await expectProject(request, (p) => notesOf(p).length === 2, "duplicated");
  const [a, b] = [...notesOf(p)].sort((x, y) => x.start - y.start);
  expect(b.pitch).toBe(a.pitch);
  expect(b.start).toBeGreaterThanOrEqual(a.start + a.length - 1e-6);
  // (The UI has the duplicate once the socket brought it: then Ctrl+A selects both.)
  await expect(grid).toHaveAttribute("data-note-count", "2");
  await page.keyboard.press("Control+a");
  await expect(grid).toHaveAttribute("data-selected-count", "2");
  await page.keyboard.press("Delete");
  await expectProject(request, (p) => notesOf(p).length === 0, "all notes deleted");

  // Undo brings both back.
  await page.keyboard.press("Control+z");
  await expectProject(request, (p) => notesOf(p).length === 2, "undo restores the notes");
});
