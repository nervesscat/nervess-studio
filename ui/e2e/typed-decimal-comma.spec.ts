// Values typed with a decimal comma ("-3,5", as much of Europe writes them) are read as
// decimals: they used to be cut at the comma (-3,5 dB became -3 dB) without a word.

import { addTrackFromUi, expect, expectProject, test } from "./fixtures";

test("typed values: a decimal comma in the fader and the tempo", async ({ studio: page, request }) => {
  const track = await addTrackFromUi(page, request);
  await page.getByRole("tab", { name: /Mixer/ }).click();
  const strip = page.locator(`[data-testid="mixer-strip"][data-track-id="${track.id}"]`);
  await strip.locator(".w-fader-readout").dblclick();
  await strip.locator(".w-fader-readout.is-editing").fill("-3,5");
  await strip.locator(".w-fader-readout.is-editing").press("Enter");
  await expectProject(request, (p) => Math.abs(p.tracks[0].bus.volume_db + 3.5) < 1e-6, "-3.5 dB");
  await expect(strip.locator(".w-fader-readout")).toHaveText("-3.5");

  const field = page.locator(".tp").getByTitle(/^Tempo:/);
  await field.locator(".w-number").dblclick();
  await field.locator("input.w-number").fill("97,5");
  await field.locator("input.w-number").press("Enter");
  await expectProject(request, (p) => p.tempo_bpm === 97.5, "97.5 BPM");
});

test("a typed value is kept when you click elsewhere, and Escape leaves it as it was", async ({ studio: page, request }) => {
  const track = await addTrackFromUi(page, request);
  await page.getByRole("tab", { name: /Mixer/ }).click();
  const strip = page.locator(`[data-testid="mixer-strip"][data-track-id="${track.id}"]`);
  await strip.locator(".w-fader-readout").dblclick();
  await strip.locator(".w-fader-readout.is-editing").fill("-9");
  await page.locator(".mx-tracks").click({ position: { x: 400, y: 60 } });
  await expectProject(request, (p) => p.tracks[0].bus.volume_db === -9, "-9 dB after a click elsewhere");

  const pan = strip.locator(".mx-pan").getByRole("slider");
  await pan.focus();
  await pan.press("Enter");
  await strip.locator(".w-knob-input").fill("L 20");
  await page.locator(".mx-tracks").click({ position: { x: 400, y: 60 } });
  await expectProject(request, (p) => Math.abs(p.tracks[0].bus.pan + 0.2) < 1e-6, "L 20 after a click elsewhere");

  await pan.focus();
  await pan.press("Enter");
  await strip.locator(".w-knob-input").fill("R 50");
  await strip.locator(".w-knob-input").press("Escape");
  await expect(strip.locator(".w-knob-input")).toHaveCount(0);
  await expect(pan).toBeFocused();
  await expectProject(request, (p) => Math.abs(p.tracks[0].bus.pan + 0.2) < 1e-6, "still L 20 after Escape");
});

test("a synth's slider and a fader take a typed value as a knob does: Ctrl-click or Enter", async ({ studio: page, request }) => {
  const track = await addTrackFromUi(page, request);
  await request.post("/api/commands", { data: { commands: [{ type: "set_instrument", track: track.id, kind: "synth.sh101" }] } });
  await page.getByRole("tab", { name: /Device rack/ }).click();
  const slider = page.locator(".rack .w-slider", { hasText: "Freq" }).first();
  await slider.getByRole("slider").click({ modifiers: ["Control"] });
  await slider.locator("input").fill("800");
  await slider.locator("input").press("Enter");
  await expect(slider.locator(".w-slider-value")).toHaveText(/800/);
  await expectProject(request, (p) => Object.values(p.tracks[0].instrument!.params).some((v) => Math.abs(v - 800) < 1), "800 Hz");

  await page.getByRole("tab", { name: /Mixer/ }).click();
  const fader = page.locator(`[data-testid="mixer-strip"][data-track-id="${track.id}"] .w-fader`);
  await fader.getByRole("slider").focus();
  await page.keyboard.press("Enter");
  await fader.locator("input").fill("-6");
  await fader.locator("input").press("Enter");
  await expectProject(request, (p) => p.tracks[0].bus.volume_db === -6, "-6 dB");
});
