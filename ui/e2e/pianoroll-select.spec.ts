// The piano roll's Select submenu: notes picked by rule, within the selection or among all.

import type { Page } from "@playwright/test";
import { addTrackFromUi, expect, expectProject, gridAt, lanesAt, test } from "./fixtures";

const item = (page: Page, label: RegExp) =>
  page.getByRole("menu").getByRole("menuitem").filter({ has: page.locator(".cm-label", { hasText: label }) }).first();

test("piano roll: Select by rule, then edit just those notes", async ({ studio: page, request }) => {
  await addTrackFromUi(page, request);
  const { lanes, position } = await lanesAt(page, 0, 0);
  await lanes.dblclick({ position });
  const p0 = await expectProject(request, (p) => p.clips.length === 1, "a clip");
  const clip = p0.clips[0].id;
  // Four C-major chords, one per beat; the third one quiet.
  const notes = [0, 1, 2, 3].flatMap((beat) => [60, 64, 67].map((pitch) => ({ pitch, start: beat, length: 1, velocity: beat === 2 ? 0.3 : 0.8 })));
  const r = await request.post("/api/commands", { data: { commands: [{ type: "add_notes", clip, notes }] } });
  expect(r.ok()).toBe(true);
  const grid = page.getByTestId("pianoroll-grid");
  await expect(grid).toHaveAttribute("data-note-count", "12");

  // Opening the clip hands the keys to the roll: Ctrl+A is its notes, not every clip.
  await lanes.dblclick({ position });
  await expect(page.locator(".pianoroll")).toBeFocused();
  await page.keyboard.press("Control+a");
  await expect(grid).toHaveAttribute("data-selected-count", "12");
  await page.keyboard.press("Escape");
  await expect(grid).toHaveAttribute("data-selected-count", "0");

  const select = async (label: RegExp) => {
    const at = await gridAt(page, 72, 2);
    await grid.click({ position: at.position, button: "right", modifiers: ["Shift"] });
    await item(page, /^Select$/).hover();
    await item(page, label).click();
  };

  // Nothing selected: among all notes. Then within that selection.
  await select(/^Quiet/);
  await expect(grid).toHaveAttribute("data-selected-count", "3");
  await select(/^Top note of each chord$/);
  await expect(grid).toHaveAttribute("data-selected-count", "1");

  // Among all again, every 2nd chord, then raise just those an octave.
  await page.locator(".pianoroll").focus();
  await page.keyboard.press("Control+a");
  await expect(grid).toHaveAttribute("data-selected-count", "12");
  await select(/^Every 2nd note$/);
  await expect(grid).toHaveAttribute("data-selected-count", "6");
  // The menu took the focus: back to the roll for its keys.
  await page.locator(".pianoroll").focus();
  await page.keyboard.press("Shift+ArrowUp");
  const p = await expectProject(request, (p) => {
    const c = p.clips[0].content;
    return c.type === "midi" && c.notes.filter((n) => n.pitch >= 72).length === 6;
  }, "the 1st and 3rd chords up an octave");
  const c = p.clips[0].content;
  if (c.type !== "midi") throw new Error("midi");
  expect([...new Set(c.notes.filter((n) => n.pitch >= 72).map((n) => n.start))].sort()).toEqual([0, 2]);
});
