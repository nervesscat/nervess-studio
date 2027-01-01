import { expect, test } from "./fixtures";

test("the meters open from their tab and with Alt+M, and every tab fits a laptop's window", async ({ studio: page }) => {
  await page.setViewportSize({ width: 1280, height: 720 });
  await page.keyboard.press("Alt+m");
  const meters = page.locator(".meters");
  await expect(meters).toBeVisible();
  await expect(meters.getByText("Integrated")).toBeVisible();
  await page.getByRole("tab", { name: /Mixer/ }).click();
  await expect(meters).toHaveCount(0);
  await page.getByRole("tab", { name: /Meters/ }).click();
  await expect(meters).toBeVisible();
  await expect(page.getByRole("tab", { name: /Routing/ })).toBeInViewport({ ratio: 1 });
});

test("the integrated loudness stays after a stop, the same in the mixer, until it is reset", async ({ studio: page, request }) => {
  const made = await request.post("/api/commands", { data: { commands: [{ type: "add_track", name: "Tone", kind: "instrument" }] } });
  const track = (await made.json()).outcomes[0].created[0] as number;
  const send = (...commands: object[]) => request.post("/api/commands", { data: { commands } }).then((r) => r.json());
  await send({ type: "set_instrument", track, kind: "synth.basic", name: null });
  const clip = (await send({ type: "add_midi_clip", track, start: 0, length: 16, name: "Tone" })).outcomes[0].created[0] as number;
  await send({ type: "add_notes", clip, notes: [{ pitch: 60, start: 0, length: 16, velocity: 1 }] });
  await page.keyboard.press("Alt+m");
  const integrated = page.locator('.meters [data-k="integrated"]');
  await page.keyboard.press("Space");
  await expect(integrated).toHaveText(/^-\d/);
  await page.keyboard.press("Space");
  await expect(page.locator('.meters [data-k="momentary"]')).toHaveText("—");
  await expect(integrated).toHaveText(/^-\d/);
  const heard = (await integrated.textContent())!;
  await page.getByRole("tab", { name: /Mixer/ }).click();
  const inMixer = page.locator('[data-testid="mixer-master-section"] [data-k="li"]');
  await expect(inMixer).toHaveText(heard);
  await page.getByTestId("mixer-master-section").getByRole("button", { name: "Reset" }).click();
  await expect(inMixer).toHaveText("—");
});
