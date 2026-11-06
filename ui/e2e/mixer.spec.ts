import { addTrackFromUi, expect, expectProject, shot, test } from "./fixtures";

test("mixer volume, pan and mute reach the studio", async ({ studio: page, request }, testInfo) => {
  const track = await addTrackFromUi(page, request);
  await page.getByRole("tab", { name: /Mixer/ }).click();
  const strip = page.locator(`[data-testid="mixer-strip"][data-track-id="${track.id}"]`);
  await expect(strip).toBeVisible();

  // Volume: type a value into the fader's readout.
  await strip.locator(".w-fader-readout").dblclick();
  await strip.locator(".w-fader-readout.is-editing").fill("-6");
  await strip.locator(".w-fader-readout.is-editing").press("Enter");
  await expectProject(request, (p) => Math.abs(p.tracks[0].bus.volume_db + 6) < 1e-6, "volume -6 dB");
  await expect(strip.getByRole("slider", { name: track.name, exact: true })).toHaveAttribute("aria-valuetext", /-6/);

  // Volume: arrow keys on the focused fader nudge it down, one command once they settle.
  const fader = strip.getByRole("slider", { name: track.name, exact: true });
  await fader.focus();
  for (let i = 0; i < 5; i++) await fader.press("ArrowDown");
  await expectProject(request, (p) => p.tracks[0].bus.volume_db < -6.5, "volume nudged down");

  // Double-click: back to 0 dB.
  await fader.dblclick();
  await expectProject(request, (p) => p.tracks[0].bus.volume_db === 0, "volume reset to 0 dB");

  // Pan: arrow keys on the pan knob.
  const pan = strip.getByRole("slider", { name: `${track.name} pan` });
  await pan.focus();
  for (let i = 0; i < 10; i++) await pan.press("ArrowRight");
  let p = await expectProject(request, (p) => p.tracks[0].bus.pan > 0.1, "panned right");
  expect(p.tracks[0].bus.pan).toBeLessThanOrEqual(1);

  // Mute, from the strip; the playlist's header shows it too.
  const mute = strip.getByRole("button", { name: "M", exact: true });
  await mute.click();
  p = await expectProject(request, (p) => p.tracks[0].mute === true, "muted");
  await expect(mute).toHaveAttribute("aria-pressed", "true");
  await expect(
    page.locator(`[data-testid="track-header"][data-track-id="${track.id}"]`).getByRole("button", { name: "M", exact: true }),
  ).toHaveAttribute("aria-pressed", "true");
  await shot(page, testInfo, "mixer-muted-panned");

  await mute.click();
  await expectProject(request, (p) => p.tracks[0].mute === false, "unmuted");
});
