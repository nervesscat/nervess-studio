import { addTrackFromUi, expect, expectProject, shot, test } from "./fixtures";

const header = (id: number) => `[data-testid="track-header"][data-track-id="${id}"]`;

test("groups a track with Ctrl+G, drags another in, folds and ungroups", async ({ studio: page, request }, testInfo) => {
  const a = await addTrackFromUi(page, request);
  const b = await addTrackFromUi(page, request);

  await page.locator(`${header(a.id)} .pl-track-name`).click();
  await page.keyboard.press("Control+g");
  let p = await expectProject(request, (p) => p.tracks.some((t) => t.kind === "group"), "a group track");
  const group = p.tracks.find((t) => t.kind === "group")!;
  expect(p.tracks.find((t) => t.id === a.id)?.group).toBe(group.id);
  await expect(page.locator(header(group.id))).toContainText("Group · 1 track");

  // Drag the second track's header up onto the first: it joins the group.
  // Grab by the name (the header's buttons and knobs never start a drag; where they sit
  // depends on the fonts).
  const from = (await page.locator(`${header(b.id)} .pl-track-name`).boundingBox())!;
  const to = (await page.locator(header(a.id)).boundingBox())!;
  const x = from.x + from.width / 2;
  await page.mouse.move(x, from.y + from.height / 2);
  await page.mouse.down();
  await page.mouse.move(x, from.y + from.height / 2 - 10, { steps: 3 });
  await page.mouse.move(x, to.y + to.height / 2, { steps: 8 });
  await page.mouse.up();
  p = await expectProject(request, (p) => p.tracks.find((t) => t.id === b.id)?.group === group.id, "dragged into the group");

  // A muted group dims its tracks; folding hides them.
  await page.locator(`${header(group.id)} button[title^="Mute"]`).click();
  await expect(page.locator(".pl-track.is-implicit-mute")).toHaveCount(2);
  await page.locator(`${header(group.id)} button[title^="Mute"]`).click();
  await shot(page, testInfo, "group-open");
  await page.locator(`${header(group.id)} .pl-fold`).click();
  await expect(page.locator('[data-testid="track-header"]')).toHaveCount(1);
  await page.locator(`${header(group.id)} .pl-fold`).click();
  await expect(page.locator('[data-testid="track-header"]')).toHaveCount(3);

  // Ungroup: the tracks stay, the group goes, in one undo step.
  await page.locator(`${header(group.id)} .pl-track-name`).click();
  await page.keyboard.press("Control+Shift+g");
  p = await expectProject(request, (p) => p.tracks.length === 2 && p.tracks.every((t) => t.group == null), "ungrouped");
  expect(p.tracks.map((t) => t.kind)).toEqual(["instrument", "instrument"]);
});
