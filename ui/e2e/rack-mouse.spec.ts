// The device rack by mouse: add an instrument and effects from the picker, drag a knob, pick a
// preset, bypass with the power button, reorder by the arrows and by drag-and-drop, remove.

import { expect, expectProject, project, test } from "./fixtures";

test("device rack by mouse: add, knob drag, preset, bypass, reorder, remove", async ({ studio: page, request }) => {
  const r = await request.post("/api/commands", { data: { commands: [{ type: "add_track", name: "Lead", kind: "instrument" }] } });
  const track = (await r.json()).outcomes[0].created[0] as number;
  await page.locator(`[data-testid="track-header"][data-track-id="${track}"]`).click({ position: { x: 30, y: 10 } });
  await page.getByRole("tab", { name: /Device rack/ }).click();
  const rack = page.locator(".rack");

  // The instrument picker: search, then the Poly entry.
  await rack.getByTitle("Choose an instrument").click();
  await page.getByPlaceholder("Search instruments…").fill("poly");
  await page.locator(".w-picker-item").filter({ hasText: /^Poly/ }).first().click();
  let p = await expectProject(request, (p) => p.tracks[0].instrument?.kind === "synth.poly", "a poly synth on the track");

  // Two effects, each picked with the mouse from the list.
  for (const name of ["delay", "drive"]) {
    await rack.getByTitle("Add an effect at the end of the chain").click();
    await page.getByPlaceholder("Search effects…").fill(name);
    await page.locator(".w-picker-item").filter({ hasText: new RegExp(`^${name}`, "i") }).first().click();
  }
  p = await expectProject(request, (p) => p.tracks[0].bus.effects.length === 2, "two effects");
  const [delay, drive] = p.tracks[0].bus.effects;
  expect([delay.kind, drive.kind]).toEqual(["fx.delay", "fx.drive"]);
  const cards = rack.locator(".rack-card");
  await expect(cards).toHaveCount(3);

  // A knob dragged upwards raises its parameter, in one command.
  const delayCard = cards.nth(1);
  // A knob, not the delay view's time/feedback handle above the controls.
  const knob = delayCard.getByRole("slider", { name: "Mix", exact: true });
  const param = (await knob.getAttribute("aria-label"))!;
  const before = Number(await knob.getAttribute("aria-valuenow"));
  const box = (await knob.boundingBox())!;
  const undoBefore = (await (await request.get("/api/actions?limit=200")).json()).length;
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  await page.mouse.down();
  for (let i = 1; i <= 8; i++) await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2 - i * 5);
  await page.mouse.up();
  await expect.poll(async () => Number(await knob.getAttribute("aria-valuenow"))).not.toBe(before);
  const after = Number(await knob.getAttribute("aria-valuenow"));
  expect(after, `${param} goes up`).toBeGreaterThan(before);
  p = await expectProject(request, (p) => {
    const d = p.tracks[0].bus.effects.find((d) => d.id === delay.id)!;
    return Object.values(d.params).some((v) => Math.abs(Number(v) - after) < 1e-3);
  }, "the dragged value reaches the studio");
  const actions = (await (await request.get("/api/actions?limit=200")).json()) as unknown[];
  expect(actions.length - undoBefore, "one knob gesture is one logged edit").toBeLessThanOrEqual(1);

  // A preset from the instrument's preset menu changes its parameters.
  const polyBefore = JSON.stringify(p.tracks[0].instrument!.params);
  const presetSelect = cards.first().getByRole("combobox", { name: /preset/ });
  const options = await presetSelect.locator("option").allTextContents();
  expect(options.length, "the poly has presets").toBeGreaterThan(1);
  await presetSelect.selectOption({ label: options[1] });
  p = await expectProject(request, (p) => JSON.stringify(p.tracks[0].instrument!.params) !== polyBefore, "the preset is applied");
  await expect(presetSelect).toHaveValue(options[1]);

  // The power button bypasses the delay, and enables it again.
  const power = delayCard.getByTitle("On: click to bypass");
  await power.click();
  await expectProject(request, (p) => p.tracks[0].bus.effects[0].bypass === true, "delay bypassed");
  await delayCard.getByTitle("Bypassed: click to enable").click();
  await expectProject(request, (p) => p.tracks[0].bus.effects[0].bypass === false, "delay enabled");

  // Move right puts the delay after the drive; dragging the drive's head past it again swaps back.
  await delayCard.getByTitle("Move right").click();
  p = await expectProject(request, (p) => p.tracks[0].bus.effects[1].id === delay.id, "delay after drive");
  // The rack redraws after the studio answers: wait for its order before reading positions.
  const nameOf = (i: number) => cards.nth(i).locator(".rack-card-name");
  await expect(nameOf(2)).toHaveText(/delay/i);
  const head = (await cards.nth(2).locator(".rack-card-name").boundingBox())!;
  const target = (await cards.nth(1).boundingBox())!;
  await page.mouse.move(head.x + 5, head.y + 5);
  await page.mouse.down();
  for (let i = 1; i <= 6; i++) await page.mouse.move(target.x + 10 + (head.x - target.x) * (1 - i / 6), target.y + 40);
  await page.mouse.up();
  p = await expectProject(request, (p) => p.tracks[0].bus.effects[0].id === delay.id, "delay dragged before drive");
  await expect(nameOf(2)).toHaveText(/drive/i);

  // Remove the drive.
  await cards.nth(2).getByTitle("Remove effect").click();
  p = await expectProject(request, (p) => p.tracks[0].bus.effects.length === 1, "drive removed");
  expect(p.tracks[0].bus.effects[0].id).toBe(delay.id);
  await expect(cards).toHaveCount(2);
  expect((await project(request)).tracks[0].instrument?.kind).toBe("synth.poly");
});

test("the track you picked stays picked when an edit comes in, and the rack shows it", async ({ studio: page, request }) => {
  const made = await request.post("/api/commands", { data: { commands: [{ type: "add_track", name: "One", kind: "instrument" }, { type: "add_track", name: "Two", kind: "instrument" }] } });
  const [one, two] = (await made.json()).outcomes.map((o: { created: number[] }) => o.created[0]) as number[];
  const send = (...commands: object[]) => request.post("/api/commands", { data: { commands } });
  await send({ type: "set_instrument", track: one, kind: "synth.poly" }, { type: "set_instrument", track: two, kind: "synth.fm4" });
  const header = (id: number) => page.locator(`[data-testid="track-header"][data-track-id="${id}"]`);
  const shown = page.getByLabel("Show the devices of");

  // A device of the first track is selected, then the second track, then something else is edited.
  await header(one).click({ position: { x: 30, y: 10 } });
  await page.getByRole("tab", { name: /Device rack/ }).click();
  await page.locator(".rack-card").first().click({ position: { x: 90, y: 8 } });
  await header(two).click({ position: { x: 30, y: 10 } });
  await expect(shown).toHaveValue(String(two));
  await send({ type: "set_track_mute", track: one, mute: true });
  await expect(header(one).getByRole("button", { name: "M", exact: true })).toHaveAttribute("aria-pressed", "true");
  await expect(shown).toHaveValue(String(two));
  await expect(page.locator(".rack-card").first()).toContainText("FM4");

  // The same with the master: it stays through an edit, and a click on the track leaves it.
  await page.locator(".rack-card").first().click({ position: { x: 90, y: 8 } });
  await shown.selectOption("master");
  await send({ type: "set_track_mute", track: one, mute: false });
  await expect(header(one).getByRole("button", { name: "M", exact: true })).toHaveAttribute("aria-pressed", "false");
  await expect(shown).toHaveValue("master");
  await header(two).click({ position: { x: 30, y: 10 } });
  await expect(shown).toHaveValue(String(two));
});

test("a chain longer than the rack: its devices by name, and the wheel runs along it", async ({ studio: page, request }) => {
  const r = await request.post("/api/commands", { data: { commands: [{ type: "add_track", name: "Lead", kind: "instrument" }] } });
  const track = (await r.json()).outcomes[0].created[0] as number;
  const effect = (kind: string) => ({ type: "add_effect", track, kind, name: null, index: null });
  await request.post("/api/commands", { data: { commands: [effect("fx.utility")] } });
  await page.locator(`[data-testid="track-header"][data-track-id="${track}"]`).click({ position: { x: 30, y: 10 } });
  await page.getByRole("tab", { name: /Device rack/ }).click();
  const map = page.getByRole("navigation", { name: "Devices in the chain" });
  const cards = page.locator(".rack-card");
  await expect(cards).toHaveCount(1);
  await expect(map).toHaveCount(0);

  await request.post("/api/commands", { data: { commands: ["fx.eq", "fx.compressor", "fx.tape", "fx.delay", "fx.hall"].map(effect) } });
  await expect(map.getByRole("button")).toHaveCount(6);
  await map.getByRole("button").last().click();
  await expect(cards.last()).toBeInViewport({ ratio: 0.9 });
  await expect(cards.last()).toHaveClass(/is-selected/);
  await expect(cards.first()).not.toBeInViewport();
  await cards.last().locator(".rack-card-head").hover();
  for (let i = 0; i < 40; i++) await page.mouse.wheel(0, -200);
  await expect(cards.first()).toBeInViewport({ ratio: 0.9 });
});
