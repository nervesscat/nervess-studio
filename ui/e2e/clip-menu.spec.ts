// The clip's context menu (Shift+right-click) and F2: open in the piano roll, duplicate,
// split at the playhead (greyed when the playhead is outside), copy and paste at the
// playhead, cut, delete a multi-selection, and rename with F2.

import { addTrackFromUi, expect, expectProject, lanesAt, test } from "./fixtures";

test("clip menu: open, duplicate, split, copy/paste, cut, delete several, F2 rename", async ({ studio: page, request }) => {
  await addTrackFromUi(page, request);
  const { lanes, position } = await lanesAt(page, 0, 0);
  await lanes.dblclick({ position });
  let p = await expectProject(request, (p) => p.clips.length === 1, "a clip");
  const clip = p.clips[0];
  const menu = page.getByRole("menu");
  const openMenu = async (beat: number) => {
    const at = await lanesAt(page, beat, 0);
    await at.lanes.click({ position: at.position, button: "right", modifiers: ["Shift"] });
    await expect(menu).toBeVisible();
  };
  // By the label alone (the item's name also holds its key hint).
  const item = (label: RegExp) => menu.getByRole("menuitem").filter({ has: page.locator(".cm-label", { hasText: label }) });

  // Open in piano roll.
  await page.getByRole("tab", { name: /Mixer/ }).click();
  await openMenu(1);
  await item(/Open in piano roll/).click();
  await expect(page.getByTestId("pianoroll-grid")).toBeVisible();

  // Split is greyed with the playhead at 0 (the clip's start); Escape closes.
  await openMenu(1);
  await expect(item(/Split at playhead/)).toHaveAttribute("aria-disabled", "true");
  await page.keyboard.press("Escape");

  // Duplicate: a copy right after it.
  await openMenu(1);
  await item(/^Duplicate$/).click();
  p = await expectProject(request, (p) => p.clips.length === 2, "duplicated");
  expect(p.clips.find((c) => c.id !== clip.id)).toMatchObject({ start: 4, length: 4 });

  // Copy from the menu; playhead to bar 4 (beat 12); Ctrl+V pastes there.
  await openMenu(1);
  await item(/^Copy$/).click();
  await page.locator(".tp").getByTitle(/^Position/).click();
  await page.locator(".tp-lcd input").fill("4:1:000");
  await page.locator(".tp-lcd input").press("Enter");
  await expect(page.locator(".tp-lcd-main")).toHaveText("4:1:000");
  await page.locator(".panel.pl").focus();
  await page.keyboard.press("Control+v");
  p = await expectProject(request, (p) => p.clips.length === 3 && p.clips.some((c) => c.start === 12), "pasted at bar 4");

  // Split the pasted one at beat 14: the playhead inside it enables the entry.
  await page.locator(".tp").getByTitle(/^Position/).click();
  await page.locator(".tp-lcd input").fill("4:3:000");
  await page.locator(".tp-lcd input").press("Enter");
  await openMenu(13);
  await expect(item(/Split at playhead/)).not.toHaveAttribute("aria-disabled", "true");
  await item(/Split at playhead/).click();
  p = await expectProject(request, (p) => p.clips.length === 4, "split");
  expect(
    p.clips
      .filter((c) => c.start >= 12)
      .map((c) => [c.start, c.length])
      .sort((a, b) => a[0] - b[0]),
  ).toEqual([
    [12, 2],
    [14, 2],
  ]);

  // Cut the clip at beat 4.
  await openMenu(5);
  await item(/^Cut$/).click();
  p = await expectProject(request, (p) => p.clips.length === 3 && !p.clips.some((c) => c.start === 4), "cut");

  // Select the two halves (click, Shift+click); the menu deletes both.
  {
    const a = await lanesAt(page, 12.5, 0);
    const b = await lanesAt(page, 14.5, 0);
    await a.lanes.click({ position: a.position });
    await b.lanes.click({ position: b.position, modifiers: ["Shift"] });
  }
  await openMenu(13);
  await expect(item(/Delete 2 clips/)).toBeVisible();
  await item(/Delete 2 clips/).click();
  p = await expectProject(request, (p) => p.clips.length === 1 && p.clips[0].id === clip.id, "two deleted");

  // F2 renames the selected clip through a prompt.
  {
    const a = await lanesAt(page, 1, 0);
    await a.lanes.click({ position: a.position });
  }
  page.once("dialog", (d) => void d.accept("Intro"));
  await page.keyboard.press("F2");
  await expectProject(request, (p) => p.clips[0].name === "Intro", "renamed with F2");
});
