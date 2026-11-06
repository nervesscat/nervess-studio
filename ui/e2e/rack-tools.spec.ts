// The device card's tools: preset ‹ ›, randomise, reset to defaults, copy settings from one
// track's synth and paste them onto another's, fold, and Delete on a selected device.

import type { Project } from "../src/api/types";
import { expect, expectProject, project, test } from "./fixtures";

const inst = (p: Project, track: number) => p.tracks.find((t) => t.id === track)!.instrument!;

test("device card tools: presets, randomise, reset, copy/paste settings, fold, delete", async ({ studio: page, request }) => {
  const post = async (commands: object[]) =>
    ((await (await request.post("/api/commands", { data: { commands } })).json()).outcomes as { created: number[] }[]).map((o) => o.created[0]);
  const [a, b] = await post([
    { type: "add_track", name: "A", kind: "instrument" },
    { type: "add_track", name: "B", kind: "instrument" },
  ]);
  await post([
    { type: "set_instrument", track: a, kind: "synth.poly" },
    { type: "set_instrument", track: b, kind: "synth.poly" },
    { type: "add_effect", track: a, kind: "fx.drive" },
  ]);
  const info = ((await (await request.get("/api/devices")).json()) as { kind: string; params: { id: string; default: number }[] }[]).find(
    (d) => d.kind === "synth.poly",
  )!;
  // A param the device has no value for is at its default.
  const value = (params: Record<string, number>, id: string) => Number(params[id] ?? info.params.find((q) => q.id === id)!.default);
  const header = (id: number) => page.locator(`[data-testid="track-header"][data-track-id="${id}"]`);
  await header(a).click({ position: { x: 30, y: 10 } });
  await page.getByRole("tab", { name: /Device rack/ }).click();
  const card = page.locator(".rack .rack-card").first();
  await expect(card.locator(".rack-card-name")).toHaveText(/Poly|Basic/i);

  // › steps to a preset: the menu shows it and the params change.
  let p = await project(request);
  const init = JSON.stringify(inst(p, a).params);
  await card.getByTitle("Next preset").click();
  p = await expectProject(request, (p) => JSON.stringify(inst(p, a).params) !== init, "a preset loaded");
  const preset = card.getByRole("combobox", { name: /preset/ });
  const first = await preset.inputValue();
  expect(first).not.toBe("");
  await card.getByTitle("Next preset").click();
  await expect(preset).not.toHaveValue(first);
  await card.getByTitle("Previous preset").click();
  await expect(preset).toHaveValue(first);
  const presetParams = JSON.stringify(inst(await expectProject(request, (p) => JSON.stringify(inst(p, a).params) !== init), a).params);

  // Randomise changes it; the menu then says edited.
  await card.getByTitle("Randomise (keeps output levels)").click();
  p = await expectProject(request, (p) => JSON.stringify(inst(p, a).params) !== presetParams, "randomised");
  await expect(preset).toHaveValue("");
  const random = inst(p, a).params;

  // Copy A's settings, paste onto B's synth: B's params equal A's.
  await card.getByTitle("Copy settings").click();
  await header(b).click({ position: { x: 30, y: 10 } });
  const cardB = page.locator(".rack .rack-card").first();
  await expect(page.getByRole("combobox", { name: "Show the devices of" })).toHaveValue(String(b));
  await cardB.getByTitle("Paste settings").click();
  p = await expectProject(request, (p) => {
    const pb = inst(p, b).params;
    return info.params.every((q) => Math.abs(value(pb, q.id) - value(random, q.id)) < 1e-4);
  }, "B has A's settings");

  // Reset to defaults on B: every param back to the device's default.
  await cardB.getByTitle("Reset all to defaults").click();
  await expectProject(request, (p) => {
    const pb = inst(p, b).params;
    return info.params.every((q) => Math.abs(value(pb, q.id) - q.default) < 1e-3 * Math.max(1, Math.abs(q.default)));
  }, "B reset to defaults");

  // Fold and unfold B's card.
  await cardB.getByTitle("Collapse", { exact: true }).click();
  await expect(cardB.getByTitle("Expand", { exact: true })).toBeVisible();
  await expect(cardB.getByRole("slider")).toHaveCount(0);
  await cardB.getByTitle("Expand", { exact: true }).click();
  await expect(cardB.getByRole("slider").first()).toBeVisible();

  // Back on A: select the drive and press Delete.
  await header(a).click({ position: { x: 30, y: 10 } });
  const drive = page.locator(".rack .rack-card").nth(1);
  await drive.locator(".rack-card-name").click();
  await expect(drive).toHaveClass(/is-selected/);
  await page.keyboard.press("Delete");
  await expectProject(request, (p) => p.tracks.find((t) => t.id === a)!.bus.effects.length === 0, "drive deleted");
  expect(inst(await project(request), a).kind).toBe("synth.poly");
});
