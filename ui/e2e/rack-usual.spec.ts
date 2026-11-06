import { expect, expectProject, test } from "./fixtures";

test("device knobs show where the human usually leaves them; U goes there", async ({ studio: page, request }) => {
  const run = async (commands: unknown[]) => (await (await request.post("/api/commands", { data: { commands } })).json()).outcomes as { created: number[] }[];
  // Three delays the human kept, mix left around 25%.
  for (const mix of [0.22, 0.28, 0.25]) {
    const [t] = await run([{ type: "add_track", name: `T${mix}`, kind: "instrument" }]);
    const [d] = await run([{ type: "add_effect", track: t.created[0], kind: "fx.delay" }]);
    await run([{ type: "set_param", device: d.created[0], param: "mix", value: mix }]);
  }
  const [t] = await run([{ type: "add_track", name: "New", kind: "instrument" }]);
  const track = t.created[0];
  const [d] = await run([{ type: "add_effect", track, kind: "fx.delay" }]);
  const device = d.created[0];

  await page.reload();
  await page.getByRole("button", { name: "+ Track" }).waitFor();
  await page.locator(`[data-testid="track-header"][data-track-id="${track}"]`).click({ position: { x: 30, y: 10 } });
  await page.getByRole("tab", { name: /Device rack/ }).click();
  const mix = page.locator(".rack-card").first().getByRole("slider", { name: "Mix", exact: true });
  await expect(mix.locator(".w-knob-usual")).toHaveCount(1);
  await expect(mix.locator("..")).toHaveAttribute("title", /you usually: 25%/);
  await mix.focus();
  await page.keyboard.press("u");
  await expectProject(request, (p) => {
    const dev = p.tracks.find((x) => x.id === track)!.bus.effects.find((x) => x.id === device)!;
    return Math.abs(dev.params.mix - 0.25) < 1e-6;
  }, "mix set to the usual 25%");
});
