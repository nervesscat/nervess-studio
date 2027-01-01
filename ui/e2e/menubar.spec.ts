// The menu bar: Alt+letter opens a menu, the arrows move along the bar, Escape closes it, and
// an item runs the shortcut it names (with the key in effect shown beside it).

import { expect, expectProject, lanesAt, test } from "./fixtures";

test("menu bar: Alt+letter, arrows along the bar, and items that run their shortcut", async ({ studio: page }) => {
  const bar = page.getByRole("menubar", { name: "Main menu" });
  const open = (name: string) => bar.getByRole("menuitem", { name });

  // Alt+V opens View; ArrowRight moves to Insert, ArrowLeft back; Escape closes.
  await page.locator(".panel.pl").focus();
  await page.keyboard.press("Alt+V");
  await expect(open("View")).toHaveAttribute("aria-expanded", "true");
  await expect(page.locator(".cm-item", { hasText: "Mixer" })).toContainText("F9");
  await page.keyboard.press("ArrowRight");
  await expect(open("Insert")).toHaveAttribute("aria-expanded", "true");
  await expect(page.locator(".cm-label", { hasText: /^Instrument track$/ })).toBeVisible();
  await page.keyboard.press("ArrowLeft");
  await expect(open("View")).toHaveAttribute("aria-expanded", "true");
  await page.keyboard.press("Escape");
  await expect(page.locator(".cm-panel")).toHaveCount(0);

  // View → Mixer shows the mixer tab, as F9 does.
  await open("View").click();
  await page.locator(".cm-label", { hasText: /^Mixer$/ }).click();
  await expect(page.locator(".tab.active")).toHaveText(/Mixer/);

  // Hovering another title while one is open switches menus.
  await open("Edit").click();
  await open("Transport").hover();
  await expect(open("Transport")).toHaveAttribute("aria-expanded", "true");
  await expect(page.locator(".cm-label", { hasText: /^Play$/ })).toBeVisible();
  await page.keyboard.press("Escape");
});

test("Edit > Delete takes the selected notes while the piano roll is in use, not their clip", async ({ studio: page, request }) => {
  const made = await request.post("/api/commands", { data: { commands: [{ type: "add_track", name: "Keys", kind: "instrument" }] } });
  const track = (await made.json()).outcomes[0].created[0] as number;
  const c = await request.post("/api/commands", { data: { commands: [{ type: "add_midi_clip", track, start: 0, length: 4, name: "Riff" }] } });
  const clip = (await c.json()).outcomes[0].created[0] as number;
  await request.post("/api/commands", { data: { commands: [{ type: "add_notes", clip, notes: [60, 64, 67].map((pitch) => ({ pitch, start: 0, length: 1, velocity: 0.8 })) }] } });
  const edit = async (label: RegExp) => {
    await page.getByRole("menuitem", { name: "Edit", exact: true }).click();
    return page.getByRole("menu").getByRole("menuitem").filter({ has: page.locator(".cm-label", { hasText: label }) });
  };

  // Nothing selected: nothing to delete.
  await expect(await edit(/^Delete$/)).toHaveAttribute("aria-disabled", "true");
  await page.keyboard.press("Escape");

  const { lanes, position } = await lanesAt(page, 1, 0);
  await lanes.dblclick({ position });
  await expect(page.locator(".pr-toolbar").first()).toBeVisible();
  await page.keyboard.press("Control+a");
  await (await edit(/^Delete$/)).click();
  const p = await expectProject(request, (p) => p.clips.length === 1 && p.clips[0].content.type === "midi" && p.clips[0].content.notes.length === 0, "the notes went, the clip stayed");
  expect(p.clips[0].id).toBe(clip);
});
