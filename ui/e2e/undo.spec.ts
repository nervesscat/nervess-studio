import { addTrackFromUi, expect, expectProject, shot, test } from "./fixtures";

test("undo and redo from the buttons and the keyboard", async ({ studio: page, request }, testInfo) => {
  const undo = page.locator(".tp").getByRole("button", { name: "Undo", exact: true });
  const redo = page.locator(".tp").getByRole("button", { name: "Redo", exact: true });
  await expect(undo).toBeDisabled();
  await expect(redo).toBeDisabled();

  await addTrackFromUi(page, request);
  await addTrackFromUi(page, request);
  await expect(undo).toBeEnabled();

  await undo.click();
  let p = await expectProject(request, (p) => p.tracks.length === 1, "undo removes track 2");
  expect(p.can_redo).toBe(true);
  await expect(redo).toBeEnabled();
  await expect(page.locator('[data-testid="track-header"]')).toHaveCount(1);

  await redo.click();
  p = await expectProject(request, (p) => p.tracks.length === 2, "redo brings it back");
  expect(p.tracks.map((t) => t.name)).toEqual(["Track 1", "Track 2"]);
  await expect(redo).toBeDisabled();

  // Keyboard, with focus on the playlist (not in a text field).
  await page.locator(".panel.pl").focus();
  await page.keyboard.press("Control+z");
  await expectProject(request, (p) => p.tracks.length === 1, "Ctrl+Z");
  await page.keyboard.press("Control+z");
  p = await expectProject(request, (p) => p.tracks.length === 0, "Ctrl+Z again");
  expect(p.can_undo).toBe(false);
  await expect(undo).toBeDisabled();
  await page.keyboard.press("Control+Shift+z");
  await expectProject(request, (p) => p.tracks.length === 1, "Ctrl+Shift+Z");
  await page.keyboard.press("Control+y");
  await expectProject(request, (p) => p.tracks.length === 2, "Ctrl+Y");
  await expect(page.locator('[data-testid="track-header"]')).toHaveCount(2);
  await shot(page, testInfo, "after-redo");
});

test("undo reverts a mixer change in one step", async ({ studio: page, request }) => {
  const track = await addTrackFromUi(page, request);
  const header = page.locator(`[data-testid="track-header"][data-track-id="${track.id}"]`);
  await header.getByRole("button", { name: "M", exact: true }).click();
  await expectProject(request, (p) => p.tracks[0].mute);
  await page.locator(".tp").getByRole("button", { name: "Undo", exact: true }).click();
  const p = await expectProject(request, (p) => !p.tracks[0].mute, "mute undone");
  expect(p.tracks).toHaveLength(1);
});
