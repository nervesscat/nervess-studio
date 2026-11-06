// The rest of the transport bar: time signature (typed numerator, picked denominator) and the
// position display following it, tap tempo, the master volume knob, and record arm.

import { expect, expectProject, test } from "./fixtures";

test("transport: 7/8 from the bar, positions in 7/8, tap tempo, master knob, record arm", async ({ studio: page, request }) => {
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

  // Record arm: the button and Ctrl+R light it and switch it off.
  const rec = tp.getByTitle(/^Record arm/);
  await rec.click();
  await expect(rec).toHaveClass(/\bon\b|is-rec|armed/);
  await page.locator("body").click({ position: { x: 800, y: 300 } });
  await page.keyboard.press("Control+r");
  await expect(rec).not.toHaveClass(/\bon\b|is-rec|armed/);
});
