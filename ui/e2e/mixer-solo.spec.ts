// The mixer by mouse: drag a fader, solo (plain, Ctrl-click exclusive), Ctrl-click mute to mute
// the others, add an insert from the strip and bypass it with its dot; the fader drag undoes in one step.

import type { Project } from "../src/api/types";
import { addTrackFromUi, expect, expectProject, test } from "./fixtures";

test("mixer: fader drag, solo and exclusive solo, mute others, strip inserts", async ({ studio: page, request }) => {
  const a = await addTrackFromUi(page, request);
  const b = await addTrackFromUi(page, request);
  const c = await addTrackFromUi(page, request);
  await page.getByRole("tab", { name: /Mixer/ }).click();
  const strip = (id: number) => page.locator(`[data-testid="mixer-strip"][data-track-id="${id}"]`);
  const track = (p: Project, id: number) => p.tracks.find((t) => t.id === id)!;

  // A downward drag on A's fader lowers its volume, as one command.
  const fader = strip(a.id).getByRole("slider", { name: a.name, exact: true });
  const box = (await fader.boundingBox())!;
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  await page.mouse.down();
  for (let i = 1; i <= 6; i++) await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2 + i * 6);
  await page.mouse.up();
  let p = await expectProject(request, (p) => track(p, a.id).bus.volume_db < -1, "A is quieter");
  const vol = track(p, a.id).bus.volume_db;
  expect(vol).toBeGreaterThan(-200);
  await page.keyboard.press("Control+z");
  await expectProject(request, (p) => track(p, a.id).bus.volume_db === 0, "the drag undoes in one step");

  // Solo A, then solo B too: both soloed.
  const solo = (id: number) => strip(id).getByRole("button", { name: "S", exact: true });
  await solo(a.id).click();
  await expectProject(request, (p) => track(p, a.id).solo, "A soloed");
  await solo(b.id).click();
  p = await expectProject(request, (p) => track(p, a.id).solo && track(p, b.id).solo, "A and B soloed");
  expect(track(p, c.id).solo).toBe(false);

  // Ctrl-click C's solo: only C.
  await solo(c.id).click({ modifiers: ["Control"] });
  p = await expectProject(request, (p) => track(p, c.id).solo && !track(p, a.id).solo && !track(p, b.id).solo, "only C soloed");
  await expect(solo(c.id)).toHaveAttribute("aria-pressed", "true");
  await expect(solo(a.id)).toHaveAttribute("aria-pressed", "false");
  await solo(c.id).click();
  await expectProject(request, (p) => p.tracks.every((t) => !t.solo), "no solos");

  // Ctrl-click A's mute: every other track muted, A not.
  await strip(a.id).getByRole("button", { name: "M", exact: true }).click({ modifiers: ["Control"] });
  await expectProject(request, (p) => !track(p, a.id).mute && track(p, b.id).mute && track(p, c.id).mute, "B and C muted");

  // An insert from the strip's add menu, then bypassed with its dot.
  const add = strip(b.id).getByRole("combobox", { name: "Add an effect" });
  const opts = await add.locator("option").evaluateAll((os) => os.map((o) => (o as HTMLOptionElement).value).filter(Boolean));
  const kind = opts.find((v) => v === "fx.delay") ?? opts[0];
  await add.selectOption(kind);
  p = await expectProject(request, (p) => track(p, b.id).bus.effects.some((d) => d.kind === kind), "an insert on B");
  await strip(b.id).getByTitle("Bypass").first().click();
  await expectProject(request, (p) => track(p, b.id).bus.effects[0].bypass, "the insert is bypassed");
  await strip(b.id).getByTitle("Enable").first().click();
  await expectProject(request, (p) => !track(p, b.id).bus.effects[0].bypass, "and enabled again");
});

test("Shift-click on S makes a track solo safe in the playlist as in the mixer", async ({ studio: page, request }) => {
  const made = await request.post("/api/commands", { data: { commands: [{ type: "add_track", name: "Keys", kind: "instrument" }] } });
  const id = (await made.json()).outcomes[0].created[0] as number;
  const s = page.locator(`[data-testid="track-header"][data-track-id="${id}"]`).getByRole("button", { name: "S", exact: true });
  await s.click({ modifiers: ["Shift"] });
  await expectProject(request, (p) => p.tracks[0].solo_safe === true && !p.tracks[0].solo, "safe, not soloed");
  await expect(s).toHaveAttribute("title", /now on/);
});
