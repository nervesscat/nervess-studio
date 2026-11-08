// The piano roll's Time submenu: repeat to fill, insert and remove space at the cursor.

import type { Page } from "@playwright/test";
import type { Note, Project } from "../src/api/types";
import { addTrackFromUi, expect, expectProject, gridAt, lanesAt, test } from "./fixtures";

const notesOf = (p: Project): Note[] => {
  const c = p.clips[0]?.content;
  return c && c.type === "midi" ? c.notes : [];
};
const starts = (p: Project) => notesOf(p).map((n) => n.start).sort((a, b) => a - b);
const item = (page: Page, label: RegExp) =>
  page.getByRole("menu").getByRole("menuitem").filter({ has: page.locator(".cm-label", { hasText: label }) }).first();

test("piano roll Time: repeat to fill, insert and remove space, one undo each", async ({ studio: page, request }) => {
  await addTrackFromUi(page, request);
  const { lanes, position } = await lanesAt(page, 0, 0);
  await lanes.dblclick({ position });
  const p0 = await expectProject(request, (p) => p.clips.length === 1, "a clip");
  const clip = p0.clips[0];
  const r = await request.post("/api/commands", {
    data: { commands: [{ type: "add_notes", clip: clip.id, notes: [36, 38].map((pitch, i) => ({ pitch, start: i, length: 1, velocity: 0.8 })) }] },
  });
  expect(r.ok()).toBe(true);
  const grid = page.getByTestId("pianoroll-grid");
  await expect(grid).toHaveAttribute("data-note-count", "2");
  const time = async (label: RegExp) => {
    // A row a few keys under the top of the view, wherever it scrolled to.
    const top = Math.floor(Number(await grid.getAttribute("data-top-pitch")));
    const at = await gridAt(page, top - 3, 3.5);
    await grid.click({ position: at.position, button: "right", modifiers: ["Shift"] });
    await item(page, /^Time$/).hover();
    await item(page, label).click();
  };

  // A two-beat pattern fills the clip.
  await time(/^Repeat the notes to fill the clip$/);
  const per = clip.length / 2;
  let p = await expectProject(request, (p) => notesOf(p).length === 2 * per, "the clip filled");
  expect(starts(p)).toEqual(Array.from({ length: 2 * per }, (_, i) => i));
  await page.keyboard.press("Control+z");
  await expectProject(request, (p) => notesOf(p).length === 2, "undo the fill");

  // The cursor is at the clip's start: insert a grid step (1/16) moves both notes later.
  await time(/^Insert a grid step at the cursor$/);
  p = await expectProject(request, (p) => starts(p).join() === "0.25,1.25", "space inserted");
  // Remove a bar at the cursor: the notes inside it go.
  await time(/^Remove a bar at the cursor$/);
  await expectProject(request, (p) => notesOf(p).length === 0, "the bar removed");
  await page.keyboard.press("Control+z");
  await expectProject(request, (p) => starts(p).join() === "0.25,1.25", "one undo brings them back");
});
