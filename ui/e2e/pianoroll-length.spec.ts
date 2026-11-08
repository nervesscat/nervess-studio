// The piano roll's Length submenu: fixed lengths, legato with a gap, doubling; one undo each.

import type { Page } from "@playwright/test";
import type { Note, Project } from "../src/api/types";
import { addTrackFromUi, expect, expectProject, gridAt, lanesAt, test } from "./fixtures";

const notesOf = (p: Project): Note[] => {
  const c = p.clips[0]?.content;
  return c && c.type === "midi" ? c.notes : [];
};
const lengths = (p: Project) => [...notesOf(p)].sort((a, b) => a.start - b.start).map((n) => n.length);
const item = (page: Page, label: RegExp) =>
  page.getByRole("menu").getByRole("menuitem").filter({ has: page.locator(".cm-label", { hasText: label }) }).first();

test("piano roll Length: fixed, legato with a gap, double; one undo each", async ({ studio: page, request }) => {
  await addTrackFromUi(page, request);
  const { lanes, position } = await lanesAt(page, 0, 0);
  await lanes.dblclick({ position });
  const p0 = await expectProject(request, (p) => p.clips.length === 1, "a clip");
  const r = await request.post("/api/commands", {
    data: { commands: [{ type: "add_notes", clip: p0.clips[0].id, notes: [0, 1, 2].map((start, i) => ({ pitch: 60 + 2 * i, start, length: 0.25, velocity: 0.8 })) }] },
  });
  expect(r.ok()).toBe(true);
  const grid = page.getByTestId("pianoroll-grid");
  await expect(grid).toHaveAttribute("data-note-count", "3");
  const length = async (label: RegExp) => {
    const top = Math.floor(Number(await grid.getAttribute("data-top-pitch")));
    const at = await gridAt(page, top - 3, 3.5);
    await grid.click({ position: at.position, button: "right", modifiers: ["Shift"] });
    await item(page, /^Length$/).hover();
    await item(page, label).click();
  };

  await length(/^Legato, 1\/32 gap$/);
  await expectProject(request, (p) => lengths(p).join() === "0.875,0.875,0.25", "legato with a gap");
  await length(/^Double/);
  await expectProject(request, (p) => lengths(p).join() === "1.75,1.75,0.5", "doubled");
  await length(/^1\/8$/);
  await expectProject(request, (p) => lengths(p).join() === "0.5,0.5,0.5", "eighths");
  for (const back of ["1.75,1.75,0.5", "0.875,0.875,0.25", "0.25,0.25,0.25"]) {
    await page.keyboard.press("Control+z");
    await expectProject(request, (p) => lengths(p).join() === back, `undo to ${back}`);
  }
});
