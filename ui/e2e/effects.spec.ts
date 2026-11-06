import { expect, expectProject, project, shot, test } from "./fixtures";

test("adds an effect from the browser and types a knob's value, kept in its range", async ({ studio: page, request }, testInfo) => {
  const r = await request.post("/api/commands", { data: { commands: [{ type: "add_track", name: "Lead", kind: "instrument" }] } });
  const track = (await r.json()).outcomes[0].created[0] as number;
  await request.post("/api/commands", { data: { commands: [{ type: "set_instrument", track, kind: "synth.poly" }] } });

  // Select the track; double-clicking an effect in the browser puts it on the track's chain.
  await page.locator(`[data-testid="track-header"][data-track-id="${track}"]`).click({ position: { x: 30, y: 10 } });
  await page.locator(".br-row.br-device", { hasText: "Delay" }).first().dblclick();
  let p = await expectProject(request, (p) => p.tracks[0].bus.effects.some((d) => d.kind === "fx.delay"), "delay on the track");
  expect(p.tracks).toHaveLength(1);
  expect(p.tracks[0].instrument?.kind).toBe("synth.poly");
  const delay = p.tracks[0].bus.effects.find((d) => d.kind === "fx.delay")!.id;

  // The rack shows the delay's knobs, made from its own parameter list.
  await page.getByRole("tab", { name: /Device rack/ }).click();
  const card = page.locator(".rack .rack-card", { hasText: "Delay" });
  const feedback = card.getByRole("slider", { name: "Feedback", exact: true });
  await expect(feedback).toBeVisible();

  // Enter types a value (a bare number past 1 reads as percent); 150% is kept at the max.
  await feedback.focus();
  await page.keyboard.press("Enter");
  await page.keyboard.press("ControlOrMeta+a");
  await page.keyboard.type("0.25");
  await page.keyboard.press("Enter");
  p = await expectProject(request, (p) => Math.abs(p.tracks[0].bus.effects[0].params.feedback - 0.25) < 1e-6, "feedback 0.25");
  expect(p.tracks[0].bus.effects[0].id).toBe(delay);

  await feedback.focus();
  await page.keyboard.press("Enter");
  await page.keyboard.press("ControlOrMeta+a");
  await page.keyboard.type("150%");
  await page.keyboard.press("Enter");
  p = await expectProject(request, (p) => p.tracks[0].bus.effects[0].params.feedback === 1, "feedback at its max");

  // Each is one undoable step: undo goes back to 0.25.
  await request.post("/api/undo");
  p = await project(request);
  expect(p.tracks[0].bus.effects[0].params.feedback).toBeCloseTo(0.25, 6);
  await shot(page, testInfo, "delay-on-lead");
});
