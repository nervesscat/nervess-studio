// The rest of the transport bar: time signature (typed numerator, picked denominator) and the
// position display following it, tap tempo, the master volume knob, and the record button.

import { expect, expectProject, project, test } from "./fixtures";

test("transport: 7/8 from the bar, positions in 7/8, tap tempo, master knob, record button", async ({ studio: page, request }) => {
  const tp = page.locator(".tp");
  const sig = tp.getByTitle("Time signature");

  // Numerator: double-click and type 7. Denominator: pick 8.
  await sig.locator(".w-number").dblclick();
  await sig.locator("input.w-number").fill("7");
  await sig.locator("input.w-number").press("Enter");
  await expectProject(request, (p) => p.time_signature[0] === 7, "7 beats a bar");
  await sig.locator("select").selectOption("8");
  await expectProject(request, (p) => p.time_signature[0] === 7 && p.time_signature[1] === 8, "7/8");

  // Bar 2 of 7/8 starts 3.5 quarter-note beats in.
  await tp.getByTitle(/^Position/).click();
  await tp.locator(".tp-lcd input").fill("2:1:000");
  await tp.locator(".tp-lcd input").press("Enter");
  await expect
    .poll(async () => ((await (await request.get("/api/transport")).json()) as { position_beats: number }).position_beats)
    .toBeCloseTo(3.5, 6);
  await expect(tp.locator(".tp-lcd-main")).toHaveText("2:1:000");

  // Tap tempo: four taps 400 ms apart (plus the clicks' own time): the button shows the
  // tempo it heard, and the studio gets that once the taps settle.
  const tap = tp.getByTitle("Tap tempo (T)");
  for (let i = 0; i < 4; i++) {
    await tap.click();
    if (i < 3) await page.waitForTimeout(400);
  }
  const shown = Number(await tap.textContent());
  expect(shown).toBeGreaterThan(110);
  expect(shown).toBeLessThan(160);
  await expectProject(request, (p) => Math.abs(p.tempo_bpm - shown) <= 0.5, "the tapped tempo");

  // The master knob: a downward drag lowers the master; double-click back to 0 dB.
  const master = tp.locator(".tp-master").getByRole("slider");
  const box = (await master.boundingBox())!;
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  await page.mouse.down();
  for (let i = 1; i <= 6; i++) await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2 + i * 8);
  await page.mouse.up();
  await expectProject(request, (p) => p.master.volume_db < -1, "master lowered");
  await master.dblclick();
  await expectProject(request, (p) => p.master.volume_db === 0, "master back to 0 dB");

  // Record: tracks are armed on their headers; the button says what it would record on.
  const rec = tp.getByTestId("record");
  await expect(rec).toHaveAttribute("title", /arm a track first/);
  const r = await request.post("/api/commands", { data: { commands: [{ type: "add_track", name: "Keys", kind: "instrument" }] } });
  const track = (await r.json()).outcomes[0].created[0] as number;
  await page.locator(`[data-testid="track-header"][data-track-id="${track}"]`).getByTitle("Record arm").click();
  await expectProject(request, (p) => p.tracks.some((t) => t.id === track && t.armed), "the track is armed");
  await expect(rec).toHaveAttribute("title", /^Record on 1 armed track/);
});

test("a run of wheel steps on the tempo is one edit, and one undo takes it back", async ({ studio: page, request }) => {
  const before = (await project(request)).tempo_bpm;
  const steps = async () => ((await (await request.get("/api/history")).json()) as { position: number }).position;
  const at = await steps();
  const box = (await page.locator(".tp .w-number").first().boundingBox())!;
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  for (let i = 0; i < 5; i++) await page.mouse.wheel(0, -100);
  await expectProject(request, (p) => p.tempo_bpm > before, "the tempo went up");
  expect(await steps()).toBe(at + 1);
  await page.keyboard.press("Control+z");
  await expectProject(request, (p) => p.tempo_bpm === before, "back where it was");
});

test("a number typed on the clicked tempo is taken, and an unchanged one is no edit", async ({ studio: page, request }) => {
  const steps = async () => ((await (await request.get("/api/history")).json()) as { position: number }).position;
  const tempo = page.locator(".tp .w-number").first();
  await tempo.click();
  await page.keyboard.type("92.5");
  await page.keyboard.press("Enter");
  await expectProject(request, (p) => p.tempo_bpm === 92.5, "the typed tempo");
  const at = await steps();
  await page.keyboard.press("Enter");
  await page.keyboard.press("Enter");
  await expect(tempo).toBeFocused();
  await tempo.dblclick();
  await page.locator(".tp-pos, .tp").first().click({ position: { x: 2, y: 2 } });
  expect(await steps()).toBe(at);
  await page.keyboard.press("Control+z");
  await expectProject(request, (p) => p.tempo_bpm !== 92.5, "one undo takes the tempo back");
});
