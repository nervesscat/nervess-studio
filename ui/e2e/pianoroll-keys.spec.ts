// Keyboard note editing in the piano roll: walk the selection with [ and ], lengths with
// Shift+arrows, velocity with Alt+Up/Down, a tick nudge with Alt+Left/Right.

import type { Note, Project } from "../src/api/types";
import { addTrackFromUi, expect, expectProject, lanesAt, test } from "./fixtures";

const notesOf = (p: Project): Note[] => {
  const c = p.clips[0]?.content;
  return c && c.type === "midi" ? c.notes : [];
};
const byPitch = (p: Project, pitch: number) => notesOf(p).find((n) => n.pitch === pitch)!;

test("piano roll: edit notes from the keyboard", async ({ studio: page, request }) => {
  await addTrackFromUi(page, request);
  const { lanes, position } = await lanesAt(page, 0, 0);
  await lanes.dblclick({ position });
  const p0 = await expectProject(request, (p) => p.clips.length === 1, "a clip");
  const notes = [60, 62, 64].map((pitch, i) => ({ pitch, start: i, length: 0.5, velocity: 0.5 }));
  const r = await request.post("/api/commands", { data: { commands: [{ type: "add_notes", clip: p0.clips[0].id, notes }] } });
  expect(r.ok()).toBe(true);
  const grid = page.getByTestId("pianoroll-grid");
  await expect(grid).toHaveAttribute("data-note-count", "3");
  const roll = page.locator(".pianoroll");
  await roll.focus();

  // ] twice: the second note (D). Then edit just it.
  await page.keyboard.press("]");
  await page.keyboard.press("]");
  await expect(grid).toHaveAttribute("data-selected-count", "1");
  await page.keyboard.press("Shift+ArrowRight");
  let p = await expectProject(request, (p) => byPitch(p, 62).length === 0.75, "D a 1/16 longer");
  await page.keyboard.press("Alt+ArrowUp");
  await page.keyboard.press("Alt+ArrowUp");
  p = await expectProject(request, (p) => Math.abs(byPitch(p, 62).velocity - 0.6) < 1e-6, "D 10 % louder");
  await page.keyboard.press("Alt+ArrowRight");
  p = await expectProject(request, (p) => Math.abs(byPitch(p, 62).start - (1 + 1 / 960)) < 1e-6, "D a tick later");
  // The others are untouched.
  expect(byPitch(p, 60)).toMatchObject({ start: 0, length: 0.5, velocity: 0.5 });
  expect(byPitch(p, 64)).toMatchObject({ start: 2, length: 0.5, velocity: 0.5 });

  // [ walks back to C; Shift+Left shortens it by a grid step.
  await page.keyboard.press("[");
  await page.keyboard.press("Shift+ArrowLeft");
  await expectProject(request, (p) => byPitch(p, 60).length === 0.25, "C shortened to the grid");

  // Each key is one undo step.
  await page.keyboard.press("Control+z");
  await expectProject(request, (p) => byPitch(p, 60).length === 0.5, "undo the shortening");
});
