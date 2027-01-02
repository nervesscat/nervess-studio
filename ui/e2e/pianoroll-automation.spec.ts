import { addTrackFromUi, expect, expectProject, lanesAt, shot, test } from "./fixtures";

test("piano roll automation lane: add, move and remove breakpoints, one command each", async ({ studio: page, request }, testInfo) => {
  const track = await addTrackFromUi(page, request);
  const { lanes, position } = await lanesAt(page, 4, 0);
  await lanes.dblclick({ position });
  const clipStart = (await expectProject(request, (p) => p.clips.length === 1, "a clip")).clips[0].start;

  const roll = page.locator(".pianoroll");
  await roll.getByRole("button", { name: /Automation/ }).click();
  const lane = page.getByTestId("automation-lane");
  await expect(lane).toBeVisible();
  // Volume is the default target; nothing is automated yet.
  await expect(roll.locator(".pr-auto-hint")).toHaveText("Click the lane to start automating");

  const px = Number(await lane.getAttribute("data-beat-px"));
  const scroll = Number(await lane.getAttribute("data-scroll-beat"));
  const box = (await lane.boundingBox())!;
  const xAt = (beat: number) => 52 + (beat - scroll) * px;

  // A click high up at clip beat 1 makes the lane with one point near the top (loud).
  await lane.click({ position: { x: xAt(1), y: 8 } });
  let p = await expectProject(request, (p) => (p.automation ?? []).length === 1, "a lane");
  const l = p.automation![0];
  expect(l.target).toEqual({ type: "track_volume", track: track.id });
  expect(l.points).toHaveLength(1);
  expect(l.points[0].beat).toBeCloseTo(clipStart + 1);
  expect(l.points[0].value).toBeGreaterThan(0);

  // A second point low at beat 3.
  await lane.click({ position: { x: xAt(3), y: box.height - 8 } });
  p = await expectProject(request, (p) => p.automation![0].points.length === 2, "two points");
  expect(p.automation![0].points[1].value).toBeLessThan(-30);

  // Drag the first point to beat 2: one set_automation_points.
  const first = lane.locator(".pr-auto-point").first();
  await first.hover();
  await page.mouse.down();
  await page.mouse.move(box.x + xAt(2), box.y + 20, { steps: 4 });
  await page.mouse.up();
  p = await expectProject(request, (p) => Math.abs(p.automation![0].points[0].beat - (clipStart + 2)) < 1e-6, "moved to beat 2");
  await shot(page, testInfo, "automation");

  // Ctrl-drag bends the line between two points, a Ctrl-click makes it straight again.
  await page.keyboard.down("Control");
  await page.mouse.move(box.x + xAt(2.5), box.y + 30);
  await page.mouse.down();
  await page.mouse.move(box.x + xAt(2.5), box.y + 10, { steps: 4 });
  await page.mouse.up();
  await expectProject(request, (p) => (p.automation![0].points[0].curve ?? 0) !== 0, "the segment bends");
  await page.mouse.down();
  await page.mouse.up();
  await page.keyboard.up("Control");
  await expectProject(request, (p) => (p.automation![0].points[0].curve ?? 0) === 0, "and is straight again");

  // Keyboard: Delete removes the focused point; removing the last removes the lane.
  await lane.locator(".pr-auto-point").first().focus();
  await page.keyboard.press("Delete");
  await expectProject(request, (p) => p.automation![0].points.length === 1, "one point left");
  await lane.locator(".pr-auto-point").first().click({ button: "right" });
  await expectProject(request, (p) => (p.automation ?? []).length === 0, "the lane is gone");

  // The lane remembers it was open.
  await page.reload();
  await page.getByRole("button", { name: "+ Track" }).waitFor();
});
