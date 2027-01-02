// Context menus in the editors: the piano roll's note menu (Shift+right-click) with Octave up,
// the Velocity submenu, Select all on the empty grid and Delete; the device card's menu with
// Bypass, the Presets submenu, Move right and Remove.

import type { Page } from "@playwright/test";
import type { Note, Project } from "../src/api/types";
import { addTrackFromUi, expect, expectProject, gridAt, lanesAt, project, test } from "./fixtures";

const notesOf = (p: Project): Note[] => {
  const c = p.clips[0]?.content;
  return c && c.type === "midi" ? c.notes : [];
};
/** A menu entry by its label alone (its name also holds the key hint). */
const item = (page: Page, label: RegExp) =>
  page.getByRole("menu").getByRole("menuitem").filter({ has: page.locator(".cm-label", { hasText: label }) }).first();

test("piano roll note menu: octave up, velocity submenu, select all, delete", async ({ studio: page, request }) => {
  await addTrackFromUi(page, request);
  const { lanes, position } = await lanesAt(page, 0, 0);
  await lanes.dblclick({ position });
  await expectProject(request, (p) => p.clips.length === 1, "a clip");
  const grid = page.getByTestId("pianoroll-grid");
  for (const [pitch, beat] of [
    [60, 0],
    [64, 1],
  ]) {
    const at = await gridAt(page, pitch, beat);
    await grid.click({ position: at.position });
  }
  await expectProject(request, (p) => notesOf(p).length === 2, "two notes");
  await expect(grid).toHaveAttribute("data-note-count", "2");
  const menuOn = async (pitch: number, beat: number) => {
    const at = await gridAt(page, pitch, beat);
    await grid.click({ position: at.position, button: "right", modifiers: ["Shift"] });
    await expect(page.getByRole("menu")).toBeVisible();
  };

  // On the C: Octave up moves just it.
  await menuOn(60, 0);
  await expect(item(page, /^Delete note$/)).toBeVisible();
  await item(page, /^Octave up$/).click();
  let p = await expectProject(request, (p) => notesOf(p).some((n) => n.pitch === 72), "C up an octave");
  expect(notesOf(p).map((n) => n.pitch).sort()).toEqual([64, 72]);
  await expect(grid).toHaveAttribute("data-note-count", "2");

  // On the E: Velocity ▸ 25 %.
  await menuOn(64, 1);
  await item(page, /^Velocity$/).hover();
  await item(page, /^25%$/).click();
  p = await expectProject(request, (p) => Math.abs(notesOf(p).find((n) => n.pitch === 64)!.velocity - 0.25) < 1e-3, "E at 25 %");
  expect(notesOf(p).find((n) => n.pitch === 72)!.velocity).toBeGreaterThan(0.3);

  // On an empty cell: Select all; then on a note: Delete 2 notes.
  await menuOn(67, 3);
  await item(page, /^Select all$/).click();
  await expect(grid).toHaveAttribute("data-selected-count", "2");
  await menuOn(64, 1);
  await item(page, /^Delete 2 notes$/).click();
  await expectProject(request, (p) => notesOf(p).length === 0, "both deleted");
});

test("device card menu: bypass, a preset from the submenu, move right, remove", async ({ studio: page, request }) => {
  const r = await request.post("/api/commands", { data: { commands: [{ type: "add_track", name: "Fx", kind: "instrument" }] } });
  const track = (await r.json()).outcomes[0].created[0] as number;
  await request.post("/api/commands", {
    data: { commands: [
      { type: "add_effect", track, kind: "fx.delay" },
      { type: "add_effect", track, kind: "fx.drive" },
    ] },
  });
  const [delay, drive] = (await project(request)).tracks[0].bus.effects;
  await page.locator(`[data-testid="track-header"][data-track-id="${track}"]`).click({ position: { x: 30, y: 10 } });
  await page.getByRole("tab", { name: /Device rack/ }).click();
  const cards = page.locator(".rack .rack-card");
  await expect(cards).toHaveCount(2);
  const menuOn = async (i: number) => {
    await cards.nth(i).locator(".rack-card-name").click({ button: "right" });
    await expect(page.getByRole("menu")).toBeVisible();
  };
  const fx = (p: Project) => p.tracks[0].bus.effects;

  await menuOn(0);
  await item(page, /^Bypass$/).click();
  await expectProject(request, (p) => fx(p)[0].bypass, "delay bypassed");
  await menuOn(0);
  await expect(item(page, /^Bypass$/)).toContainText("✓");
  await page.keyboard.press("Escape");

  // Presets ▸ the first one.
  const before = JSON.stringify((await project(request)).tracks[0].bus.effects[0].params);
  await menuOn(0);
  await item(page, /^Presets$/).hover();
  const submenu = page.getByRole("menu").nth(1);
  await expect(submenu).toBeVisible();
  await submenu.getByRole("menuitem").first().click();
  await expectProject(request, (p) => JSON.stringify(fx(p)[0].params) !== before, "a delay preset applied");

  await menuOn(0);
  await item(page, /^Move right$/).click();
  await expectProject(request, (p) => fx(p)[1].id === delay.id && fx(p)[0].id === drive.id, "delay after drive");
  // The rack redraws after the studio answers: wait for the drive to be the first card.
  await expect(cards.nth(0).locator(".rack-card-name")).toHaveText(/drive/i);

  await menuOn(0);
  await item(page, /^Remove effect$/).click();
  const p = await expectProject(request, (p) => fx(p).length === 1, "drive removed");
  expect(fx(p)[0].id).toBe(delay.id);
});

test("a track's delay is set from its menu, and the header says it", async ({ studio: page, request }) => {
  await request.post("/api/commands", { data: { commands: [{ type: "add_track", name: "Keys", kind: "instrument" }] } });
  const header = page.getByTestId("track-header").first();
  const ask = async () => {
    await header.click({ button: "right", position: { x: 40, y: 10 } });
    await page.locator(".cm-item", { hasText: /^Delay…/ }).click();
    return page.getByRole("dialog").getByRole("textbox");
  };
  const field = await ask();
  await expect(field).toHaveValue("0 ms");
  await field.fill("later");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("dialog")).toContainText("Type milliseconds");
  await field.fill("-12.5");
  await page.keyboard.press("Enter");
  await expectProject(request, (p) => p.tracks[0].bus.delay_ms === -12.5, "plays earlier");
  await expect(header).toContainText("−12.5 ms");
  await expect(await ask()).toHaveValue("−12.5 ms");
  await page.keyboard.press("Enter");
  await page.keyboard.press("Control+z");
  await expectProject(request, (p) => !p.tracks[0].bus.delay_ms, "one undo takes it back");
  await expect(header).not.toContainText("ms");
});
