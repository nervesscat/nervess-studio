// Velocity shapes from the piano roll's Velocity submenu: a crescendo across the selection.

import type { Page } from "@playwright/test";
import type { Note, Project } from "../src/api/types";
import { addTrackFromUi, expect, expectProject, lanesAt, test } from "./fixtures";

const notesOf = (p: Project): Note[] => {
  const c = p.clips[0]?.content;
  return c && c.type === "midi" ? c.notes : [];
};
const vels = (p: Project) => [...notesOf(p)].sort((a, b) => a.start - b.start).map((n) => n.velocity);
const item = (page: Page, label: RegExp) =>
  page.getByRole("menu").getByRole("menuitem").filter({ has: page.locator(".cm-label", { hasText: label }) }).first();

test("piano roll: crescendo and compress from the Velocity submenu, one undo each", async ({ studio: page, request }) => {
  await addTrackFromUi(page, request);
  const { lanes, position } = await lanesAt(page, 0, 0);
  await lanes.dblclick({ position });
  const p0 = await expectProject(request, (p) => p.clips.length === 1, "a clip");
  const r = await request.post("/api/commands", {
    data: { commands: [{ type: "add_notes", clip: p0.clips[0].id, notes: [0, 1, 2].map((start) => ({ pitch: 60, start, length: 0.5, velocity: 0.5 })) }] },
  });
  expect(r.ok()).toBe(true);
  const grid = page.getByTestId("pianoroll-grid");
  await expect(grid).toHaveAttribute("data-note-count", "3");
  const roll = page.locator(".pianoroll");
  const velocityMenu = async (label: RegExp) => {
    await roll.focus();
    await page.keyboard.press("Control+a");
    // On the first note (the whole selection stays selected).
    const n = async (a: string) => Number(await grid.getAttribute(a));
    const [beatPx, keyH, scroll, top] = [await n("data-beat-px"), await n("data-key-h"), await n("data-scroll-beat"), await n("data-top-pitch")];
    await grid.click({ position: { x: 52 + (0.25 - scroll) * beatPx, y: 20 + (top - 60) * keyH + keyH / 2 }, button: "right", modifiers: ["Shift"] });
    await item(page, /^Velocity$/).hover();
    await item(page, label).click();
  };

  await velocityMenu(/^Crescendo/);
  await expectProject(request, (p) => vels(p).join() === "0.4,0.7,1", "a crescendo");
  await velocityMenu(/^Compress/);
  await expectProject(request, (p) => vels(p).join() === "0.55,0.7,0.85", "compressed around 70 %");
  await page.keyboard.press("Control+z");
  await expectProject(request, (p) => vels(p).join() === "0.4,0.7,1", "undo the compress");
  await page.keyboard.press("Control+z");
  await expectProject(request, (p) => vels(p).join() === "0.5,0.5,0.5", "undo the crescendo");
});
