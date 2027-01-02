import { expect, expectProject, project, shot, test } from "./fixtures";

test("draws an automation lane: add, move, bend and delete points", async ({ studio: page, request }, testInfo) => {
  const exec = async (commands: object[]) => (await (await request.post("/api/commands", { data: { commands } })).json()).outcomes;
  const track = (await exec([{ type: "add_track", name: "Lead", kind: "instrument", color: null, index: null }]))[0].created[0];

  // Open the track's automation and add a volume lane.
  await page.getByRole("button", { name: "Automation of Lead" }).click();
  await page.getByTestId("automation-add").locator("select").selectOption({ label: "Volume" });
  let p = await expectProject(request, (p) => p.automation?.length === 1, "a lane");
  const lane = p.automation![0];
  expect(lane.target).toEqual({ type: "track_volume", track });
  await expect(page.getByTestId("automation-header")).toContainText("Volume");

  // The lane is the row under the track: click three points into it.
  const lanes = page.getByTestId("playlist-lanes");
  const px = Number(await lanes.getAttribute("data-px-per-beat"));
  const th = Number(await lanes.getAttribute("data-track-h"));
  const box = (await lanes.boundingBox())!;
  const at = (beat: number, frac: number) => ({ x: box.x + beat * px + 1, y: box.y + th + 4 + frac * (th - 9) });
  for (const [beat, frac] of [[0, 0.1], [4, 0.8], [8, 0.3]] as const) await page.mouse.click(at(beat, frac).x, at(beat, frac).y);
  p = await expectProject(request, (p) => p.automation![0].points.length === 3, "three points");
  const pts = p.automation![0].points;
  expect(pts.map((q) => q.beat)).toEqual([0, 4, 8]);
  expect(pts[0].value).toBeGreaterThan(pts[1].value);

  // The UI has them too (they arrive over the socket) before we grab one.
  const header = page.getByTestId("automation-header");
  await expect(header).toContainText("3 points");
  // Drag the middle point up; Ctrl-drag the first segment to bend it.
  await page.mouse.move(at(4, 0.8).x, at(4, 0.8).y);
  await page.mouse.down();
  await page.mouse.move(at(4, 0.4).x, at(4, 0.4).y, { steps: 5 });
  await page.mouse.up();
  p = await expectProject(request, (p) => p.automation![0].points[1].value > pts[1].value, "the point moved up");
  await page.keyboard.down("Control");
  await page.mouse.move(at(2, 0.5).x, at(2, 0.5).y);
  await page.mouse.down();
  await page.mouse.move(at(2, 0.5).x, at(2, 0.5).y + 30, { steps: 5 });
  await page.mouse.up();
  await page.keyboard.up("Control");
  await expectProject(request, (p) => (p.automation![0].points[0].curve ?? 0) !== 0, "the segment bends");
  // A Ctrl-click makes it straight again; an Alt-click adds a point off the grid, also between two.
  const click = async (key: string, beat: number) => {
    await page.keyboard.down(key);
    await page.mouse.click(at(beat, 0.5).x, at(beat, 0.5).y);
    await page.keyboard.up(key);
  };
  await click("Control", 2);
  await expectProject(request, (p) => (p.automation![0].points[0].curve ?? 0) === 0, "straight again");
  await click("Alt", 2.13);
  p = await expectProject(request, (p) => p.automation![0].points.length === 4, "a free point");
  expect(p.automation![0].points[1].beat % 0.25).not.toBe(0);
  await page.keyboard.press("Control+z");
  await expectProject(request, (p) => p.automation![0].points.length === 3, "undone");
  await shot(page, testInfo, "automation-lane");

  // Right-click deletes a point; the lane's ✕ removes the lane.
  await page.mouse.click(at(8, 0.3).x, at(8, 0.3).y, { button: "right" });
  await expectProject(request, (p) => p.automation![0].points.length === 2, "a point deleted");
  await page.getByRole("button", { name: "Remove Volume automation" }).click();
  await expectProject(request, (p) => !p.automation?.length, "the lane is gone");
});

test("an automation point takes a typed value: double-click it, or Enter", async ({ studio: page, request }) => {
  const made = await request.post("/api/commands", { data: { commands: [{ type: "add_track", name: "Keys", kind: "instrument" }] } });
  const track = (await made.json()).outcomes[0].created[0] as number;
  await request.post("/api/commands", {
    data: { commands: [{ type: "add_automation_lane", target: { type: "track_volume", track }, points: [{ beat: 4, value: -12 }, { beat: 8, value: 0 }] }] },
  });
  await page.locator(`[data-testid="track-header"][data-track-id="${track}"]`).click({ position: { x: 30, y: 10 } });
  const point = page.getByTestId("automation-editor").getByRole("slider").first();
  const ask = page.getByTestId("ask");
  await point.dblclick();
  await ask.getByRole("textbox").fill("-6");
  await page.keyboard.press("Enter");
  await expectProject(request, (p) => p.automation![0].points[0].value === -6 && p.automation![0].points.length === 2, "-6 dB at the first point");
  await point.focus();
  await page.keyboard.press("Enter");
  await ask.getByRole("textbox").fill("soft");
  await page.keyboard.press("Enter");
  await expect(ask.getByRole("alert")).toContainText("Type a value like -6.0 dB");
  await page.keyboard.press("Escape");
  await expect(ask).toHaveCount(0);
});

test("a new point follows the pointer until it is let go, and Escape takes it back", async ({ studio: page, request }) => {
  const send = (...commands: object[]) => request.post("/api/commands", { data: { commands } }).then((r) => r.json());
  const track = (await send({ type: "add_track", name: "Lead", kind: "instrument" })).outcomes[0].created[0] as number;
  await send({ type: "add_automation_lane", target: { type: "track_pan", track } });
  await page.locator(`[data-testid="track-header"][data-track-id="${track}"]`).click();
  const strip = page.getByTestId("automation-editor").first();
  const box = (await strip.boundingBox())!;
  const points = async () => (await project(request)).automation![0].points;

  await page.mouse.move(box.x + 120, box.y + box.height / 2);
  await page.mouse.down();
  await page.mouse.move(box.x + 160, box.y + 8, { steps: 4 });
  await page.keyboard.press("Escape");
  await page.mouse.up();
  expect(await points()).toHaveLength(0);

  await page.mouse.move(box.x + 120, box.y + box.height / 2);
  await page.mouse.down();
  await page.mouse.move(box.x + 160, box.y + 1, { steps: 4 });
  await page.mouse.up();
  await expectProject(request, (p) => p.automation![0].points.length === 1 && Math.abs(p.automation![0].points[0].value) > 0.9, "one point, where it was let go");
});
