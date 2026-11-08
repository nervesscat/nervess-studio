// The mixer's console features by mouse: polarity, solo safe (Shift-click solo), a link group
// moving two faders together, a VCA strip, the pan law, and a scene stored and recalled.

import type { Project } from "../src/api/types";
import { addTrackFromUi, expect, expectProject, test } from "./fixtures";

test("mixer console: polarity, solo safe, link groups, VCA, pan law and scenes", async ({ studio: page, request }) => {
  const a = await addTrackFromUi(page, request);
  const b = await addTrackFromUi(page, request);
  await page.getByRole("tab", { name: /Mixer/ }).click();
  const strip = (id: number) => page.locator(`[data-testid="mixer-strip"][data-track-id="${id}"]`);
  const track = (p: Project, id: number) => p.tracks.find((t) => t.id === id)!;

  // Polarity flip on A, and back.
  const phase = strip(a.id).getByRole("button", { name: "Ø", exact: true });
  await phase.click();
  await expectProject(request, (p) => track(p, a.id).bus.phase_invert === true, "A's polarity flipped");
  await phase.click();
  await expectProject(request, (p) => !track(p, a.id).bus.phase_invert, "and restored");

  // Shift-click B's solo: solo safe, not soloed.
  await strip(b.id).getByRole("button", { name: "S", exact: true }).click({ modifiers: ["Shift"] });
  await expectProject(request, (p) => track(p, b.id).solo_safe === true && !track(p, b.id).solo, "B solo safe");

  // Link A and B in group A: a fader typed on A moves B by as much.
  await strip(a.id).getByRole("combobox", { name: `${a.name} link group` }).selectOption("0");
  await strip(b.id).getByRole("combobox", { name: `${b.name} link group` }).selectOption("0");
  await expectProject(request, (p) => track(p, a.id).link === 0 && track(p, b.id).link === 0, "A and B linked");
  const readout = strip(a.id).locator(".w-fader-readout");
  await readout.dblclick();
  await page.keyboard.press("Control+a");
  await page.keyboard.type("-6");
  await page.keyboard.press("Enter");
  await expectProject(request, (p) => track(p, a.id).bus.volume_db === -6 && track(p, b.id).bus.volume_db === -6, "both faders at -6");
  await page.keyboard.press("Control+z");
  await expectProject(request, (p) => track(p, a.id).bus.volume_db === 0 && track(p, b.id).bus.volume_db === 0, "one undo step");

  // A VCA with A on it (A is selected): its strip appears, and its mute is the VCA's.
  await strip(a.id).locator(".mx-name").click();
  await page.getByRole("button", { name: "+ VCA" }).click();
  const p = await expectProject(request, (p) => (p.vcas ?? []).length === 1 && track(p, a.id).vca === p.vcas![0].id, "a VCA with A on it");
  const vca = page.locator(`[data-testid="mixer-vca"][data-vca-id="${p.vcas![0].id}"]`);
  await expect(vca).toContainText(a.name);
  await vca.getByRole("button", { name: "M", exact: true }).click();
  await expectProject(request, (p) => p.vcas![0].mute && !track(p, a.id).mute, "the VCA is muted, A's own mute is not");

  // Pan law.
  await page.getByRole("combobox", { name: "Pan law" }).selectOption({ label: "-3 dB" });
  await expectProject(request, (p) => p.pan_law === "minus3", "pan law -3 dB");

  // Store a scene, change A, recall it.
  await page.getByRole("button", { name: "Store" }).click();
  await expectProject(request, (p) => (p.scenes ?? []).length === 1, "a scene");
  await strip(a.id).getByRole("button", { name: "M", exact: true }).click();
  await expectProject(request, (p) => track(p, a.id).mute, "A muted after the scene");
  await page.getByRole("button", { name: "Recall" }).click();
  await expectProject(request, (p) => !track(p, a.id).mute, "the scene unmutes A");
});
