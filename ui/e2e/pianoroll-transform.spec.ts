// The piano roll's Transform clip submenu: the studio's music tools (the MCP's) on the clip,
// in the key the roll highlights, each one undo step.

import type { Page } from "@playwright/test";
import type { Note, Project } from "../src/api/types";
import { addTrackFromUi, expect, expectProject, gridAt, lanesAt, test } from "./fixtures";

const notesOf = (p: Project): Note[] => {
  const c = p.clips[0]?.content;
  return c && c.type === "midi" ? c.notes : [];
};
const item = (page: Page, label: RegExp) =>
  page.getByRole("menu").getByRole("menuitem").filter({ has: page.locator(".cm-label", { hasText: label }) }).first();
const pitchesByStart = (p: Project) => [...notesOf(p)].sort((a, b) => a.start - b.start || a.pitch - b.pitch).map((n) => n.pitch);

test("piano roll: transform the clip with the music tools, one undo each", async ({ studio: page, request }) => {
  await addTrackFromUi(page, request);
  const { lanes, position } = await lanesAt(page, 0, 0);
  await lanes.dblclick({ position });
  await expectProject(request, (p) => p.clips.length === 1, "a clip");
  const grid = page.getByTestId("pianoroll-grid");
  for (const [pitch, beat] of [
    [60, 0],
    [64, 1],
    [67, 2],
  ]) {
    const at = await gridAt(page, pitch, beat);
    await grid.click({ position: at.position });
  }
  await expectProject(request, (p) => notesOf(p).length === 3, "three notes");
  const transform = async (group: RegExp, label: RegExp, menu: RegExp = /^Transform clip$/) => {
    const at = await gridAt(page, 72, 3);
    await grid.click({ position: at.position, button: "right", modifiers: ["Shift"] });
    await item(page, menu).hover();
    await item(page, group).hover();
    await item(page, label).click();
  };

  // Retrograde: the pitches backwards over the same rhythm.
  await transform(/^Melody$/, /^Retrograde/);
  await expectProject(request, (p) => pitchesByStart(p).join() === "67,64,60", "retrograde");

  // Harmonise a 3rd above in C major: C E G gains E G B.
  await transform(/^Harmonise$/, /^3rd above$/);
  let p = await expectProject(request, (p) => notesOf(p).length === 6, "harmonised");
  expect(pitchesByStart(p)).toEqual([67, 71, 64, 67, 60, 64]);

  // Each is one undo step.
  await page.keyboard.press("Control+z");
  p = await expectProject(request, (p) => notesOf(p).length === 3, "undo the harmony");
  expect(pitchesByStart(p)).toEqual([67, 64, 60]);
  await page.keyboard.press("Control+z");
  await expectProject(request, (p) => pitchesByStart(p).join() === "60,64,67", "undo the retrograde");

  // Generate ▸ Chords ▸ Pop: the clip's notes become I V vi IV in the highlighted key.
  const roll = page.locator(".pianoroll");
  await roll.locator(".pr-field", { hasText: "Scale" }).locator("select").nth(0).selectOption({ label: "G" });
  await roll.locator(".pr-field", { hasText: "Scale" }).locator("select").nth(1).selectOption("Major");
  await transform(/^Chords$/, /^Pop \(I V vi IV\)$/, /^Generate/);
  p = await expectProject(request, (p) => notesOf(p).length >= 12, "four chords written");
  // G major: G, D, Em and C are all in the key (no C#, F or the like).
  const pcs = new Set(notesOf(p).map((n) => n.pitch % 12));
  for (const pc of pcs) expect([7, 9, 11, 0, 2, 4, 6]).toContain(pc);
  await page.keyboard.press("Control+z");
  await expectProject(request, (p) => pitchesByStart(p).join() === "60,64,67", "undo the generated chords");
});
