import { addTrackFromUi, expect, expectProject, shot, test } from "./fixtures";

test("mixer: a return bus, a send to it from a track, pre/post and removal", async ({ studio: page, request }, testInfo) => {
  const track = await addTrackFromUi(page, request);
  await page.getByRole("tab", { name: /Mixer/ }).click();
  await page.getByRole("button", { name: "+ Return" }).click();
  let p = await expectProject(request, (p) => p.tracks.some((t) => t.kind === "return"), "a return track");
  const ret = p.tracks.find((t) => t.kind === "return")!;
  expect(ret.name).toBe("Return A");

  const strip = page.locator(`[data-testid="mixer-strip"][data-track-id="${track.id}"]`);
  const knob = strip.getByRole("slider", { name: `${track.name} send to Return A` });
  await expect(knob).toBeVisible();
  // The return's own strip has no sends and no arm button.
  const retStrip = page.locator(`[data-testid="mixer-strip"][data-track-id="${ret.id}"]`);
  await expect(retStrip.getByRole("group", { name: /sends/ })).toHaveCount(0);
  await expect(retStrip.getByRole("button", { name: "●" })).toHaveCount(0);

  // Double-click resets the knob to -12 dB: a send appears.
  await knob.dblclick();
  p = await expectProject(request, (p) => (p.tracks.find((t) => t.id === track.id)!.sends ?? []).length === 1, "a send");
  expect(p.tracks.find((t) => t.id === track.id)!.sends![0]).toEqual({ target: ret.id, level_db: -12, pre_fader: false });

  // Arrow keys nudge it up; pre switches it before the fader.
  await knob.focus();
  for (let i = 0; i < 3; i++) await knob.press("ArrowUp");
  await expectProject(request, (p) => p.tracks.find((t) => t.id === track.id)!.sends![0].level_db > -12, "send raised");
  await strip.getByRole("button", { name: "pre" }).click();
  await expectProject(request, (p) => p.tracks.find((t) => t.id === track.id)!.sends![0].pre_fader === true, "pre-fader");
  await shot(page, testInfo, "sends");

  // Alt-click on the row removes it.
  await strip.locator(".mx-send-name").click({ modifiers: ["Alt"] });
  await expectProject(request, (p) => (p.tracks.find((t) => t.id === track.id)!.sends ?? []).length === 0, "send removed");
});
