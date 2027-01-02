import { answerNext, expect, expectProject, shot, test } from "./fixtures";

// The tempo lane under the arranger lane: tempo and time signature changes as flags.
test("adds, moves, edits and removes tempo and meter changes", async ({ studio: page, request }, testInfo) => {
  const lane = page.getByTestId("tempo-lane");
  const lanes = page.getByTestId("playlist-lanes");
  const px = Number(await lanes.getAttribute("data-px-per-beat"));
  const box = (await lane.boundingBox())!;
  const at = (beat: number) => ({ x: box.x + beat * px + 2, y: box.y + box.height / 2 });

  // Double-click near bar 3 (beat 8 in 4/4): a 7/8 change on the bar line.
  void answerNext(page, "7/8");
  await page.mouse.dblclick(at(8.6).x, at(8.6).y);
  await expectProject(request, (p) => p.meter_changes?.length === 1 && p.meter_changes[0].beat === 8 && p.meter_changes[0].numerator === 7);

  // The lane snaps through the meter the UI has: wait until the change has reached it.
  await expect(lane.locator('[data-flag="7/8"]')).toBeVisible();
  // Bars are 3.5 beats from there: near beat 11.5 is the start of bar 4. A tempo change there.
  void answerNext(page, "140");
  await page.mouse.dblclick(at(11.8).x, at(11.8).y);
  await expectProject(request, (p) => p.tempo_changes?.length === 1 && p.tempo_changes[0].beat === 11.5 && p.tempo_changes[0].bpm === 140);

  await expect(lane.locator('[data-flag="♩140"]')).toBeVisible();
  // Drag the 7/8 flag to bar 2: it lands on the bar line (beat 4).
  const meter = lane.locator('[data-flag="7/8"]');
  const m = (await meter.boundingBox())!;
  await page.mouse.move(m.x + 3, m.y + m.height / 2);
  await page.mouse.down();
  await page.mouse.move(at(6).x, m.y + m.height / 2, { steps: 4 });
  await page.mouse.move(at(4.4).x, m.y + m.height / 2, { steps: 4 });
  await page.mouse.up();
  await expectProject(request, (p) => p.meter_changes?.length === 1 && p.meter_changes[0].beat === 4);

  // Double-click the start flag: a new starting tempo.
  void answerNext(page, "96");
  await lane.locator('[data-flag="120 · 4/4"]').dblclick();
  await expectProject(request, (p) => p.tempo_bpm === 96);

  // Right-click the tempo change: gone.
  await lane.locator('[data-flag="♩140"]').click({ button: "right" });
  await expectProject(request, (p) => (p.tempo_changes ?? []).length === 0);
  await expect(lane.locator('[data-flag="7/8"]')).toBeVisible();
  await shot(page, testInfo, "tempo-lane");
});

test("a tempo that cannot be read stays to be corrected", async ({ studio: page, request }) => {
  await page.getByTestId("tempo-lane").dblclick({ position: { x: 300, y: 8 } });
  const ask = page.getByTestId("ask");
  await ask.getByRole("textbox").fill("fast");
  await page.keyboard.press("Enter");
  await expect(ask.getByRole("alert")).toContainText("20 to 999");
  await expect(ask.getByRole("textbox")).toHaveValue("fast");
  await ask.getByRole("textbox").fill("96");
  await page.keyboard.press("Enter");
  await expect(ask).toHaveCount(0);
  await expectProject(request, (p) => p.tempo_changes?.some((t) => t.bpm === 96), "96 BPM from that bar");
});
