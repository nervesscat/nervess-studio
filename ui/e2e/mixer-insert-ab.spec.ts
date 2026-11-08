// A mixer insert slot's A/B switch: B starts as a copy, a change made on B is undone by
// flipping back to A, and flipping to B again brings it back.

import { addTrackFromUi, expect, expectProject, project, test } from "./fixtures";

test("mixer insert A/B flips a device between two settings", async ({ studio: page, request }) => {
  const t = await addTrackFromUi(page, request);
  await page.getByRole("tab", { name: /Mixer/ }).click();
  const strip = page.locator(`[data-testid="mixer-strip"][data-track-id="${t.id}"]`);
  const add = strip.getByRole("combobox", { name: "Add an effect" });
  const opts = await add.locator("option").evaluateAll((os) => os.map((o) => (o as HTMLOptionElement).value).filter(Boolean));
  await add.selectOption(opts.find((v) => v === "fx.delay") ?? opts[0]);
  const p = await expectProject(request, (p) => p.tracks.find((x) => x.id === t.id)!.bus.effects.length === 1, "an insert");
  const fx = p.tracks.find((x) => x.id === t.id)!.bus.effects[0];
  const devices = (await (await request.get("/api/devices")).json()) as { kind: string; params: { id: string; min: number; max: number; default: number }[] }[];
  const param = devices.find((d) => d.kind === fx.kind)!.params[0];
  const value = (fx.params[param.id] ?? param.default) === param.max ? param.min : param.max;
  const fxValue = async () => {
    const p = await project(request);
    const d = p.tracks.find((x) => x.id === t.id)!.bus.effects[0];
    return d.params[param.id] ?? param.default;
  };

  const ab = strip.getByRole("button", { name: /A\/B: switch to/ });
  await strip.locator(".mx-insert").first().hover();
  await ab.click(); // to B, a copy of A: nothing moves
  await expect(ab).toHaveText("B");
  expect(await fxValue()).toBe(fx.params[param.id] ?? param.default);
  const r = await request.post("/api/commands", { data: { commands: [{ type: "set_param", device: fx.id, param: param.id, value }] } });
  expect(r.ok()).toBe(true);
  await expect.poll(fxValue).toBe(value);
  await ab.click(); // back to A
  await expect(ab).toHaveText("A");
  await expect.poll(fxValue).toBe(fx.params[param.id] ?? param.default);
  await ab.click(); // B again
  await expect.poll(fxValue).toBe(value);
});
