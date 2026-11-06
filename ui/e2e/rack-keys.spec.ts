import { expect, expectProject, project, test } from "./fixtures";

test("device rack keyboard: step devices, bypass, reorder and step presets", async ({ studio: page, request }) => {
  const r = await request.post("/api/commands", { data: { commands: [{ type: "add_track", name: "Keys", kind: "instrument" }] } });
  const track = (await r.json()).outcomes[0].created[0] as number;
  await request.post("/api/commands", {
    data: { commands: [
      { type: "set_instrument", track, kind: "synth.poly" },
      { type: "add_effect", track, kind: "fx.delay" },
      { type: "add_effect", track, kind: "fx.drive" },
    ] },
  });
  let p = await project(request);
  const [delay, drive] = p.tracks[0].bus.effects.map((d) => d.id);
  const poly = p.tracks[0].instrument!.id;

  await page.locator(`[data-testid="track-header"][data-track-id="${track}"]`).click({ position: { x: 30, y: 10 } });
  await page.getByRole("tab", { name: /Device rack/ }).click();
  const rack = page.locator(".rack");
  await rack.locator(".rack-card").first().click({ position: { x: 40, y: 8 } });
  await rack.focus();

  // → selects the delay; B bypasses it.
  await page.keyboard.press("ArrowRight");
  await expect(rack.locator(".rack-card.is-selected")).toHaveCount(1);
  await page.keyboard.press("b");
  p = await expectProject(request, (p) => p.tracks[0].bus.effects.find((d) => d.id === delay)!.bypass, "delay bypassed");

  // Alt+→ moves it after the drive.
  await page.keyboard.press("Alt+ArrowRight");
  p = await expectProject(request, (p) => p.tracks[0].bus.effects[1].id === delay, "delay moved after drive");
  expect(p.tracks[0].bus.effects[0].id).toBe(drive);

  // ← ← back to the instrument; ] steps to a preset (one set_params).
  await page.keyboard.press("ArrowLeft");
  await page.keyboard.press("ArrowLeft");
  const before = JSON.stringify(p.tracks[0].instrument!.params);
  await page.keyboard.press("]");
  await expectProject(request, (p) => JSON.stringify(p.tracks[0].instrument!.params) !== before, "a preset is loaded");
  const actions = await (await request.get("/api/actions?limit=10")).json();
  expect(actions.some((a: { what?: string }) => a.what === "preset_browse")).toBe(true);
  expect(poly).toBeGreaterThan(0);
});
