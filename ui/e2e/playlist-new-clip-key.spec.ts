import { addTrackFromUi, expect, expectProject, lanesAt, project, test } from "./fixtures";

// Keyboard only: there was no way to make a clip without the mouse (double-click a lane), and the
// palette's best match for "new clip" added an instrument track instead.
test("N makes a one-bar clip at the playhead on the selected track; undo takes it back", async ({ studio: page, request }) => {
  await addTrackFromUi(page, request);
  const second = await addTrackFromUi(page, request);
  await page.locator(`[data-testid="track-header"][data-track-id="${second.id}"]`).click({ position: { x: 30, y: 10 } });

  // The playhead to bar 3 (beat 8) from the ruler.
  const lanes = page.getByTestId("playlist-lanes");
  const box = (await lanes.boundingBox())!;
  const px = Number(await lanes.getAttribute("data-px-per-beat"));
  const ruler = (await page.locator("canvas.pl-ruler").boundingBox())!;
  await page.mouse.click(box.x + 9 * px, ruler.y + 20);
  await expect.poll(async () => (await (await request.get("/api/transport")).json()).position_beats).toBe(9);

  await page.keyboard.press("N");
  const p = await expectProject(request, (p) => p.clips.length === 1, "a clip is made");
  expect(p.clips[0]).toMatchObject({ track: second.id, start: 8, length: 4 });
  await page.keyboard.press("Control+Z");
  await expectProject(request, (p) => p.clips.length === 0, "undo removes it");

  // The palette finds it by name.
  await page.keyboard.press("Control+K");
  await page.keyboard.type("new clip");
  await expect(page.locator(".palette-item.is-cursor")).toContainText("New clip at the playhead");
  await page.keyboard.press("Enter");
  await expectProject(request, (p) => p.clips.length === 1 && p.tracks.length === 2, "the palette makes the clip, not a track");
  expect((await project(request)).clips[0].track).toBe(second.id);
});

test("copies made with Ctrl+D past the edge are scrolled to", async ({ studio: page, request }) => {
  await addTrackFromUi(page, request);
  const { lanes, position } = await lanesAt(page, 0, 0);
  await lanes.dblclick({ position });
  await expectProject(request, (p) => p.clips.length === 1, "a clip");
  await page.locator(".panel.pl").focus();
  // The box on the overview is what the lanes show.
  const view = page.locator(".pl-overview-box").first();
  const left = async () => (await view.boundingBox())!.x;
  const before = await left();
  for (let i = 1; i <= 24; i++) {
    await page.keyboard.press("Control+d");
    await expectProject(request, (p) => p.clips.length === i + 1, `${i} copies`);
  }
  await expect.poll(left).toBeGreaterThan(before + 5);
});

test("a clip made at a playhead that is out of sight is scrolled to", async ({ studio: page, request }) => {
  await addTrackFromUi(page, request);
  const lanes = page.getByTestId("playlist-lanes");
  const box = (await lanes.boundingBox())!;
  const view = page.locator(".pl-overview-box").first();
  const left = async () => (await view.boundingBox())!.x;
  const start = await left();
  await page.mouse.move(box.x + 200, box.y + 20);
  await page.keyboard.down("Shift");
  await page.mouse.wheel(0, 3000);
  await page.keyboard.up("Shift");
  await expect.poll(left).toBeGreaterThan(start + 5);
  await page.keyboard.press("N");
  await expectProject(request, (p) => p.clips.length === 1, "a clip at bar 1");
  await expect.poll(left).toBeLessThan(start + 1);
});
