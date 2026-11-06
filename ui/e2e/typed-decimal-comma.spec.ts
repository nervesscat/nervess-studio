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
