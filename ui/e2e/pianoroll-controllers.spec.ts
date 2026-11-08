// Controller lanes under the piano roll: pick Pitch bend at the velocity lane's header, draw a
// line in it (one set_controller_lane command, one undo step), then add, select and delete
// points with the points tool.

import type { Locator, Page } from "@playwright/test";
import type { ControlPoint, Project } from "../src/api/types";
import { addTrackFromUi, expect, expectProject, lanesAt, shot, test } from "./fixtures";

const KEYS_W = 52;
const bendOf = (p: Project): ControlPoint[] => p.clips[0]?.controllers?.find((l) => l.controller.type === "pitch_bend")?.points ?? [];
const near = (a: number, b: number, eps = 1e-6) => Math.abs(a - b) < eps;

/** Page coordinates in the controller lane for a beat (clip time) and a value. */
async function laneAt(lane: Locator, beat: number, value: number, [lo, hi]: [number, number] = [-1, 1]) {
  const box = (await lane.boundingBox())!;
  const n = async (a: string) => Number(await lane.getAttribute(a));
  const [beatPx, scroll, h, pad] = [await n("data-beat-px"), await n("data-scroll-beat"), await n("data-height"), await n("data-pad")];
  return {
    x: box.x + KEYS_W + (beat - scroll) * beatPx,
    y: box.y + pad + (1 - (value - lo) / (hi - lo)) * (h - 2 * pad),
  };
}

async function dragIn(page: Page, from: { x: number; y: number }, to: { x: number; y: number }) {
  await page.mouse.move(from.x, from.y);
  await page.mouse.down();
  for (let i = 1; i <= 8; i++) await page.mouse.move(from.x + ((to.x - from.x) * i) / 8, from.y + ((to.y - from.y) * i) / 8);
  await page.mouse.up();
}

test("piano roll controller lanes: pitch bend line, one-step undo, point add and delete", async ({ studio: page, request }) => {
  await addTrackFromUi(page, request);
  const { lanes, position } = await lanesAt(page, 0, 0);
  await lanes.dblclick({ position });
  await expectProject(request, (p) => p.clips.length === 1, "a clip");
  await expect(page.getByTestId("pianoroll-grid")).toBeVisible();

  // Velocity only at first; pick Pitch bend at the velocity lane's header.
  await expect(page.getByTestId("controller-lane")).toHaveCount(0);
  await page.getByLabel("Controller lane").selectOption({ label: "Pitch bend" });
  const lane = page.getByTestId("controller-lane");
  await expect(lane).toHaveAttribute("data-controller", "pitch_bend");

  // The line tool: a ramp from full down at beat 0 to full up at beat 2.
  await page.getByRole("radio", { name: "Lane line" }).click();
  await dragIn(page, await laneAt(lane, 0, -1), await laneAt(lane, 2, 1));
  let p = await expectProject(request, (p) => bendOf(p).length === 2, "the line made a pitch bend lane");
  const [a, b] = bendOf(p);
  expect(near(a.beat, 0) && near(a.value, -1)).toBe(true);
  expect(near(b.beat, 2) && near(b.value, 1)).toBe(true);
  // The picker marks the lane that holds data.
  await expect(page.getByLabel("Controller lane").locator("option", { hasText: "● Pitch bend" })).toHaveCount(1);

  // One undo removes the whole line.
  await page.locator(".tp").getByRole("button", { name: "Undo", exact: true }).click();
  await expectProject(request, (p) => bendOf(p).length === 0, "undo removed the lane in one step");

  // The points tool: a click adds a point, a second click another, right-click deletes one.
  await page.getByRole("radio", { name: "Lane points" }).click();
  const p1 = await laneAt(lane, 1, 0.5);
  await page.mouse.click(p1.x, p1.y);
  p = await expectProject(request, (p) => bendOf(p).length === 1, "a point is added");
  expect(near(bendOf(p)[0].beat, 1)).toBe(true);
  expect(near(bendOf(p)[0].value, 0.5, 0.02)).toBe(true);
  const p2 = await laneAt(lane, 3, -0.5);
  await page.mouse.click(p2.x, p2.y);
  await expectProject(request, (p) => bendOf(p).length === 2, "a second point is added");
  await page.mouse.click(p1.x, p1.y, { button: "right" });
  p = await expectProject(request, (p) => bendOf(p).length === 1, "right-click deletes a point");
  expect(near(bendOf(p)[0].beat, 3)).toBe(true);

  // Marquee-select the last point and delete it with the key: the lane is gone.
  const from = await laneAt(lane, 2.5, 1);
  const to = await laneAt(lane, 3.5, -1);
  await dragIn(page, from, to);
  await expect(lane).toHaveAttribute("data-selected-count", "1");
  await page.keyboard.press("Delete");
  await expectProject(request, (p) => (p.clips[0].controllers ?? []).length === 0, "Delete removed the last point and the lane");

  // Closing the lane goes back to velocity only.
  await page.getByRole("button", { name: "Close controller lane" }).click();
  await expect(page.getByTestId("controller-lane")).toHaveCount(0);
});

test("piano roll controller lanes: pencil and curve on the mod wheel", async ({ studio: page, request }, testInfo) => {
  await addTrackFromUi(page, request);
  const { lanes, position } = await lanesAt(page, 0, 0);
  await lanes.dblclick({ position });
  await expectProject(request, (p) => p.clips.length === 1, "a clip");
  await page.getByLabel("Controller lane").selectOption({ label: "Mod wheel (CC1)" });
  const lane = page.getByTestId("controller-lane");
  const modOf = (p: Project) => p.clips[0]?.controllers?.find((l) => l.controller.type === "cc" && l.controller.number === 1)?.points ?? [];

  // Freehand: a rise drawn with the pencil lands on the 1/16 grid, thinned to its corners.
  await page.getByRole("radio", { name: "Lane pencil" }).click();
  await dragIn(page, await laneAt(lane, 0, 0, [0, 1]), await laneAt(lane, 1, 1, [0, 1]));
  let p = await expectProject(request, (p) => modOf(p).length >= 2, "the pencil drew a curve");
  for (const pt of modOf(p)) expect(near((pt.beat * 4) % 1, 0) || near((pt.beat * 4) % 1, 1)).toBe(true);

  // A curve from beat 2 to 4 replaces nothing outside it and has more than two points.
  await page.getByRole("radio", { name: "Lane curve" }).click();
  await dragIn(page, await laneAt(lane, 2, 0, [0, 1]), await laneAt(lane, 4, 1, [0, 1]));
  p = await expectProject(request, (p) => modOf(p).filter((x) => x.beat >= 2).length > 2, "the curve added its points");
  const pts = modOf(p).filter((x) => x.beat >= 2);
  expect(near(pts[pts.length - 1].beat, 4)).toBe(true);
  // Exponential: slow at first, under the straight line half way.
  const mid = pts.find((x) => x.beat >= 3)!;
  expect(mid.value).toBeLessThan(0.5);
  await shot(page, testInfo, "mod wheel lane");
});
